import json
import math
import sys

sys.path.insert(0, "/usr/local/lib")
import gmsh

INVALID_REQUEST = 65
UNSUPPORTED_VERSION = 78
MESH_TAG_OFFSET = 1
MESH_ADAPT = 1
FRONTAL_DELAUNAY = 6
MOST_ELASTIC_CELLS = 40_000
ANY_SKEW = 0.999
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


def mesh_solids(volumes, retry):
    try:
        gmsh.model.mesh.generate(3)
    except Exception as error:
        if "impossible to mesh periodic surface" in str(error).lower():
            gmsh.model.mesh.clear()
            gmsh.option.setNumber("Mesh.IgnorePeriodicity", 1)
            gmsh.option.setNumber("Mesh.MinimumCurvePoints", 4)
            gmsh.option.setNumber("Mesh.MinimumCirclePoints", 24)
            gmsh.option.setNumber("Mesh.Algorithm", MESH_ADAPT)
            gmsh.model.mesh.generate(3)
        else:
            faces = [tag for dim, tag in gmsh.model.mesh.getLastEntityError() if dim == 2]
            if not faces:
                raise
            gmsh.model.mesh.clear()
            for face in faces:
                gmsh.model.mesh.setAlgorithm(2, face, MESH_ADAPT)
            gmsh.model.mesh.generate(3)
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
    corners = cells[:, :4]
    raw = scaled_jacobian(corners)
    if not np.all(raw >= limits[0]) or not np.all(raw * np.sqrt(2) * curvature_ratio(cells) >= limits[0]):
        return False
    a, b, c, d = corners.transpose(1, 0, 2)
    determinant = np.sum(np.cross(b - a, c - a) * (d - a), axis=1)
    lengths = np.linalg.norm(corners[:, EDGES[:, 0]] - corners[:, EDGES[:, 1]], axis=-1)
    longest = lengths.max(axis=1)
    if np.max(longest / lengths.min(axis=1)) > limits[1]:
        return False
    area = sum(np.linalg.norm(np.cross(q - p, r - p), axis=1) / 2
               for p, q, r in ((a, b, c), (a, b, d), (a, c, d), (b, c, d)))
    return bool(np.max(longest * area / (np.sqrt(6) * determinant)) <= limits[1])


def record_mesh_stage(label, started):
    elapsed = round((time.monotonic() - started) * 1000)
    count = sum(len(gmsh.model.mesh.getElementsByType(kind)[0]) for kind in (4, 11))
    print(f"isogaze_mesh_stage {label} {elapsed} {count}", flush=True)


def mesh_with(surface_algorithm, volumes, job):
    gmsh.option.setNumber("Mesh.MeshSizeFactor", 1)
    gmsh.option.setNumber("Mesh.Algorithm", surface_algorithm)
    gmsh.option.setNumber("Mesh.OptimizeNetgen", 0)
    retry = job.get("refinement_centre_m")
    heavy = job.get("solid_quality") and len(volumes) == 1 and gmsh.model.occ.getMass(3, volumes[0]) > 10_000 * job["maximum_size_m"] ** 3
    gmsh.option.setNumber("Mesh.Algorithm3D", 10 if heavy else 1)
    try:
        started = time.monotonic()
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
    if not job.get("size_floor_m") or min(gmsh.model.mesh.getElementQualities(cells, "minSICN"), default=0) < 0.25:
        started = time.monotonic()
        gmsh.model.mesh.optimize("Netgen")
        record_mesh_stage("netgen", started)
    started = time.monotonic()
    gmsh.model.mesh.setOrder(job["element_order"])
    record_mesh_stage("elevate", started)
    if job["element_order"] == 1 or mesh_accepted(job):
        return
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


def accept_with_straight_edges(job):
    quality = job.get("solid_quality")
    if not quality or job["element_order"] == 1 or mesh_accepted(job):
        return None
    if not job.get("size_floor_m") or not gmsh.model.occ.getEntities(3):
        return straighten_edges(gmsh.model, quality[0])
    started = time.monotonic()
    settled = settle_curved_cells(gmsh.model, (quality[0], ANY_SKEW), deadline=time.monotonic() + 0.5)
    record_mesh_stage("cad_projection", started)
    print(f"isogaze_settled {settled}", flush=True)
    if mesh_accepted(job):
        return None
    started = time.monotonic()
    straight = straighten_edges(gmsh.model, quality[0])
    record_mesh_stage("edge_repair", started)
    if not mesh_accepted(job):
        started = time.monotonic()
        repaired = settle_curved_cells(gmsh.model, (quality[0], ANY_SKEW), deadline=time.monotonic() + 0.5)
        record_mesh_stage("local_repair", started)
        print(f"isogaze_settled {repaired}", flush=True)
    return straight


def main():
    with open("/input/job.json", encoding="utf-8") as file:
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
    gmsh.open("/input/" + job["geometry"])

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
        if sizes:
            field = gmsh.model.mesh.field
            smallest = field.add("Min")
            field.setNumbers(smallest, "FieldsList", sizes)
            field.setAsBackgroundMesh(smallest)
        if job.get("refined_places"):
            gmsh.model.mesh.setSizeCallback(size_near(job["refined_places"]))
        for method in (FRONTAL_DELAUNAY, MESH_ADAPT):
            gmsh.model.mesh.clear()
            mesh_with(method, volumes, job)
            if job["element_order"] == 2 and not job.get("solid_quality") and not mesh_accepted(job):
                print(f"isogaze_settled {settle_curved_cells(gmsh.model)}", flush=True)
            straight = accept_with_straight_edges(job)
            if job["element_order"] == 1 or mesh_accepted(job):
                break
        if straight:
            print("isogaze_straight_edges {} {:.6g}".format(*straight), flush=True)
    gmsh.option.setNumber("Mesh.MshFileVersion", 2.2)
    gmsh.option.setNumber("Mesh.Binary", 0)
    gmsh.option.setNumber("Mesh.SaveAll", 0)
    gmsh.write("/work/mesh.msh")
    gmsh.finalize()


try:
    main()
except Exception as error:
    stop(1, f"gmsh: {error}")
