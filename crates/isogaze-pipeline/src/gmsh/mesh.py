import json
import math
import ctypes
import os
import sys
import time

sys.path.insert(0, "/usr/local/lib")
import gmsh

INVALID_REQUEST = 65
UNSUPPORTED_VERSION = 78
DISTORTED = 70
FINER_ATTEMPT = 0.7
CELLS_PER_TRIANGLE = 2.5
MOST_VOLUME_CHANGE = 0.015
LEAST_IMPROVEMENT = 0.9
MANY_TIMES = 2
FEW_TRIANGLES = 5_000
SPREAD_FROM_EDGES = "Mesh.MeshSizeExtendFromBoundary"
ROUNDER_TRIALS = ((2, 24), (4, 24), (8, 36))
EDGES_TO_WIDTH = 3
FINER_EDGES_TO_WIDTH = 2
SMALLEST_NARROW_SIZE = 0.01
SMALLEST_NARROW_SHARE = 0.02
ELEMENTS_IN_NARROW = 2
MOST_BAD_CELLS = 0.1
MOST_BAD_SOLVER_CELLS = 0.03
MOST_RETRIES = 3
TIP = "Unknown"
AT_TIP = 1e-3
METRES_PER_MM = 1e-3
PLAIN = "ISOGAZE_PLAIN"
PLAIN_SMALLER = 8
PLAIN_EDGES_PER_TURN = 12
AFTER_A_CRASH = "ISOGAZE_AFTER_A_CRASH"
MOST_SAMPLES = 400
GROWTH = 1.2
SMALL_LAYERS = 2
MOST_NARROW_ELEMENTS = 1500
CELLS_PER_NARROW_ELEMENT = 40
NARROW_EDGES_PER_TURN = (12, 16)
MOST_STRAIGHT_EDGES = 0.01
MESH_TAG_OFFSET = 1
MESH_ADAPT = 1
FRONTAL_DELAUNAY = 6
MOST_ELASTIC_CELLS = 40_000
ANY_SKEW = 0.999
REPAIR_VISITS = 400
REPAIR_GOAL = 1.5
FIRST_MESH = "first-mesh"
REPAIR_REACH = 3e-3
REPAIR_REACH_TO_THICKNESS = 0.2
SOLVER_REPAIR_REACH = (1e-4, 0.01)
SOLVER_REPAIR_GOAL = 1.2
RELATIVE_MASS = 1e-6
RELATIVE_FACE_AREA = 1e-4
LAYERS_PER_EDGE_AND_DIAMETER = 1 / 25
CURVATURE_ALLOWANCE = 0.99
CURVATURE_SAMPLES = 17


def stop(status, message):
    print("\n*ERROR " + message, flush=True)
    sys.exit(status)


def inside(selection, bounds, tolerance):
    if selection["by"] == "plane":
        axis = "xyz".index(selection["axis"])
        lower = selection["at_m"] - tolerance
        upper = selection["at_m"] + tolerance
        return lower <= bounds[axis] and bounds[axis + 3] <= upper
    if selection["by"] == "box":
        return all(
            selection["minimum_m"][axis] - tolerance <= bounds[axis]
            and bounds[axis + 3] <= selection["maximum_m"][axis] + tolerance
            for axis in range(3)
        )
    return False


def places_of(region):
    selection = region["select"]
    if selection["by"] not in ("faces", "cad_face"):
        return []
    return selection.get("faces", [selection])


def fitting(face, measured, tolerance):
    return [
        tag
        for tag, (area, centre) in measured.items()
        if abs(area - face["area_m2"]) <= RELATIVE_FACE_AREA * face["area_m2"]
        and math.dist(centre, face["centre_m"]) <= tolerance
    ]


def pieces_of(original, bounds, reported, shapes, boxes, tolerance):
    same = [
        tag
        for tag, shape in shapes.items()
        if same_shape(original, shape, tolerance)
        and all(abs(a - b) <= tolerance for a, b in zip(bounds, boxes[tag]))
    ]
    if same:
        return same
    if not reported or not shapes.keys() >= set(reported):
        return []
    slack = max(tolerance, RELATIVE_FACE_AREA * math.dist(bounds[:3], bounds[3:]))
    within = all(
        boxes[tag][axis] >= bounds[axis] - slack
        and boxes[tag][axis + 3] <= bounds[axis + 3] + slack
        for tag in reported
        for axis in range(3)
    )
    area = sum(shapes[tag][0] for tag in reported)
    centre = [sum(shapes[tag][0] * shapes[tag][1][axis] for tag in reported) / area for axis in range(3)]
    same_area = abs(area - original[0]) <= RELATIVE_FACE_AREA * original[0]
    return reported if within and same_area and math.dist(centre, original[1]) <= slack else []


def join_bodies(requested, tolerance):
    bodies = gmsh.model.getEntities(3)
    places = [face for region in requested for face in places_of(region)]
    surfaces = gmsh.model.getEntities(2) if places else []
    measured = {tag: record(2, tag) for _, tag in surfaces}
    wanted = sorted({tag for face in places for tag in fitting(face, measured, tolerance)})
    bounds = {tag: gmsh.model.occ.getBoundingBox(2, tag) for tag in wanted}
    originals = bodies + [(2, tag) for tag in wanted]
    _, made = gmsh.model.occ.fragment(originals[:1], originals[1:])
    gmsh.model.occ.synchronize()
    left = [tag for _, tag in gmsh.model.getEntities(2)] if wanted else []
    shapes = {tag: record(2, tag) for tag in left}
    boxes = {tag: gmsh.model.occ.getBoundingBox(2, tag) for tag in left}
    joined = {}
    for tag, pieces in zip(wanted, made[len(bodies) :]):
        reported = sorted({piece for dimension, piece in pieces if dimension == 2})
        found = pieces_of(measured[tag], bounds[tag], reported, shapes, boxes, tolerance)
        joined[tag] = (measured[tag], found)
    return joined


def surfaces_of_body(name, body, tolerance):
    wanted = (body["volume_m3"], body["centre_m"])
    volumes = [
        tag for _, tag in gmsh.model.getEntities(3) if same_shape(wanted, record(3, tag), tolerance)
    ]
    if len(volumes) != 1:
        stop(INVALID_REQUEST, f"the body of a face of region {name} fits {len(volumes)} volumes")
    return {tag for _, tag in gmsh.model.getBoundary([(3, volumes[0])], oriented=False)}


def faces_at(region, entities, tolerance, joined):
    measured = {tag: record(2, tag) for tag in entities}
    before = {tag: shape for tag, (shape, _) in joined.items()}
    found = []
    for face in places_of(region):
        originals = fitting(face, before, tolerance)
        pieces = {piece for tag in originals for piece in joined[tag][1]}
        if pieces:
            free = sorted(pieces.intersection(entities))
            if not free:
                stop(
                    INVALID_REQUEST,
                    f"a face of region {region['name']} is covered by another body",
                )
            if len(originals) != 1:
                stop(INVALID_REQUEST, f"region {region['name']} fits multiple original faces")
            found.extend(free)
            continue
        if originals:
            stop(
                INVALID_REQUEST,
                f"a face of region {region['name']} cannot be found again after the bodies are joined",
            )
        matches = fitting(face, measured, tolerance)
        if face.get("body"):
            own = surfaces_of_body(region["name"], face["body"], tolerance)
            matches = [tag for tag in matches if tag in own]
        if len(matches) != 1:
            stop(
                INVALID_REQUEST,
                f"a face of region {region['name']} fits {len(matches)} surfaces of the geometry",
            )
        found.extend(matches)
    return found


def assign(dimension, kind, entities, names, requested, tolerance, joined):
    owners = {}
    regions = {name: [] for name in names}

    def claim(name, tag):
        if tag in owners:
            stop(
                INVALID_REQUEST,
                f"{kind} {tag} belongs to both {owners[tag]} and {name}",
            )
        owners[tag] = name
        regions[name].append(tag)

    for _, group in gmsh.model.getPhysicalGroups(dimension):
        name = gmsh.model.getPhysicalName(dimension, group)
        for tag in gmsh.model.getEntitiesForPhysicalGroup(dimension, group):
            if int(tag) not in entities:
                stop(
                    INVALID_REQUEST,
                    f"region {name} includes {kind} {tag}, which does not bound one volume",
                )
            claim(name, int(tag))
    for region in requested:
        if region["select"]["by"] == "remaining":
            continue
        if region["select"]["by"] == "body":
            wanted = (region["select"]["volume_m3"], region["select"]["centre_m"])
            matches = [
                tag for tag in entities if same_shape(wanted, record(dimension, tag), tolerance)
            ]
            if len(matches) != 1:
                stop(INVALID_REQUEST, f"part {region['name']} fits {len(matches)} volumes")
            claim(region["name"], matches[0])
            continue
        if region["select"]["by"] in ("faces", "cad_face"):
            for tag in faces_at(region, entities, tolerance, joined):
                claim(region["name"], tag)
            continue
        for tag in entities:
            bounds = gmsh.model.getBoundingBox(dimension, tag)
            if inside(region["select"], bounds, tolerance):
                claim(region["name"], tag)
    for region in requested:
        if region["select"]["by"] == "remaining":
            for tag in entities:
                if tag not in owners:
                    claim(region["name"], tag)
    for name, tags in regions.items():
        if not tags:
            stop(INVALID_REQUEST, f"region {name} selects no {kind}")
    return regions, [tag for tag in entities if tag not in owners]


def describe(dimension, tags):
    shown = []
    for tag in tags[:8]:
        bounds = gmsh.model.getBoundingBox(dimension, tag)
        shown.append(f"{tag} within [" + ", ".join(f"{value:.6g}" for value in bounds) + "]")
    return "; ".join(shown)


def record(dimension, tag):
    return (
        gmsh.model.occ.getMass(dimension, tag),
        gmsh.model.occ.getCenterOfMass(dimension, tag),
    )


def same_shape(first, second, tolerance):
    return abs(first[0] - second[0]) <= RELATIVE_MASS * first[0] and all(
        abs(a - b) <= tolerance for a, b in zip(first[1], second[1])
    )


def least_curvature(curve):
    lower, upper = (bound[0] for bound in gmsh.model.getParametrizationBounds(1, curve))
    samples = [
        lower + (upper - lower) * (index + 0.5) / CURVATURE_SAMPLES
        for index in range(CURVATURE_SAMPLES)
    ]
    return min(abs(value) for value in gmsh.model.getCurvature(1, curve, samples))


def section_density(surface, length, edges, largest_edge):
    walls = [
        abs(tag) for _, tag in gmsh.model.getBoundary([(2, surface)], oriented=False)
    ]
    perimeter = sum(gmsh.model.occ.getMass(1, wall) for wall in walls)
    diameter = 4 * gmsh.model.occ.getMass(2, surface) / perimeter
    layers = math.ceil(
        edges * length / diameter * LAYERS_PER_EDGE_AND_DIAMETER - RELATIVE_MASS
    )
    circle = 2 / diameter
    if any(least_curvature(wall) < CURVATURE_ALLOWANCE * circle for wall in walls):
        largest_edge = min(largest_edge, math.pi * diameter / edges)
    return largest_edge, layers


def rebuild_as_sweep(job, boundary_regions, volume_regions, tolerance):
    sweep = job["sweep"]
    refuse = lambda reason: stop(INVALID_REQUEST, "the volume cannot be swept: " + reason)
    volumes = [tag for tags in volume_regions.values() for tag in tags]
    ends = [boundary_regions[sweep[end]] for end in ("from", "to")]
    if len(volumes) != 1 or any(len(end) != 1 for end in ends):
        refuse("it needs one volume and one surface at each end")
    if (3, volumes[0]) not in gmsh.model.occ.getEntities(3):
        refuse("its geometry is not an OpenCASCADE solid")
    surfaces = {
        name: [record(2, tag) for tag in tags] for name, tags in boundary_regions.items()
    }
    solid = record(3, volumes[0])
    start, end = (record(2, tags[0])[1] for tags in ends)
    largest_edge, layers = job["maximum_size_m"], sweep.get("layers")
    if job["edges_per_turn"]:
        largest_edge, layers_by_rule = section_density(
            ends[0][0], math.dist(start, end), job["edges_per_turn"], largest_edge
        )
        layers = layers or layers_by_rule
    if layers > job["maximum_sweep_layers"]:
        refuse(f"it needs {layers} layers, above the limit of {job['maximum_sweep_layers']}")
    print(f"isogaze_sweep maximum_size_m {largest_edge:.6g} layers {layers}", flush=True)
    section = gmsh.model.occ.copy([(2, ends[0][0])])
    gmsh.model.occ.remove([(3, volumes[0])], recursive=True)
    swept = gmsh.model.occ.extrude(
        section,
        *(b - a for a, b in zip(start, end)),
        numElements=[layers],
        recombine=True,
    )
    gmsh.model.occ.synchronize()
    if job.get("wall_spacing_m"):
        curves = gmsh.model.getBoundary(section, oriented=False)
        if not curves or any(dim != 1 for dim, tag in curves):
            refuse("wall layers require closed section edges")
        field = gmsh.model.mesh.field
        layer = field.add("BoundaryLayer")
        field.setNumbers(layer, "CurvesList", [tag for dim, tag in curves])
        field.setNumber(layer, "Size", job["wall_spacing_m"])
        field.setNumber(layer, "SizeFar", largest_edge)
        field.setNumber(layer, "Ratio", 1.2)
        field.setNumber(layer, "Thickness", min(largest_edge, 5 * job["wall_spacing_m"]))
        field.setNumber(layer, "Quads", 0)
        field.setAsBoundaryLayer(layer)
    volume = [tag for dimension, tag in swept if dimension == 3]
    if len(volume) != 1 or not same_shape(solid, record(3, volume[0]), tolerance):
        refuse("moving the first surface to the second does not reproduce it")
    regions = {name: [] for name in boundary_regions}
    found = {tag: record(2, tag) for _, tag in gmsh.model.getEntities(2)}
    for tag, shape in found.items():
        owners = [
            name
            for name, shapes in surfaces.items()
            if any(same_shape(known, shape, tolerance) for known in shapes)
        ]
        if len(owners) != 1:
            refuse("a side surface does not match the original geometry")
        regions[owners[0]].append(tag)
    if any(len(regions[name]) != len(tags) for name, tags in boundary_regions.items()):
        refuse("a side surface does not match the original geometry")
    return regions, {name: volume for name in volume_regions}, largest_edge


def ends_at(edge, place):
    ends = np.array(gmsh.model.getValue(1, edge, np.ravel(gmsh.model.getParametrizationBounds(1, edge)))).reshape(-1, 3)
    return np.linalg.norm(ends - place, axis=1).min() < AT_TIP * gmsh.model.occ.getMass(1, edge)


def fix_edges_to_tips():
    count = 0
    for _, face in gmsh.model.getEntities(2):
        if gmsh.model.getType(2, face) != "Cone":
            continue
        edges = edges_around(face)
        tips = [edge for edge in edges if gmsh.model.getType(1, edge) == TIP]
        places = [gmsh.model.getValue(1, tip, gmsh.model.getParametrizationBounds(1, tip)[0]) for tip in tips]
        to_tip = [edge for edge in edges if edge not in tips and any(ends_at(edge, place) for place in places)]
        rim = [edge for edge in edges if edge not in tips and edge not in to_tip]
        elements = sum(len(gmsh.model.mesh.getElementsByType(1, edge)[0]) for edge in rim)
        if not to_tip or not elements:
            continue
        size = sum(gmsh.model.occ.getMass(1, edge) for edge in rim) / elements
        for edge in to_tip:
            gmsh.model.mesh.setTransfiniteCurve(edge, math.ceil(gmsh.model.occ.getMass(1, edge) / size) + 1)
        count += 1
    return count


def generate(dimension):
    try:
        gmsh.model.mesh.generate(dimension)
        return
    except Exception as error:
        periodic = "impossible to mesh periodic surface" in str(error).lower()
        faces = [tag for dim, tag in gmsh.model.mesh.getLastEntityError() if dim == 2]
        if not periodic and not faces:
            raise
    if periodic and (tips := fix_edges_to_tips()):
        print(f"isogaze_fixed_tips {tips}", flush=True)
        gmsh.model.mesh.clear()
        try:
            gmsh.model.mesh.generate(dimension)
            return
        except Exception as error:
            if "impossible to mesh periodic surface" not in str(error).lower():
                raise
    gmsh.model.mesh.clear()
    if periodic:
        gmsh.option.setNumber("Mesh.IgnorePeriodicity", 1)
        gmsh.option.setNumber("Mesh.MinimumCurvePoints", 4)
        gmsh.option.setNumber("Mesh.MinimumCirclePoints", 24)
        gmsh.option.setNumber("Mesh.Algorithm", MESH_ADAPT)
    else:
        for face in faces:
            gmsh.model.mesh.setAlgorithm(2, face, MESH_ADAPT)
    gmsh.model.mesh.generate(dimension)


def mesh_solids(volumes, retry):
    generate(3)
    recover_empty_volumes(volumes, retry)


def recover_empty_volumes(volumes, retry):
    missing = [(3, tag) for tag in volumes if not len(gmsh.model.mesh.getElementTypes(3, tag))]
    if retry:
        selected = [(3, tag) for tag in volumes]
        if len(selected) > 1:
            selected = [(3, tag) for tag in volumes if gmsh.model.isInside(3, tag, retry)]
            if len(selected) != 1:
                element = gmsh.model.mesh.getElementByCoordinates(*retry, dim=3)[0]
                dim, owner = gmsh.model.mesh.getElement(element)[2:]
                selected = [(dim, owner)] if dim == 3 and owner in volumes else []
        if len(selected) != 1:
            stop(INVALID_REQUEST, "the failed cell must belong to exactly one solid")
        if selected[0] not in missing:
            missing.extend(selected)
    if not missing:
        return
    algorithm = gmsh.option.getNumber("Mesh.Algorithm3D")
    try:
        gmsh.model.mesh.clear(missing)
        gmsh.option.setNumber("Mesh.MeshOnlyEmpty", 1)
        gmsh.option.setNumber("Mesh.Algorithm3D", 4)
        gmsh.model.mesh.generate(3)
    finally:
        gmsh.option.setNumber("Mesh.MeshOnlyEmpty", 0)
        gmsh.option.setNumber("Mesh.Algorithm3D", algorithm)
    empty = [tag for _, tag in missing if not len(gmsh.model.mesh.getElementTypes(3, tag))]
    if empty:
        stop(INVALID_REQUEST, f"no tetrahedra after volume retry in {empty}")


def local_sizes(job, boundary_regions, volume_regions):
    requested = job.get("region_sizes_m", {})
    mesh = gmsh.model.mesh
    fields = []
    for dim, groups in ((3, volume_regions), (2, boundary_regions)):
        by_size = {}
        for name, tags in groups.items():
            if name in requested:
                by_size.setdefault(requested[name], []).extend((dim, tag) for tag in tags)
        for size, selected in by_size.items():
            entities = selected
            field = mesh.field.add("Constant")
            mesh.field.setNumber(field, "VIn", size)
            mesh.field.setNumber(field, "VOut", job["maximum_size_m"])
            for dimension in range(dim, -1, -1):
                key = ("PointsList", "CurvesList", "SurfacesList", "VolumesList")[dimension]
                mesh.field.setNumbers(field, key, [tag for _, tag in entities])
                if dimension > 0:
                    entities = gmsh.model.getBoundary(entities, combined=False, oriented=False)
            fields.append(field)
    return fields


def edges_around(face):
    return [abs(edge) for _, edge in gmsh.model.getBoundary([(2, face)], combined=False, oriented=False)]


def width_of(face):
    around = sum(gmsh.model.occ.getMass(1, edge) for edge in edges_around(face))
    return 2 * gmsh.model.occ.getMass(2, face) / around if around else math.inf


def swap_edges_on_narrow_curved_faces(volumes, largest_size):
    for _, face in gmsh.model.getBoundary([(3, volume) for volume in volumes], oriented=False):
        if (
            gmsh.model.getType(2, face) != "Plane"
            and width_of(face) < ELEMENTS_IN_NARROW * largest_size
            and TIP not in {gmsh.model.getType(1, edge) for edge in edges_around(face)}
        ):
            gmsh.model.mesh.setAlgorithm(2, face, MESH_ADAPT)


def narrow_places(faces, largest_size, finer, strict):
    found, short = [], {}
    needs_small = lambda length: SMALLEST_NARROW_SIZE * largest_size < EDGES_TO_WIDTH * length < largest_size
    for face in faces:
        stretch = FINER_EDGES_TO_WIDTH if face in finer else EDGES_TO_WIDTH
        width, edges = width_of(face), edges_around(face)
        lengths = {edge: gmsh.model.occ.getMass(1, edge) for edge in edges if gmsh.model.getType(1, edge) != TIP}
        narrowest = max(min((width, *lengths.values())), width / 2) if strict else width
        if needs_small(narrowest):
            found.append((face, edges, stretch * narrowest))
        for edge, length in lengths.items():
            if strict and needs_small(length) and length < narrowest:
                short[edge] = (face, [edge], stretch * length)
    return found + list(short.values())


def narrow_sizes(places, largest_size):
    fields = []
    for _, edges, size in places:
        longest = max(gmsh.model.occ.getMass(1, edge) for edge in edges)
        near = gmsh.model.mesh.field.add("Distance")
        gmsh.model.mesh.field.setNumbers(near, "CurvesList", edges)
        gmsh.model.mesh.field.setNumber(near, "Sampling", min(math.ceil(longest / size) + 1, MOST_SAMPLES))
        field = gmsh.model.mesh.field.add("Threshold")
        for key, value in {
            "InField": near, "SizeMin": size, "SizeMax": largest_size,
            "DistMin": SMALL_LAYERS * size, "DistMax": SMALL_LAYERS * size + (largest_size - size) / GROWTH,
        }.items():
            gmsh.model.mesh.field.setNumber(field, key, value)
        fields.append(field)
    return fields


def use_smallest(fields):
    if fields:
        smallest = gmsh.model.mesh.field.add("Min")
        gmsh.model.mesh.field.setNumbers(smallest, "FieldsList", fields)
        gmsh.model.mesh.field.setAsBackgroundMesh(smallest)


def mesh_accepted(job):
    limits = job.get("solid_quality")
    if limits is None:
        return meets_limits(gmsh.model)
    tags, coordinates, _ = gmsh.model.mesh.getNodes()
    order = np.argsort(tags)
    points = coordinates.reshape(-1, 3)[order]
    nodes = gmsh.model.mesh.getElementsByType(11)[1].reshape(-1, 10)
    if not len(nodes):
        return False
    cells = points[np.searchsorted(tags[order], nodes)]
    shape = scaled_jacobian(cells[:, :4]) * np.sqrt(2) * curvature_ratio(cells)
    return bool(solid_score(cells[:, :4], limits).min() >= 1 and shape.min() >= limits[0])


def record_mesh_stage(label, started):
    elapsed = round((time.monotonic() - started) * 1000)
    count = sum(len(gmsh.model.mesh.getElementsByType(kind)[0]) for kind in (4, 11))
    print(f"isogaze_mesh_stage {label} {elapsed} {count}", flush=True)


def smallest_size_for(areas, count):
    sizes = np.sqrt(areas * 4 / np.sqrt(3))
    low, high = sizes.min(), sizes.max()
    for _ in range(40):
        size = (low + high) / 2
        if (areas / np.maximum(sizes, size) ** 2).sum() * 4 / np.sqrt(3) > count:
            low = size
        else:
            high = size
    return high


def surface_mesh(faces):
    tags, coordinates, _ = gmsh.model.mesh.getNodes()
    order = np.argsort(tags)
    corners = {face: gmsh.model.mesh.getElementsByType(2, face)[1] for face in faces}
    return coordinates.reshape(-1, 3)[order], {
        face: np.searchsorted(tags[order], nodes).reshape(-1, 3) for face, nodes in corners.items()
    }


def shell_volumes(points, sheets):
    links, open_edges = {face: [] for face in sheets}, {}
    for face, triangles in sheets.items():
        edges = triangles[:, [[0, 1], [1, 2], [2, 0]]].reshape(-1, 2)
        _, first, uses = np.unique(np.sort(edges, axis=1), axis=0, return_index=True, return_counts=True)
        for start, end in edges[first[uses == 1]].tolist():
            edge, forward = (min(start, end), max(start, end)), start < end
            if edge in open_edges:
                other, other_forward = open_edges.pop(edge)
                links[face].append((other, forward != other_forward))
                links[other].append((face, forward != other_forward))
            else:
                open_edges[edge] = face, forward
    signs, shells = {}, []
    for seed in sheets:
        if seed in signs:
            continue
        signs[seed], waiting, enclosed = 1, [seed], 0.0
        while waiting:
            face = waiting.pop()
            a, b, c = points[sheets[face]].transpose(1, 0, 2)
            enclosed += signs[face] * np.einsum("ij,ij->", a, np.cross(b, c)) / 6
            for other, agrees in links[face]:
                if other not in signs:
                    signs[other] = signs[face] if agrees else -signs[face]
                    waiting.append(other)
        shells.append(abs(enclosed))
    return shells


def volume_change(volumes):
    enclosed = 0.0
    for volume in volumes:
        shells = shell_volumes(*surface_mesh([face for _, face in gmsh.model.getBoundary([(3, volume)], oriented=False)]))
        enclosed += 2 * max(shells) - sum(shells)
    return abs(enclosed / sum(gmsh.model.occ.getMass(3, volume) for volume in volumes) - 1)


def surface_with(smallest, largest, edges_per_turn):
    gmsh.model.mesh.clear()
    gmsh.option.setNumber("Mesh.MeshSizeMin", smallest)
    gmsh.option.setNumber("Mesh.MeshSizeMax", largest)
    gmsh.option.setNumber("Mesh.MeshSizeFromCurvature", edges_per_turn)
    generate(2)


def fit_surface(volumes, aimed_cells):
    smallest, largest, edges_per_turn = planned = [
        gmsh.option.getNumber(name) for name in ("Mesh.MeshSizeMin", "Mesh.MeshSizeMax", "Mesh.MeshSizeFromCurvature")
    ]
    try:
        generate(2)
        open(FIRST_MESH, "w").close()
        change = volume_change(volumes)
        corners = gmsh.model.mesh.getElementsByType(2)[1]
        wanted = aimed_cells / CELLS_PER_TRIANGLE
        if change > MOST_VOLUME_CHANGE:
            trials = [((smallest or largest) / part, largest, max(edges_per_turn, edges)) for part, edges in ROUNDER_TRIALS]
        elif len(corners) / 3 > wanted and edges_per_turn:
            points, sheets = surface_mesh([face for _, face in gmsh.model.getEntities(2)])
            a, b, c = points[np.concatenate(list(sheets.values()))].transpose(1, 0, 2)
            size = smallest_size_for(np.linalg.norm(np.cross(b - a, c - a), axis=1) / 2, wanted)
            trials = [(size / part, max(largest, size / part), edges_per_turn) for part in (1, 2, 4) if size / part > smallest]
        elif len(corners) / 3 > MANY_TIMES * wanted:
            gmsh.option.setNumber(SPREAD_FROM_EDGES, 0)
            trials = [planned]
        else:
            return
        planned_change = change
        for trial in trials:
            surface_with(*trial)
            previous, change = change, volume_change(volumes)
            triangles = len(gmsh.model.mesh.getElementsByType(2)[1]) // 3
            print(f"isogaze_fitted_surface {len(corners) // 3} {triangles} {trial[0]:.6g} {change:.4f}", flush=True)
            if change <= MOST_VOLUME_CHANGE:
                return
            if triangles > FEW_TRIANGLES and change > LEAST_IMPROVEMENT * previous and previous > MOST_VOLUME_CHANGE:
                break
        if change >= planned_change:
            gmsh.option.setNumber(SPREAD_FROM_EDGES, 1)
            surface_with(*planned)
    except Exception:
        gmsh.model.mesh.clear()
        gmsh.option.setNumber(SPREAD_FROM_EDGES, 1)
        for name, value in zip(("Mesh.MeshSizeMin", "Mesh.MeshSizeMax", "Mesh.MeshSizeFromCurvature"), planned):
            gmsh.option.setNumber(name, value)


def use_plain_sizes(largest_size):
    for name, value, pick in (
        ("Mesh.MeshSizeMin", largest_size / PLAIN_SMALLER, min),
        ("Mesh.MeshSizeFromCurvature", PLAIN_EDGES_PER_TURN, max),
    ):
        gmsh.option.setNumber(name, pick(gmsh.option.getNumber(name), value))


def generate_cells(surface_algorithm, volumes, job):
    gmsh.option.setNumber("Mesh.MeshSizeFactor", job.get("size_factor", 1))
    gmsh.option.setNumber("Mesh.Algorithm", surface_algorithm)
    gmsh.option.setNumber("Mesh.OptimizeNetgen", 0)
    gmsh.option.setNumber("Mesh.MaxRetries", MOST_RETRIES)
    retry = job.get("refinement_centre_m")
    heavy = job.get("solid_quality") and len(volumes) == 1 and gmsh.model.occ.getMass(3, volumes[0]) > 10_000 * job["maximum_size_m"] ** 3
    gmsh.option.setNumber("Mesh.Algorithm3D", 10 if heavy else 1)
    try:
        started = time.monotonic()
        if PLAIN in os.environ:
            use_plain_sizes(job["maximum_size_m"])
        elif job.get("solid_quality"):
            swap_edges_on_narrow_curved_faces(volumes, job["maximum_size_m"])
        if job.get("aimed_cells") and PLAIN not in os.environ:
            fit_surface(volumes, job["aimed_cells"])
        mesh_solids(volumes, retry)
        record_mesh_stage("generate", started)
    except Exception:
        if not heavy:
            raise
        gmsh.model.mesh.clear()
        gmsh.option.setNumber("Mesh.Algorithm3D", 1)
        started = time.monotonic()
        mesh_solids(volumes, retry)
        record_mesh_stage("generate", started)
    cells, _ = gmsh.model.mesh.getElementsByType(4)
    limit = job.get("cell_limit")
    if limit is not None and len(cells) > limit:
        if not limit or job.get("refinement_centre_m"):
            stop(INVALID_REQUEST, f"{len(cells)} tetrahedra exceed the allowance of {limit}")
        factor = 1.15 * (len(cells) / limit) ** (1 / 3)
        gmsh.model.mesh.clear()
        gmsh.option.setNumber("Mesh.MeshSizeFactor", factor)
        started = time.monotonic()
        mesh_solids(volumes, None)
        record_mesh_stage("resize", started)
        cells, _ = gmsh.model.mesh.getElementsByType(4)
        if len(cells) > limit:
            stop(INVALID_REQUEST, f"{len(cells)} tetrahedra exceed the allowance of {limit}")
    return cells


def mesh_with(surface_algorithm, volumes, job):
    cells = generate_cells(surface_algorithm, volumes, job)
    if not job.get("size_floor_m") or min(gmsh.model.mesh.getElementQualities(cells, "minSICN"), default=0) < 0.25:
        started = time.monotonic()
        gmsh.model.mesh.optimize("Netgen")
        record_mesh_stage("netgen", started)
    started = time.monotonic()
    gmsh.model.mesh.setOrder(job["element_order"])
    record_mesh_stage("elevate", started)


def move_nodes(job):
    gmsh.model.mesh.setOrder(1)
    quality = job.get("solid_quality")
    limits = (quality[0] * np.sqrt(2), ANY_SKEW) if quality else SOLVER_LIMITS
    if not quality:
        started = time.monotonic()
        gmsh.model.mesh.optimize("Netgen")
        record_mesh_stage("netgen", started)
    started = time.monotonic()
    moved = improve_cells(gmsh.model, limits)
    record_mesh_stage("linear_move", started)
    print(f"isogaze_relocated {moved}", flush=True)
    started = time.monotonic()
    gmsh.model.mesh.setOrder(2)
    record_mesh_stage("reelevate", started)
    if not mesh_accepted(job):
        if len(gmsh.model.mesh.getElementsByType(11)[0]) <= MOST_ELASTIC_CELLS:
            started = time.monotonic()
            gmsh.model.mesh.optimize("HighOrderElastic")
            record_mesh_stage("elastic", started)


def closest_on(surface, places):
    found = gmsh.model.getClosestPoint(2, surface, places.ravel())[0]
    return np.array(found).reshape(-1, 3)


def volume_to_area(points, cells, sides):
    a, b, c, d = points[cells].transpose(1, 0, 2)
    volume = np.einsum("ij,ij->i", np.cross(b - a, c - a), d - a).sum() / 6
    a, b, c = points[sides].transpose(1, 0, 2)
    return volume / (np.linalg.norm(np.cross(b - a, c - a), axis=1).sum() / 2)


def faces_under(cells, sheets):
    return [tag for tag, triangles in sheets.items() if (np.isin(cells, triangles).sum(axis=1) > 1).any()]


def elevated():
    try:
        gmsh.model.mesh.setOrder(2)
        return (11, 10), (9, 6)
    except Exception as error:
        print(f"isogaze_own_middles {error}", flush=True)
        gmsh.model.mesh.setOrder(1)
        return (4, 4), (2, 3)


def write_repaired(volume_regions, job, boundary_regions, work):
    volumes = [tag for tags in volume_regions.values() for tag in tags]
    limits = job.get("solid_quality")
    if limits:
        measure, scored = within_solid_limits(limits), solid_score
        shares, goal, least = (REPAIR_REACH, REPAIR_REACH_TO_THICKNESS), REPAIR_GOAL, limits[0]
    else:
        measure, scored, limits = within_solver_limits(SOLVER_LIMITS), score, SOLVER_LIMITS
        shares, goal, least = SOLVER_REPAIR_REACH, SOLVER_REPAIR_GOAL, SCALED_JACOBIAN_LIMIT
    (cell_kind, nodes_per_cell), (side_kind, nodes_per_side) = elevated()
    tags, coordinates, _ = gmsh.model.mesh.getNodes()
    order = np.argsort(tags)
    tags = tags[order]
    points = coordinates.reshape(-1, 3)[order]
    of_kind = lambda kind, tag, size: np.searchsorted(
        tags, gmsh.model.mesh.getElementsByType(kind, tag)[1]
    ).reshape(-1, size)
    before = [of_kind(cell_kind, volume, nodes_per_cell) for volume in volumes]
    uses = np.zeros(len(points), dtype=int)
    for cells in before:
        uses[np.unique(cells[:, :4])] += 1
    shared = np.flatnonzero(uses > 1).tolist()
    diagonal = np.linalg.norm(np.ptp(points, axis=0))
    bad = [cells[scored(points[cells[:, :4]], limits) < 1, :4] for cells in before]
    most_bad = MOST_BAD_CELLS if job.get("solid_quality") else MOST_BAD_SOLVER_CELLS
    if sum(map(len, bad)) > most_bad * sum(map(len, before)):
        return faces_under(np.concatenate(bad), {
            tag: of_kind(side_kind, tag, nodes_per_side)[:, :3]
            for _, tag in gmsh.model.getBoundary([(3, volume) for volume in volumes], oriented=False)
        })
    solids, surfaces, changes, moved, first = [], [], 0, 0.0, points
    started = time.monotonic()
    sheets_of = {
        volume: {
            tag: of_kind(side_kind, tag, nodes_per_side)[:, :3]
            for _, tag in gmsh.model.getBoundary([(3, volume)], oriented=False)
        }
        for volume in volumes
    }
    if job.get("solid_quality"):
        gmsh.model.mesh.clear()
        ctypes.CDLL(None).malloc_trim(0)
    for volume, cells in zip(volumes, before):
        sheets = sheets_of[volume]
        sides = np.concatenate(list(sheets.values()))
        repair = Repair(
            points,
            cells[:, :4],
            sides,
            np.repeat(list(sheets), [len(sheet) for sheet in sheets.values()]),
            measure,
            goal,
            min(shares[0] * diagonal, shares[1] * volume_to_area(points, cells[:, :4], sides)),
            shared,
        )
        poor = np.flatnonzero(scored(points[cells[:, :4]], limits) < goal).tolist()
        points, corners, faces, labels = repair.run(poor).result()
        solids.append(corners)
        surfaces.append((faces, labels))
        changes += repair.changes
        moved = max(moved, repair.moved)
        del repair
    corners = np.concatenate(solids)
    record_mesh_stage("repair", started)
    faces = np.concatenate([faces for faces, _ in surfaces])
    labels = np.concatenate([labels for _, labels in surfaces])
    under = lambda cells: faces_under(cells, {label: faces[labels == label] for label in np.unique(labels).tolist()})
    poor = corners[scored(points[corners], limits) < 1]
    if len(poor):
        return under(poor)
    started = time.monotonic()
    known = np.concatenate(before) if nodes_per_cell == 10 else np.zeros((0, 10), dtype=int)
    changed = np.flatnonzero((points[: len(first)] != first).any(axis=1))
    points, cells = with_middles(points, known, corners, faces, labels, closest_on, changed)
    straight = straight_where_poor(points, cells, least)
    if not job.get("solid_quality") and len(straight[0]) > MOST_STRAIGHT_EDGES * len(cells):
        return under(cells[np.isin(cells[:, 4:], straight[0]).any(axis=1), :4])
    if (scaled_jacobian(points[cells[:, :4]]) * np.sqrt(2) * curvature_ratio_of(points, cells)).min() < least:
        return []
    region_of = {
        tag: index + MESH_TAG_OFFSET
        for index, chosen in enumerate(boundary_regions.values())
        for tag in chosen
    }
    regions = np.array([region_of.get(label, 0) for label in labels.tolist()])
    named = faces[regions > 0]
    parts = [
        index + MESH_TAG_OFFSET for index, chosen in enumerate(volume_regions.values()) for _ in chosen
    ]
    write_mesh(
        f"{work}/mesh.msh",
        points,
        cells,
        np.repeat(parts, [len(solid) for solid in solids]),
        with_face_middles(len(points), cells, named),
        regions[regions > 0],
    )
    record_mesh_stage("write", started)
    if changes:
        print(f"isogaze_repaired_cells {changes} {moved:.6g}", flush=True)
    if len(straight[0]):
        print("isogaze_straight_edges {} {:.6g}".format(len(straight[0]), straight[1]), flush=True)
    return None


def elements_along(narrow):
    return sum(gmsh.model.occ.getMass(1, edge) / size for _, edges, size in narrow for edge in edges)


def linear_mesh():
    tags, coordinates, _ = gmsh.model.mesh.getNodes()
    order = np.argsort(tags)
    cells = np.searchsorted(tags[order], gmsh.model.mesh.getElementsByType(4)[1]).reshape(-1, 4)
    return coordinates.reshape(-1, 3)[order], cells


def sizes_of(mesh):
    points, cells = mesh
    ends = cells[:, np.array(TETRAHEDRON_EDGES)]
    lengths = np.linalg.norm(points[ends[..., 0]] - points[ends[..., 1]], axis=-1).ravel()
    uses = np.maximum(np.bincount(ends.ravel(), minlength=len(points)), 1)
    size = np.bincount(ends.ravel(), np.repeat(lengths, 2), len(points)) / uses
    view = gmsh.view.add("sizes")
    places = points[cells].transpose(0, 2, 1).reshape(-1, 12)
    gmsh.view.addListData(view, "SS", len(cells), np.concatenate([places, size[cells]], axis=1).ravel())
    field = gmsh.model.mesh.field.add("PostView")
    gmsh.model.mesh.field.setNumber(field, "ViewTag", view)
    return field


def refined_at_narrow(faces, sizes, largest_size, remesh, write, first=None, most_elements=0):
    left = ()
    strict = first is None
    for edges_per_turn in NARROW_EDGES_PER_TURN if strict else (0,):
        narrow = narrow_places(faces, largest_size, left, strict)
        if not strict and not 0 < elements_along(narrow) <= most_elements:
            return False
        try:
            left = meshed_with_narrow(narrow, sizes, largest_size, edges_per_turn, remesh, write, first)
        except Exception as error:
            print(f"isogaze_narrow_failed {error}", flush=True)
            return False
        if left is None:
            return True
        faces = sorted({*faces, *left})
    return False


def meshed_with_narrow(narrow, sizes, largest_size, edges_per_turn, remesh, write, first):
    smallest = min((size for _, _, size in narrow), default=largest_size)
    print(f"isogaze_narrow_faces {len(narrow)} {smallest:.6g}", flush=True)
    names = ("Mesh.MeshSizeMin", "Mesh.MeshSizeFromCurvature")
    planned = [gmsh.option.getNumber(name) for name in names]
    fields = set(gmsh.model.mesh.field.list())
    use_smallest(sizes + narrow_sizes(narrow, largest_size) + ([sizes_of(first)] if first else []))
    curvature = 0 if first else max(planned[1], edges_per_turn)
    for name, value in zip(names, (min(planned[0], smallest), curvature)):
        gmsh.option.setNumber(name, value)
    try:
        gmsh.model.mesh.clear()
        remesh()
        return write()
    finally:
        for name, value in zip(names, planned):
            gmsh.option.setNumber(name, value)
        for field in set(gmsh.model.mesh.field.list()) - fields:
            gmsh.model.mesh.field.remove(field)
        use_smallest(sizes)


def mesh_one_solid(volumes, sizes, job, write, work):
    generate_cells(FRONTAL_DELAUNAY, volumes, job)
    open(FIRST_MESH, "w").close()
    first = linear_mesh()
    if (left := write()) is None:
        return
    remesh = lambda: generate_cells(FRONTAL_DELAUNAY, volumes, {**job, "aimed_cells": None})
    most_elements = min(MOST_NARROW_ELEMENTS, (job["cell_limit"] or np.inf) / CELLS_PER_NARROW_ELEMENT)
    if refined_at_narrow(left, sizes, gmsh.option.getNumber("Mesh.MeshSizeMax"), remesh, write, first, most_elements):
        return
    gmsh.model.mesh.clear()
    generate_cells(MESH_ADAPT, volumes, {**job, "size_factor": FINER_ATTEMPT})
    if write() is None:
        return
    stop(DISTORTED, "the repair left cells outside the quality limits")


def bad_share():
    tags, coordinates, _ = gmsh.model.mesh.getNodes()
    order = np.argsort(tags)
    cells = np.searchsorted(tags[order], gmsh.model.mesh.getElementsByType(11)[1]).reshape(-1, 10)
    return (score(coordinates.reshape(-1, 3)[order][cells[:, :4]], SOLVER_LIMITS) < 1).mean()


def narrowest(faces):
    return min(((width_of(face), face) for face in faces), default=(math.inf, None))


def refuse_narrow(faces, largest_size):
    width, face = narrowest(faces)
    if EDGES_TO_WIDTH * width >= largest_size:
        return
    place = ", ".join(f"{1e3 * value:.2f}" for value in gmsh.model.occ.getCenterOfMass(2, face))
    stop(
        INVALID_REQUEST,
        "the cells at narrow faces stay outside the limits of the solver. The narrowest of these faces is "
        f"{1e3 * width:.3g} mm wide, around ({place}) mm, and the elements are {1e3 * largest_size:.3g} mm. "
        "Remove such steps from the geometry, or use smaller elements",
    )


def mesh_for_solver(volumes, surfaces, sizes, job, write):
    largest_size, left = job["maximum_size_m"], surfaces
    remesh = lambda method: (gmsh.model.mesh.clear(), mesh_with(method, volumes, job))
    too_narrow = lambda faces: EDGES_TO_WIDTH * narrowest(faces)[0] < SMALLEST_NARROW_SHARE * largest_size
    if AFTER_A_CRASH in os.environ:
        if too_narrow(surfaces):
            refuse_narrow(surfaces, largest_size)
        if refined_at_narrow(surfaces, sizes, largest_size, lambda: mesh_with(FRONTAL_DELAUNAY, volumes, job), write):
            return True
        refuse_narrow(surfaces, largest_size)
    for method in (FRONTAL_DELAUNAY, MESH_ADAPT):
        try:
            remesh(method)
        except Exception as error:
            if AFTER_A_CRASH in os.environ:
                raise
            print(f"isogaze_fresh_start {error}", flush=True)
            os.environ[AFTER_A_CRASH] = "1"
            os.execv(sys.executable, sys.orig_argv)
        if mesh_accepted(job):
            return False
        if (left := write()) is None:
            return True
        if too_narrow(left):
            if len(gmsh.model.occ.getCurveLoops(narrowest(left)[1])[0]) > 1:
                refuse_narrow(left, largest_size)
            return False
        if method == FRONTAL_DELAUNAY and refined_at_narrow(
            left, sizes, largest_size, lambda: mesh_with(method, volumes, job), write
        ):
            return True
        remesh(method)
        if bad_share() > MOST_BAD_CELLS:
            continue
        move_nodes(job)
        if mesh_accepted(job):
            return False
        print(f"isogaze_settled {settle_curved_cells(gmsh.model, visits=REPAIR_VISITS)}", flush=True)
        if mesh_accepted(job):
            return False
    refuse_narrow(left, largest_size)
    return False


def accept_with_straight_edges(job):
    quality = job.get("solid_quality")
    if not quality or job["element_order"] == 1 or mesh_accepted(job):
        return None
    if not job.get("size_floor_m") or not gmsh.model.occ.getEntities(3):
        return straighten_edges(gmsh.model, quality[0])
    accepted = (quality[0] * np.sqrt(2), ANY_SKEW)
    started = time.monotonic()
    settled = settle_curved_cells(gmsh.model, accepted, visits=REPAIR_VISITS)
    record_mesh_stage("cad_projection", started)
    print(f"isogaze_settled {settled}", flush=True)
    if mesh_accepted(job):
        return None
    started = time.monotonic()
    straight = straighten_edges(gmsh.model, quality[0])
    record_mesh_stage("edge_repair", started)
    if not mesh_accepted(job):
        started = time.monotonic()
        repaired = settle_curved_cells(gmsh.model, accepted, visits=REPAIR_VISITS)
        record_mesh_stage("local_repair", started)
        print(f"isogaze_settled {repaired}", flush=True)
    return straight


def mesh_in(input, work):
    with open(f"{input}/job.json", encoding="utf-8") as file:
        job = json.load(file)
    gmsh.initialize(["gmsh", "-nopopup"], readConfigFiles=False)
    if (
        gmsh.option.getString("General.Version") != job["gmsh_version"]
        or job["occ_version"] not in gmsh.option.getString("General.BuildInfo")
    ):
        stop(UNSUPPORTED_VERSION, "unexpected gmsh or OpenCASCADE version")
    gmsh.option.setNumber("General.Terminal", 1)
    gmsh.option.setNumber("General.NumThreads", 1)
    gmsh.option.setString("Geometry.OCCTargetUnit", "M")
    if job["geometry"].endswith(".brep"):
        gmsh.option.setNumber("Geometry.OCCScaling", METRES_PER_MM)
    gmsh.open(f"{input}/{job['geometry']}")

    tolerance = job["selection_tolerance_m"]
    joined = join_bodies(job["boundaries"], tolerance) if job["joins_bodies"] else {}
    volumes = [tag for _, tag in gmsh.model.getEntities(3)]
    if not volumes:
        stop(INVALID_REQUEST, "geometry has no solid volume")
    surfaces = [
        tag
        for _, tag in gmsh.model.getEntities(2)
        if len(gmsh.model.getAdjacencies(2, tag)[0]) == 1
    ]
    boundary_regions, free_surfaces = assign(
        2, "surface", surfaces, job["boundary_names"], job["boundaries"], tolerance, joined
    )
    volume_regions, free_volumes = assign(
        3, "volume", volumes, job["volume_names"], job["volumes"], tolerance, {}
    )
    if free_volumes:
        stop(INVALID_REQUEST, "volumes without a region: " + describe(3, free_volumes))
    if free_surfaces and job["require_every_boundary"]:
        stop(INVALID_REQUEST, "surfaces without a region: " + describe(2, free_surfaces))

    gmsh.model.removePhysicalGroups()
    largest_edge = job["maximum_size_m"]
    if job["sweep"]:
        boundary_regions, volume_regions, largest_edge = rebuild_as_sweep(
            job, boundary_regions, volume_regions, tolerance
        )
    for dimension, regions in ((2, boundary_regions), (3, volume_regions)):
        for index, tags in enumerate(regions.values()):
            gmsh.model.addPhysicalGroup(dimension, tags, index + MESH_TAG_OFFSET)

    gmsh.option.setNumber("Mesh.MeshSizeMax", largest_edge)
    sizes = local_sizes(job, boundary_regions, volume_regions)
    if job["edges_per_turn"]:
        gmsh.option.setNumber("Mesh.MeshSizeFromCurvature", job["edges_per_turn"])
        if job.get("size_floor_m"):
            gmsh.option.setNumber("Mesh.MeshSizeMin", job["size_floor_m"])
    if job["sweep"]:
        gmsh.model.mesh.generate(3)
    else:
        if job.get("refinement_centre_m"):
            x, y, z = job["refinement_centre_m"]
            field = gmsh.model.mesh.field
            ball = field.add("Ball")
            for key, value in {
                "XCenter": x, "YCenter": y, "ZCenter": z,
                "Radius": largest_edge, "Thickness": 2 * largest_edge,
                "VIn": largest_edge / 2, "VOut": largest_edge,
            }.items():
                field.setNumber(ball, key, value)
            sizes.append(ball)
        use_smallest(sizes)
        if job.get("refined_places"):
            gmsh.model.mesh.setSizeCallback(size_near(job["refined_places"]))
        write = lambda: write_repaired(volume_regions, job, boundary_regions, work)
        if job.get("size_floor_m") and job.get("solid_quality") and len(volumes) == 1:
            mesh_one_solid(volumes, sizes, job, write, work)
            gmsh.finalize()
            return
        if job["element_order"] == 2 and not job.get("solid_quality"):
            if mesh_for_solver(volumes, surfaces, sizes, job, write):
                gmsh.finalize()
                return
            methods = ()
        else:
            methods = (FRONTAL_DELAUNAY, MESH_ADAPT)
        straight = None
        for method in methods:
            gmsh.model.mesh.clear()
            mesh_with(method, volumes, job)
            if job["element_order"] == 1 or mesh_accepted(job):
                break
            move_nodes(job)
            straight = accept_with_straight_edges(job)
            if mesh_accepted(job):
                break
        if straight:
            print("isogaze_straight_edges {} {:.6g}".format(*straight), flush=True)
    gmsh.option.setNumber("Mesh.MshFileVersion", 2.2)
    gmsh.option.setNumber("Mesh.Binary", 0)
    gmsh.option.setNumber("Mesh.SaveAll", 0)
    gmsh.write(f"{work}/mesh.msh")
    gmsh.finalize()
