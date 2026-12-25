import json
import math
import sys

sys.path.insert(0, "/usr/local/lib")
import gmsh
import numpy as np

INVALID_REQUEST = 65
UNSUPPORTED_VERSION = 78
SAME_MEASURE = 1e-4
FRONTAL_DELAUNAY = 6
SEGMENTS_PER_TURN = 24


def stop(status, message):
    print("\n*ERROR " + message, flush=True)
    sys.exit(status)


def entity(dimension, wanted, candidates, tolerance):
    found = [
        tag
        for tag in candidates
        if abs(gmsh.model.occ.getMass(dimension, tag) - wanted["measure"])
        <= SAME_MEASURE * wanted["measure"]
        and math.dist(gmsh.model.occ.getCenterOfMass(dimension, tag), wanted["centre_m"])
        <= tolerance
    ]
    if len(found) != 1:
        stop(INVALID_REQUEST, f"{wanted['id']} fits {len(found)} shapes of the geometry")
    return found[0]


def face_view(name, tag):
    tags, coordinates, _ = gmsh.model.mesh.getNodes(2, tag, includeBoundary=True)
    tags, first = np.unique(tags, return_index=True)
    points = coordinates.reshape(-1, 3)[first]
    corners = np.searchsorted(tags, gmsh.model.mesh.getElementsByType(2, tag)[1]).reshape(-1, 3)
    if not len(corners):
        stop(INVALID_REQUEST, f"{name} has no triangles")
    centres = points[corners].mean(axis=1)
    nearest = np.array(gmsh.model.getClosestPoint(2, tag, centres.ravel())[0]).reshape(-1, 3)
    view = {"face": name, "points_m": points.tolist(), "triangles": corners.tolist()}
    return view, float(np.linalg.norm(centres - nearest, axis=1).max())


def edge_view(name, tag):
    _, coordinates, places = gmsh.model.mesh.getNodes(
        1, tag, includeBoundary=True, returnParametricCoord=True
    )
    _, first = np.unique(places, return_index=True)
    points = coordinates.reshape(-1, 3)[first].tolist()
    is_closed = not gmsh.model.getBoundary([(1, tag)], combined=True)
    if is_closed and points[0] != points[-1]:
        points.append(points[0])
    return {"edge": name, "points_m": points}


def main():
    with open("/input/job.json", encoding="utf-8") as file:
        job = json.load(file)
    gmsh.initialize(["gmsh", "-nopopup"], readConfigFiles=False)
    if (
        gmsh.option.getString("General.Version") != job["gmsh_version"]
        or job["occ_version"] not in gmsh.option.getString("General.BuildInfo")
    ):
        stop(UNSUPPORTED_VERSION, "unexpected gmsh or OpenCASCADE version")
    gmsh.option.setNumber("General.NumThreads", 1)
    gmsh.option.setString("Geometry.OCCTargetUnit", "M")
    gmsh.open("/input/geometry.step")
    surfaces = [tag for _, tag in gmsh.model.getEntities(2)]
    faces = {
        face["id"]: entity(2, face, surfaces, job["tolerance_m"]) for face in job["faces"]
    }
    chosen = [(2, tag) for tag in faces.values()]
    around = sorted({abs(tag) for _, tag in gmsh.model.getBoundary(chosen, False, False)})
    edges = {edge["id"]: entity(1, edge, around, job["tolerance_m"]) for edge in job["edges"]}
    gmsh.model.setVisibility(gmsh.model.getEntities(), 0)
    gmsh.model.setVisibility(chosen, 1, recursive=True)
    gmsh.option.setNumber("Mesh.MeshOnlyVisible", 1)
    gmsh.option.setNumber("Mesh.MeshSizeMax", job["size_m"])
    gmsh.option.setNumber("Mesh.MeshSizeFromCurvature", SEGMENTS_PER_TURN)
    gmsh.option.setNumber("Mesh.Algorithm", FRONTAL_DELAUNAY)
    gmsh.model.mesh.generate(2)
    views = [face_view(name, tag) for name, tag in faces.items()]
    result = {
        "version": 1,
        "source_sha256": job["source_sha256"],
        "deviation_m": max(distance for _, distance in views),
        "faces": [view for view, _ in views],
        "edges": [edge_view(name, tag) for name, tag in edges.items()],
    }
    with open("/work/view.json", "w", encoding="utf-8") as file:
        json.dump(result, file, allow_nan=False, separators=(",", ":"))
    gmsh.finalize()


try:
    main()
except Exception as error:
    stop(1, f"gmsh: {error}")
