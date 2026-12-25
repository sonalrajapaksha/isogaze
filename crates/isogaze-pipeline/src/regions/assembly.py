import collections
import heapq
import json
import math
import sys

sys.path.insert(0, "/usr/local/lib")
import gmsh
import numpy

INVALID_REQUEST = 65
UNSUPPORTED_VERSION = 78
SAMPLES = 24
FACING = 0.9
RELATIVE_SIZE = 1e-4
BOX_MARGIN = 0.05
LEAK_MESH_DIVISIONS = 8
MOST_LEAKS = 8
MOST_SEARCHES = 40

occ = gmsh.model.occ


def stop(status, message):
    print("*ERROR " + message, flush=True)
    sys.exit(status)


def bounds(dimension, tag):
    values = gmsh.model.getBoundingBox(dimension, tag)
    return numpy.array(values[:3]), numpy.array(values[3:])


def apart(first, second, reach):
    return bool(
        numpy.any(first[0] - reach > second[1]) or numpy.any(second[0] - reach > first[1])
    )


def faces_of(volume):
    return [abs(tag) for _, tag in gmsh.model.getBoundary([(3, volume)], oriented=False)]


def edges_of(volume):
    faces = [(2, tag) for tag in faces_of(volume)]
    return [abs(tag) for _, tag in gmsh.model.getBoundary(faces, combined=False, oriented=False)]


def identify(kind, dimension, records, tags, tolerance, bodies=None, bounding=None):
    skins = {name: set(bounding(tag)) for name, tag in bodies.items()} if bodies else {}
    measured = {
        tag: (occ.getMass(dimension, tag), numpy.array(occ.getCenterOfMass(dimension, tag)))
        for tag in tags
    }
    found = {}
    for record in records:
        matches = [
            tag
            for tag, (size, centre) in measured.items()
            if (not skins or tag in skins[record["body"]])
            and abs(size - record["size"]) <= RELATIVE_SIZE * max(size, record["size"])
            and numpy.linalg.norm(centre - record["centre_m"]) <= tolerance
        ]
        if len(matches) != 1:
            stop(
                INVALID_REQUEST,
                f"{kind} {record['id']} of the geometry document fits {len(matches)} "
                f"{kind}s of the CAD file, so the two do not belong together",
            )
        found[record["id"]] = matches[0]
    if len(set(found.values())) != len(found):
        stop(INVALID_REQUEST, f"two {kind}s of the geometry document are the same {kind}")
    return found


def samples_of(face):
    low, high = gmsh.model.getParametrizationBounds(2, face)
    steps = [
        low[axis] + (high[axis] - low[axis]) * (numpy.arange(SAMPLES) + 0.5) / SAMPLES
        for axis in range(2)
    ]
    cell = math.prod((high[axis] - low[axis]) / SAMPLES for axis in range(2))
    grid = [[u, v] for u in steps[0] for v in steps[1]]
    grid = [uv for uv in grid if gmsh.model.isInside(2, face, uv, parametric=True)]
    if not grid:
        return None
    flat = numpy.array(grid).ravel()
    points = gmsh.model.getValue(2, face, flat).reshape(-1, 3)
    slopes = gmsh.model.getDerivative(2, face, flat).reshape(-1, 2, 3)
    normals = numpy.cross(slopes[:, 0], slopes[:, 1])
    weights = numpy.linalg.norm(normals, axis=1)
    if not numpy.all(weights > 0):
        keep = weights > 0
        points, normals, weights = points[keep], normals[keep], weights[keep]
    areas = weights * cell
    return points, normals / weights[:, None], areas * occ.getMass(2, face) / areas.sum()


def facing(samples, other, volumes, reach, touch, overlaps):
    points, normals, areas = samples
    closest, _ = gmsh.model.getClosestPoint(2, other, points.ravel())
    closest = closest.reshape(-1, 3)
    offset = closest - points
    distance = numpy.linalg.norm(offset, axis=1)
    near = distance <= reach
    along = numpy.abs(numpy.einsum("ij,ij->i", offset, normals))
    near &= (distance <= touch) | (along >= FACING * distance)
    kept = [
        index
        for index in numpy.flatnonzero(near)
        if gmsh.model.isInside(2, other, closest[index])
        and (
            distance[index] <= touch
            or [
                bool(gmsh.model.isInside(3, volume, (points[index] + closest[index]) / 2))
                for volume in volumes
            ]
            == [overlaps, overlaps]
        )
    ]
    if not kept:
        return 0.0, None
    return float(areas[kept].sum()), float(distance[kept].min())


def shared(dimension, first, second):
    pieces, _ = occ.intersect(occ.copy([(dimension, first)]), occ.copy([(dimension, second)]))
    pieces = [piece for piece in pieces if piece[0] == dimension]
    size = sum(occ.getMass(*piece) for piece in pieces)
    centre = None
    skin = 0.0
    if size > 0:
        centre = sum(
            occ.getMass(*piece) * numpy.array(occ.getCenterOfMass(*piece)) for piece in pieces
        ) / size
        if dimension == 3:
            occ.synchronize()
            skin = sum(
                occ.getMass(2, tag) for _, piece in pieces for tag in faces_of(piece)
            )
    if pieces:
        occ.remove(pieces, recursive=True)
        occ.synchronize()
    return size, centre, skin


def contacts(job, bodies, faces):
    touch, reach = job["touch_m"], job["reach_m"]
    names = {tag: name for name, tag in faces.items()}
    found = []
    entries = sorted(bodies.items())
    for index, (first_id, first) in enumerate(entries):
        for second_id, second in entries[index + 1 :]:
            if apart(bounds(3, first), bounds(3, second), reach):
                continue
            distance = occ.getDistance(3, first, 3, second)[0]
            if distance > reach:
                continue
            volume, centre, skin = (
                shared(3, first, second) if distance <= touch else (0.0, None, 0.0)
            )
            overlaps = volume > touch * skin / 2 and volume > 0
            pairs = []
            for a in faces_of(first):
                samples = None
                for b in faces_of(second):
                    if apart(bounds(2, a), bounds(2, b), reach):
                        continue
                    if samples is None:
                        samples = samples_of(a)
                    area, gap = (0.0, None) if samples is None else facing(
                        samples, b, (first, second), reach, touch, overlaps
                    )
                    exact = False
                    if gap is None or gap <= touch:
                        common, _, _ = shared(2, a, b)
                        if common > 0:
                            area, gap, exact = common, 0.0, True
                    if gap is None or area <= 0:
                        continue
                    pairs.append(
                        {
                            "first_face": names.get(a),
                            "second_face": names.get(b),
                            "area_m2": area,
                            "area_is_exact": exact,
                            "distance_m": gap,
                        }
                    )
            if any(None in (pair["first_face"], pair["second_face"]) for pair in pairs):
                stop(INVALID_REQUEST, "a contact face is missing in the geometry document")
            found.append(
                {
                    "first_body": first_id,
                    "second_body": second_id,
                    "distance_m": 0.0 if distance <= touch else distance,
                    "overlap_volume_m3": volume if overlaps else 0.0,
                    "overlap_area_m2": skin / 2 if overlaps else 0.0,
                    "overlap_centre_m": centre.tolist() if overlaps else None,
                    "pairs": pairs,
                }
            )
    return {"contacts": found}


def closed_loop(opening, faces, edges):
    if opening["edges"]:
        return [edges[edge] for edge in opening["edges"]]
    face = faces[opening["rim_face"]]
    _, loops = occ.getCurveLoops(face)
    if len(loops) != 2:
        stop(
            INVALID_REQUEST,
            f"the face for opening {opening['name']} has {len(loops) - 1} holes. "
            "Choose a face with one hole, or choose the edges of the opening",
        )
    sizes = [numpy.linalg.norm(numpy.subtract(*extent(loop))) for loop in loops]
    return [abs(int(tag)) for tag in loops[int(numpy.argmin(sizes))]]


def extent(curves):
    limits = [bounds(1, abs(int(curve))) for curve in curves]
    return (
        numpy.min([low for low, _ in limits], axis=0),
        numpy.max([high for _, high in limits], axis=0),
    )


def cap(opening, faces, edges):
    curves = closed_loop(opening, faces, edges)
    try:
        return occ.addPlaneSurface([occ.addCurveLoop(curves)])
    except Exception:
        stop(
            INVALID_REQUEST,
            f"the edges of opening {opening['name']} do not close one flat loop",
        )


def describe_face(tag):
    return {
        "area_m2": occ.getMass(2, tag),
        "centre_m": list(occ.getCenterOfMass(2, tag)),
    }


def leaks(outside, caps, middle, size):
    gmsh.model.removeEntities(
        [entity for entity in gmsh.model.getEntities(3) if entity[1] != outside]
    )
    gmsh.option.setNumber("Mesh.MeshSizeMax", size)
    gmsh.option.setNumber("Mesh.MeshSizeFromCurvature", 8)
    gmsh.model.mesh.generate(3)
    tags, coordinates, _ = gmsh.model.mesh.getNodes()
    place = dict(zip(tags.tolist(), coordinates.reshape(-1, 3)))
    tetrahedron = gmsh.model.mesh.getElementType("tetrahedron", 1)
    triangle = gmsh.model.mesh.getElementType("triangle", 1)
    _, nodes = gmsh.model.mesh.getElementsByType(tetrahedron, outside)
    cells = nodes.reshape(-1, 4).tolist()
    closed = {}
    for name, pieces in caps.items():
        for piece in pieces:
            _, nodes = gmsh.model.mesh.getElementsByType(triangle, piece)
            for facet in nodes.reshape(-1, 3).tolist():
                closed[tuple(sorted(facet))] = name
    neighbours = collections.defaultdict(list)
    for index, cell in enumerate(cells):
        for skipped in range(4):
            neighbours[tuple(sorted(cell[:skipped] + cell[skipped + 1 :]))].append(index)

    def width(facet):
        a, b, c = (place[node] for node in facet)
        longest = max(math.dist(a, b), math.dist(b, c), math.dist(c, a))
        return float(numpy.linalg.norm(numpy.cross(b - a, c - a))) / longest

    centre = [numpy.mean([place[node] for node in cell], axis=0) for cell in cells]
    searches = {}
    for facet, name in closed.items():
        sides = neighbours[facet]
        if len(sides) == 2 and name not in searches:
            searches[name] = sorted(sides, key=lambda side: math.dist(centre[side], middle))
    if not searches:
        return [], False
    adjacent = collections.defaultdict(list)
    for facet, sides in neighbours.items():
        if len(sides) == 2 and facet not in closed:
            entry = (facet, width(facet), numpy.mean([place[node] for node in facet], axis=0))
            adjacent[sides[0]].append((sides[1], *entry))
            adjacent[sides[1]].append((sides[0], *entry))
    sealed = set()

    def narrowest(start, other):
        best = {start: math.inf}
        came = {}
        queue = [(-math.inf, start)]
        while queue:
            reached, cell = heapq.heappop(queue)
            if cell == other:
                break
            if -reached < best[cell]:
                continue
            for following, facet, across, middle_m in adjacent[cell]:
                open_width = min(-reached, across)
                if facet not in sealed and open_width > best.get(following, 0.0):
                    best[following] = open_width
                    came[following] = (cell, across, middle_m)
                    heapq.heappush(queue, (-open_width, following))
        if other not in came:
            return None
        passed = []
        cell = other
        while cell != start:
            cell, across, middle_m = came[cell]
            passed.append((across, middle_m))
        return min(passed, key=lambda entry: entry[0])

    found = []
    pending = iter(searches.values())
    pair = next(pending)
    for _ in range(MOST_SEARCHES):
        passage = narrowest(*pair)
        if passage is None:
            pair = next(pending, None)
            if pair is None:
                return found, searches.keys() == caps.keys()
            continue
        across, middle_m = passage
        known = next(
            (leak for leak in found if math.dist(leak["place_m"], middle_m) <= 2 * leak["reach_m"]),
            None,
        )
        if known is None:
            if len(found) == MOST_LEAKS:
                return found, False
            known = {"place_m": middle_m.tolist(), "width_m": across, "reach_m": 2 * across}
            found.append(known)
        else:
            known["reach_m"] *= 2
        for sides in adjacent.values():
            for _, facet, _, centre_m in sides:
                if math.dist(centre_m, known["place_m"]) <= known["reach_m"]:
                    sealed.add(facet)
    return found, False


def fluid(job, bodies, faces, edges):
    solids = [(3, tag) for tag in bodies.values()]
    limits = [bounds(3, tag) for tag in bodies.values()]
    low = numpy.min([value[0] for value in limits], axis=0)
    high = numpy.max([value[1] for value in limits], axis=0)
    margin = BOX_MARGIN * float(numpy.linalg.norm(high - low))
    caps = [(2, cap(opening, faces, edges)) for opening in job["openings"]]
    outer = (3, occ.addBox(*(low - margin), *(high - low + 2 * margin)))
    tools = solids + caps
    _, origin = occ.fragment([outer], tools)
    occ.synchronize()
    solid_pieces = {piece for pieces in origin[1 : 1 + len(solids)] for piece in pieces}
    voids = [piece[1] for piece in origin[0] if piece not in solid_pieces]
    cap_pieces = {
        opening["name"]: [tag for dimension, tag in pieces if dimension == 2]
        for opening, pieces in zip(job["openings"], origin[1 + len(solids) :])
    }
    owner = {tag: name for name, tags in cap_pieces.items() for tag in tags}
    outside = [tag for tag in voids if numpy.all(bounds(3, tag)[0] < low - margin / 2)]
    if len(outside) != 1:
        stop(1, "the space around the parts is not one volume")
    enclosed = {tag: set(faces_of(tag)) for tag in voids if tag not in outside}
    reached = {
        name: [tag for tag, skin in enclosed.items() if skin & set(tags)]
        for name, tags in cap_pieces.items()
    }
    open_names = [name for name, volumes in reached.items() if not volumes]
    if open_names:
        size = float(numpy.linalg.norm(high - low)) / LEAK_MESH_DIVISIONS
        found, is_complete = leaks(
            outside[0], {name: cap_pieces[name] for name in open_names}, (low + high) / 2, size
        )
        return {
            "outcome": "leak",
            "openings": open_names,
            "leaks": [{"place_m": leak["place_m"], "width_m": leak["width_m"]} for leak in found],
            "is_complete": is_complete,
        }
    volumes = {tag for tags in reached.values() for tag in tags}
    if len(volumes) != 1:
        return {
            "outcome": "separate",
            "volumes": [
                [name for name, tags in reached.items() if tag in tags] for tag in sorted(volumes)
            ],
        }
    chosen = volumes.pop()
    regions = collections.defaultdict(list)
    for tag in sorted(enclosed[chosen]):
        regions[owner.get(tag, job["wall_name"])].append(describe_face(tag))
    result = {
        "outcome": "closed",
        "volume_m3": occ.getMass(3, chosen),
        "regions": regions,
    }
    occ.remove([entity for entity in occ.getEntities(3) if entity[1] != chosen], recursive=True)
    occ.remove(
        [entity for entity in occ.getEntities(2) if entity[1] not in enclosed[chosen]],
        recursive=True,
    )
    occ.synchronize()
    gmsh.option.setString("Geometry.OCCTargetUnit", "M")
    gmsh.write("/work/fluid.step")
    return result


def main():
    with open("/input/job.json", encoding="utf-8") as file:
        job = json.load(file)
    gmsh.initialize(["gmsh", "-nopopup"], readConfigFiles=False)
    if (
        gmsh.option.getString("General.Version") != job["gmsh_version"]
        or job["occ_version"] not in gmsh.option.getString("General.BuildInfo")
    ):
        stop(UNSUPPORTED_VERSION, "unexpected gmsh or OpenCASCADE version")
    gmsh.option.setNumber("General.Terminal", 0)
    gmsh.option.setNumber("General.NumThreads", 1)
    gmsh.option.setString("Geometry.OCCTargetUnit", "M")
    gmsh.open("/input/geometry.step")
    tolerance = job["identity_m"]
    tags = lambda dimension: [tag for _, tag in occ.getEntities(dimension)]
    bodies = identify("body", 3, job["bodies"], tags(3), tolerance)
    if len(bodies) != len(tags(3)):
        stop(INVALID_REQUEST, "the CAD file has bodies that the geometry document lacks")
    faces = identify("face", 2, job["faces"], tags(2), tolerance, bodies, faces_of)
    if job["task"] == "contacts":
        result = contacts(job, bodies, faces)
    else:
        edges = identify("edge", 1, job["edges"], tags(1), tolerance, bodies, edges_of)
        result = fluid(job, bodies, faces, edges)
    with open("/work/result.json", "w", encoding="utf-8") as file:
        json.dump(result, file, allow_nan=False)
    gmsh.finalize()


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        stop(1, f"gmsh: {error}")
