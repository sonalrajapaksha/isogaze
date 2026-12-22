import json
import sys

sys.path.insert(0, "/usr/local/lib")
import gmsh

INVALID_REQUEST = 65
UNSUPPORTED_VERSION = 78
MESH_TAG_OFFSET = 1
MESH_ADAPT = 1
RELATIVE_MASS = 1e-6


def stop(status, message):
    print("*ERROR " + message, flush=True)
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


def assign(dimension, kind, entities, names, requested, tolerance):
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


def rebuild_as_sweep(sweep, boundary_regions, volume_regions, tolerance):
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
    section = gmsh.model.occ.copy([(2, ends[0][0])])
    gmsh.model.occ.remove([(3, volumes[0])], recursive=True)
    swept = gmsh.model.occ.extrude(
        section,
        *(b - a for a, b in zip(start, end)),
        numElements=[sweep["layers"]],
        recombine=True,
    )
    gmsh.model.occ.synchronize()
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
    return regions, {name: volume for name in volume_regions}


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

    volumes = [tag for _, tag in gmsh.model.getEntities(3)]
    if not volumes:
        stop(INVALID_REQUEST, "geometry has no solid volume")
    surfaces = [
        tag
        for _, tag in gmsh.model.getEntities(2)
        if len(gmsh.model.getAdjacencies(2, tag)[0]) == 1
    ]
    tolerance = job["selection_tolerance_m"]
    boundary_regions, free_surfaces = assign(
        2, "surface", surfaces, job["boundary_names"], job["boundaries"], tolerance
    )
    volume_regions, free_volumes = assign(
        3, "volume", volumes, job["volume_names"], job["volumes"], tolerance
    )
    if free_volumes:
        stop(INVALID_REQUEST, "volumes without a region: " + describe(3, free_volumes))
    if free_surfaces and job["require_every_boundary"]:
        stop(INVALID_REQUEST, "surfaces without a region: " + describe(2, free_surfaces))

    gmsh.model.removePhysicalGroups()
    if job["sweep"]:
        boundary_regions, volume_regions = rebuild_as_sweep(
            job["sweep"], boundary_regions, volume_regions, tolerance
        )
    for dimension, regions in ((2, boundary_regions), (3, volume_regions)):
        for index, tags in enumerate(regions.values()):
            gmsh.model.addPhysicalGroup(dimension, tags, index + MESH_TAG_OFFSET)

    gmsh.option.setNumber("Mesh.MeshSizeMax", job["maximum_size_m"])
    if job["edges_per_turn"]:
        gmsh.option.setNumber("Mesh.MeshSizeFromCurvature", job["edges_per_turn"])
    if job["sweep"]:
        gmsh.model.mesh.generate(3)
    else:
        gmsh.option.setNumber("Mesh.Algorithm", MESH_ADAPT)
        gmsh.option.setNumber("Mesh.OptimizeNetgen", 1)
        gmsh.model.mesh.generate(3)
        gmsh.model.mesh.optimize("Netgen")
        gmsh.model.mesh.setOrder(job["element_order"])
    gmsh.option.setNumber("Mesh.MshFileVersion", 2.2)
    gmsh.option.setNumber("Mesh.Binary", 0)
    gmsh.option.setNumber("Mesh.SaveAll", 0)
    gmsh.write("/work/mesh.msh")
    gmsh.finalize()


try:
    main()
except Exception as error:
    stop(1, f"gmsh: {error}")
