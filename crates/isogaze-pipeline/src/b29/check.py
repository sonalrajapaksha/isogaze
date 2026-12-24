import json
import math
import sys

sys.path.insert(0, "/usr/local/lib")
import gmsh

INVALID_REQUEST = 65
UNSUPPORTED_VERSION = 78
MESH_ADAPT = 1
DELAUNAY_3D = 1
REGULAR_TET_ASPECT_FACTOR = math.sqrt(6.0) / 12.0


def write_result(payload):
    with open("/work/result.json", "w", encoding="utf-8") as handle:
        json.dump(payload, handle)


def fail(cause, reason, extra=None):
    payload = {
        "ok": False,
        "cause": cause,
        "reason": reason,
        "simplifications": [],
    }
    if extra:
        payload.update(extra)
    write_result(payload)
    sys.exit(0)


def vec_sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def vec_cross(a, b):
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def vec_dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def vec_norm(a):
    return math.sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])


def tet_metrics(p0, p1, p2, p3):
    e01 = vec_sub(p1, p0)
    e02 = vec_sub(p2, p0)
    e03 = vec_sub(p3, p0)
    e12 = vec_sub(p2, p1)
    e13 = vec_sub(p3, p1)
    e23 = vec_sub(p3, p2)

    det = vec_dot(vec_cross(e01, e02), e03)
    volume = det / 6.0

    l01 = vec_norm(e01)
    l02 = vec_norm(e02)
    l03 = vec_norm(e03)
    l12 = vec_norm(e12)
    l13 = vec_norm(e13)
    l23 = vec_norm(e23)
    max_edge = max(l01, l02, l03, l12, l13, l23)

    a0 = 0.5 * vec_norm(vec_cross(e01, e02))
    a1 = 0.5 * vec_norm(vec_cross(e01, e03))
    a2 = 0.5 * vec_norm(vec_cross(e02, e03))
    a3 = 0.5 * vec_norm(vec_cross(e12, e13))
    surface = a0 + a1 + a2 + a3

    if volume <= 0.0 or surface <= 0.0 or max_edge <= 0.0:
        return volume, -1.0, float("inf")

    inradius = 3.0 * volume / surface
    aspect = (max_edge / inradius) * REGULAR_TET_ASPECT_FACTOR

    corners = (
        (l01, l02, l03),
        (l01, l12, l13),
        (l02, l12, l23),
        (l03, l13, l23),
    )
    min_sj = 1.0
    for a, b, c in corners:
        denom = a * b * c
        if denom <= 0.0:
            return volume, -1.0, float("inf")
        sj = abs(det) / denom
        if sj < min_sj:
            min_sj = sj
    return volume, min_sj, aspect


def tri_area(p0, p1, p2):
    return 0.5 * vec_norm(vec_cross(vec_sub(p1, p0), vec_sub(p2, p0)))


def main():
    with open("/input/job.json", encoding="utf-8") as handle:
        job = json.load(handle)

    gmsh.initialize(["gmsh", "-nopopup"], readConfigFiles=False)
    if (
        gmsh.option.getString("General.Version") != job["gmsh_version"]
        or job["occ_version"] not in gmsh.option.getString("General.BuildInfo")
    ):
        gmsh.finalize()
        sys.exit(UNSUPPORTED_VERSION)

    gmsh.option.setNumber("General.Terminal", 1)
    gmsh.option.setNumber("General.NumThreads", 1)
    gmsh.option.setString("Geometry.OCCTargetUnit", "M")
    gmsh.option.setNumber("Geometry.OCCFixDegenerated", 0)
    gmsh.option.setNumber("Geometry.OCCFixSmallEdges", 0)
    gmsh.option.setNumber("Geometry.OCCFixSmallFaces", 0)
    gmsh.option.setNumber("Geometry.OCCSewFaces", 0)

    try:
        gmsh.model.occ.importShapes("/input/geometry.step")
        gmsh.model.occ.synchronize()
    except Exception as error:
        gmsh.finalize()
        fail("step_import_error", f"STEP import failed: {error}")

    volumes = [tag for _, tag in gmsh.model.getEntities(3)]
    all_surfaces = [tag for _, tag in gmsh.model.getEntities(2)]
    if not volumes:
        gmsh.finalize()
        fail(
            "no_solid_volume",
            f"geometry contains 0 solid volumes and {len(all_surfaces)} surfaces",
            {"solid_count": 0, "surface_count": len(all_surfaces)},
        )

    boundary_surfaces = [
        tag
        for tag in all_surfaces
        if len(gmsh.model.getAdjacencies(2, tag)[0]) >= 1
    ]
    if not boundary_surfaces:
        boundary_surfaces = all_surfaces

    try:
        source_volume_m3 = sum(gmsh.model.occ.getMass(3, tag) for tag in volumes)
        source_area_m2 = sum(gmsh.model.occ.getMass(2, tag) for tag in boundary_surfaces)
        xmin, ymin, zmin, xmax, ymax, zmax = gmsh.model.getBoundingBox(-1, -1)
    except Exception as error:
        gmsh.finalize()
        fail("invalid_geometry_measure", f"failed to measure source geometry: {error}")

    diag = math.sqrt(
        (xmax - xmin) ** 2 + (ymax - ymin) ** 2 + (zmax - zmin) ** 2
    )
    if (
        not math.isfinite(source_volume_m3)
        or source_volume_m3 <= 0.0
        or not math.isfinite(source_area_m2)
        or source_area_m2 <= 0.0
        or not math.isfinite(diag)
        or diag <= 0.0
    ):
        gmsh.finalize()
        fail(
            "invalid_geometry_measure",
            f"non-positive or non-finite geometry measure (volume={source_volume_m3}, area={source_area_m2}, diag={diag})",
            {
                "solid_count": len(volumes),
                "surface_count": len(boundary_surfaces),
            },
        )

    max_size = diag / 8.0
    min_size = diag / 80.0
    gmsh.option.setNumber("Mesh.MeshSizeMin", min_size)
    gmsh.option.setNumber("Mesh.MeshSizeMax", max_size)
    gmsh.option.setNumber("Mesh.MeshSizeFromCurvature", 12)
    gmsh.option.setNumber("Mesh.Algorithm", MESH_ADAPT)
    gmsh.option.setNumber("Mesh.Algorithm3D", DELAUNAY_3D)
    gmsh.option.setNumber("Mesh.OptimizeNetgen", 1)

    try:
        gmsh.model.mesh.generate(3)
        gmsh.model.mesh.optimize("Netgen")
    except Exception as error:
        gmsh.finalize()
        fail(
            "mesh_generation_error",
            f"3D mesh generation failed: {error}",
            {
                "solid_count": len(volumes),
                "surface_count": len(boundary_surfaces),
                "source_volume_m3": source_volume_m3,
                "source_area_m2": source_area_m2,
            },
        )

    node_tags, node_coords, _ = gmsh.model.mesh.getNodes()
    coords = {}
    for index, tag in enumerate(node_tags):
        base = index * 3
        coords[int(tag)] = (
            float(node_coords[base]),
            float(node_coords[base + 1]),
            float(node_coords[base + 2]),
        )

    elem_types_3d, _, elem_nodes_3d = gmsh.model.mesh.getElements(3)
    tet_count = 0
    inverted_elements = 0
    mesh_volume_m3 = 0.0
    min_tet_volume_m3 = float("inf")
    min_scaled_jacobian = 1.0
    max_aspect_ratio = 1.0

    for etype, nodes in zip(elem_types_3d, elem_nodes_3d):
        if etype != 4:
            continue
        for index in range(0, len(nodes), 4):
            p0 = coords[int(nodes[index])]
            p1 = coords[int(nodes[index + 1])]
            p2 = coords[int(nodes[index + 2])]
            p3 = coords[int(nodes[index + 3])]
            vol, sj, ar = tet_metrics(p0, p1, p2, p3)
            tet_count += 1
            if vol <= 0.0:
                inverted_elements += 1
            mesh_volume_m3 += abs(vol)
            if vol < min_tet_volume_m3:
                min_tet_volume_m3 = vol
            if sj < min_scaled_jacobian:
                min_scaled_jacobian = sj
            if ar > max_aspect_ratio:
                max_aspect_ratio = ar

    elem_types_2d, _, elem_nodes_2d = gmsh.model.mesh.getElements(2)
    tri_count = 0
    mesh_area_m2 = 0.0
    for etype, nodes in zip(elem_types_2d, elem_nodes_2d):
        if etype != 2:
            continue
        for index in range(0, len(nodes), 3):
            p0 = coords[int(nodes[index])]
            p1 = coords[int(nodes[index + 1])]
            p2 = coords[int(nodes[index + 2])]
            mesh_area_m2 += tri_area(p0, p1, p2)
            tri_count += 1

    gmsh.finalize()

    if tet_count == 0:
        fail(
            "mesh_generation_error",
            "mesher produced 0 tetrahedra",
            {
                "solid_count": len(volumes),
                "surface_count": len(boundary_surfaces),
                "source_volume_m3": source_volume_m3,
                "source_area_m2": source_area_m2,
            },
        )

    volume_rel_dev = abs(mesh_volume_m3 - source_volume_m3) / source_volume_m3
    area_rel_dev = abs(mesh_area_m2 - source_area_m2) / source_area_m2

    write_result(
        {
            "ok": True,
            "solid_count": len(volumes),
            "surface_count": len(boundary_surfaces),
            "node_count": len(coords),
            "tet_count": tet_count,
            "surface_tri_count": tri_count,
            "inverted_elements": inverted_elements,
            "source_volume_m3": source_volume_m3,
            "mesh_volume_m3": mesh_volume_m3,
            "volume_relative_deviation": volume_rel_dev,
            "source_area_m2": source_area_m2,
            "mesh_area_m2": mesh_area_m2,
            "area_relative_deviation": area_rel_dev,
            "minimum_tet_volume_m3": min_tet_volume_m3 if math.isfinite(min_tet_volume_m3) else None,
            "minimum_scaled_jacobian": min_scaled_jacobian if math.isfinite(min_scaled_jacobian) else None,
            "maximum_aspect_ratio": max_aspect_ratio if math.isfinite(max_aspect_ratio) else None,
            "simplifications": [],
        }
    )


try:
    main()
except SystemExit:
    raise
except Exception as error:
    fail("container_error", f"b29 checker crashed: {error}")
