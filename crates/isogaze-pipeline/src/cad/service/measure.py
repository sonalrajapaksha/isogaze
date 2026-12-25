import math

import numpy
from OCP.Bnd import Bnd_Box
from OCP.BRep import BRep_Tool
from OCP.BRepAdaptor import BRepAdaptor_Curve, BRepAdaptor_Curve2d, BRepAdaptor_Surface
from OCP.BRepBndLib import BRepBndLib
from OCP.BRepGProp import BRepGProp, BRepGProp_Face
from OCP.BRepMesh import BRepMesh_IncrementalMesh
from OCP.BRepTools import BRepTools
from OCP.GCPnts import GCPnts_TangentialDeflection
from OCP.GeomAbs import (
    GeomAbs_BSplineSurface,
    GeomAbs_BezierSurface,
    GeomAbs_Circle,
    GeomAbs_Cone,
    GeomAbs_Cylinder,
    GeomAbs_Line,
    GeomAbs_Plane,
    GeomAbs_Sphere,
    GeomAbs_Torus,
)
from OCP.gp import gp_Pnt, gp_Vec
from OCP.GProp import GProp_GProps
from OCP.ShapeAnalysis import ShapeAnalysis_ShapeTolerance
from OCP.TopAbs import TopAbs_EDGE
from OCP.TopLoc import TopLoc_Location

from model import METRES, explore, faces_by_edge, faces_of, is_reversed

SMOOTH_ANGLE_RAD = 0.01
VIEW_ANGLE_RAD = 0.35
VIEW_FRACTION = 1e-3
FREEFORM = (GeomAbs_BSplineSurface, GeomAbs_BezierSurface)


def coordinates(point):
    return [point.X(), point.Y(), point.Z()]


def metres(point):
    return [value * METRES for value in coordinates(point)]


def dot(a, b):
    return sum(x * y for x, y in zip(a, b))


def subtract(a, b):
    return [x - y for x, y in zip(a, b)]


def cross(a, b):
    return [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]


def unit(a):
    length = math.sqrt(dot(a, a))
    return [value / length for value in a] if length else [0.0, 0.0, 0.0]


def distance(a, b):
    return math.dist(a, b)


def bounds(shape, exact):
    box = Bnd_Box()
    if exact:
        BRepBndLib.AddOptimal_s(shape, box, False, False)
    else:
        BRepBndLib.Add_s(shape, box, False)
    box.SetGap(0)
    if box.IsVoid():
        return [0.0] * 3, [0.0] * 3
    return coordinates(box.CornerMin()), coordinates(box.CornerMax())


def bounds_record(shape, exact):
    low, high = bounds(shape, exact)
    return {
        "minimum_m": [value * METRES for value in low],
        "maximum_m": [value * METRES for value in high],
    }


def remembered(measure):
    known = {}

    def once(shape):
        for other, result in known.get(hash(shape), ()):
            if other.IsEqual(shape):
                return result
        result = measure(shape)
        known.setdefault(hash(shape), []).append((shape, result))
        return result

    return once


@remembered
def area(shape):
    properties = GProp_GProps()
    BRepGProp.SurfaceProperties_s(shape, properties)
    return properties.Mass(), properties.CentreOfMass()


@remembered
def volume(shape):
    properties = GProp_GProps()
    BRepGProp.VolumeProperties_s(shape, properties)
    return properties.Mass(), properties.CentreOfMass()


@remembered
def length(edge):
    properties = GProp_GProps()
    BRepGProp.LinearProperties_s(edge, properties)
    return properties.Mass(), properties.CentreOfMass()


@remembered
def normals_of(face):
    return BRepGProp_Face(face)


def outward(face, u, v):
    point, normal = gp_Pnt(), gp_Vec()
    normals_of(face).Normal(u, v, point, normal)
    return coordinates(point), unit(coordinates(normal))


def middle(face):
    first_u, last_u, first_v, last_v = BRepTools.UVBounds_s(face)
    return outward(face, (first_u + last_u) / 2, (first_v + last_v) / 2)


def surface(face):
    adaptor = BRepAdaptor_Surface(face)
    kind = adaptor.GetType()
    point, normal = middle(face)

    def axis_record(axis):
        direction = unit(coordinates(axis.Direction()))
        origin = coordinates(axis.Location())
        arm = subtract(point, origin)
        along = dot(arm, direction)
        away = subtract(arm, [value * along for value in direction])
        return (
            {"axis": direction, "origin_m": [value * METRES for value in origin]},
            dot(normal, away) < 0,
            unit(away),
        )

    if kind == GeomAbs_Plane:
        return {"type": "plane"}, normal
    if kind == GeomAbs_Cylinder:
        cylinder = adaptor.Cylinder()
        record, hollow, _ = axis_record(cylinder.Axis())
        return {
            "type": "cylinder",
            **record,
            "radius_m": cylinder.Radius() * METRES,
            "hollow": hollow,
        }, normal
    if kind == GeomAbs_Cone:
        cone = adaptor.Cone()
        record, hollow, _ = axis_record(cone.Axis())
        return {
            "type": "cone",
            **record,
            "half_angle_rad": abs(cone.SemiAngle()),
            "hollow": hollow,
        }, normal
    if kind == GeomAbs_Sphere:
        sphere = adaptor.Sphere()
        centre = coordinates(sphere.Location())
        return {
            "type": "sphere",
            "origin_m": [value * METRES for value in centre],
            "radius_m": sphere.Radius() * METRES,
            "hollow": dot(normal, subtract(point, centre)) < 0,
        }, normal
    if kind == GeomAbs_Torus:
        torus = adaptor.Torus()
        record, _, away = axis_record(torus.Axis())
        centre = coordinates(torus.Location())
        ring = [c + a * torus.MajorRadius() for c, a in zip(centre, away)]
        return {
            "type": "torus",
            **record,
            "major_radius_m": torus.MajorRadius() * METRES,
            "minor_radius_m": torus.MinorRadius() * METRES,
            "hollow": dot(normal, subtract(point, ring)) < 0,
        }, normal
    return {"type": "freeform", "kernel_type": kernel_name(kind)}, normal


def kernel_name(kind):
    return kind.name.removeprefix("GeomAbs_")


def fingerprint(face):
    size, centre = area(face)
    return {"area": size, "centre": coordinates(centre), "normal": middle(face)[1]}


def curve(edge):
    adaptor = BRepAdaptor_Curve(edge)
    kind = adaptor.GetType()
    if kind == GeomAbs_Line:
        return {"type": "line", "direction": coordinates(adaptor.Line().Direction())}
    if kind == GeomAbs_Circle:
        circle = adaptor.Circle()
        return {
            "type": "circle",
            "axis": coordinates(circle.Axis().Direction()),
            "origin_m": metres(circle.Location()),
            "radius_m": circle.Radius() * METRES,
        }
    return {"type": "freeform", "kernel_type": kernel_name(kind)}


def join(edge, faces, turned):
    if len(faces) == 1:
        return "seam" if BRep_Tool.IsClosed_s(edge, faces[0]) else "open"
    if len(faces) > 2:
        return "crowded"
    adaptor = BRepAdaptor_Curve(edge)
    at = (adaptor.FirstParameter() + adaptor.LastParameter()) / 2
    point, tangent = gp_Pnt(), gp_Vec()
    adaptor.D1(at, point, tangent)
    normals = []
    for face in faces:
        place = BRepAdaptor_Curve2d(edge, face).Value(at)
        normals.append(outward(face, place.X(), place.Y())[1])
    if dot(*normals) > math.cos(SMOOTH_ANGLE_RAD):
        return "smooth"
    direction = coordinates(tangent)
    turn = dot(cross(*normals), direction)
    return "convex" if (turn > 0) != turned(faces[0], edge) else "concave"


def edge_turns():
    known = {}

    def turned(face, edge):
        turns = known.get(hash(face))
        if turns is None:
            turns = known[hash(face)] = {}
            for item in explore(face, TopAbs_EDGE):
                turns.setdefault(hash(item), is_reversed(item))
        return turns.get(hash(edge), is_reversed(edge))

    return turned


def topology_of(body):
    known = body.topology
    if (
        known is None
        or not known.shape.IsEqual(body.shape)
        or known.names != {hash(face): name for name, face in body.faces.items()}
        or known.faces.keys() != body.edges.keys()
    ):
        body.topology = known = Topology(body)
    return known


class Topology:
    def __init__(self, body):
        self.names = {hash(face): name for name, face in body.faces.items()}
        self.shape = body.shape
        found = faces_by_edge(body.shape)
        turned = edge_turns()
        self.faces = {}
        self.joins = {}
        self.neighbours = {name: [] for name in body.faces}
        self.edges = {name: [] for name in body.faces}
        for name, edge in body.edges.items():
            shapes = found[hash(edge)]
            around = [self.names[hash(item)] for item in shapes]
            self.faces[name] = around
            self.joins[name] = join(edge, shapes, turned)
            for face in around:
                self.edges[face].append(name)
                for other in around:
                    if other != face and other not in self.neighbours[face]:
                        self.neighbours[face].append(other)


def document(model, findings, changes):
    bodies, faces, edges = [], [], []
    for body in model.bodies:
        topology = topology_of(body)
        body_area, area_centre = area(body.shape)
        body_volume, volume_centre = volume(body.shape) if body.solid else (None, area_centre)
        bodies.append(
            {
                "id": body.id,
                "part": body.part,
                "kind": "solid" if body.solid else "open_shell",
                "volume_m3": None if body_volume is None else body_volume * METRES**3,
                "area_m2": body_area * METRES**2,
                "centre_m": metres(volume_centre),
                "bounds": bounds_record(body.shape, False),
                "tolerance_m": ShapeAnalysis_ShapeTolerance().Tolerance(body.shape, 1) * METRES,
            }
        )
        for name, face in body.faces.items():
            face_area, centre = area(face)
            shape, normal = surface(face)
            faces.append(
                {
                    "id": name,
                    "body": body.id,
                    "surface": shape,
                    "area_m2": face_area * METRES**2,
                    "centre_m": metres(centre),
                    "normal": normal,
                    "bounds": bounds_record(face, shape["type"] != "freeform"),
                    "colour": body.colours.get(name),
                    "neighbours": topology.neighbours[name],
                }
            )
        for name, edge in body.edges.items():
            edge_length, centre = length(edge)
            adaptor = BRepAdaptor_Curve(edge)
            ends = [
                metres(adaptor.Value(adaptor.FirstParameter())),
                metres(adaptor.Value(adaptor.LastParameter())),
            ]
            edges.append(
                {
                    "id": name,
                    "body": body.id,
                    "curve": curve(edge),
                    "length_m": edge_length * METRES,
                    "ends_m": None if distance(*ends) < 1e-9 else ends,
                    "centre_m": metres(centre),
                    "join": topology.joins[name],
                    "faces": topology.faces[name],
                }
            )
    listed = {face["id"] for face in faces}
    return {
        "version": 1,
        "source": model.source,
        "parts": model.parts,
        "bodies": bodies,
        "faces": faces,
        "edges": edges,
        "tolerances": [
            {**item, "faces": [name for name in item["faces"] if name in listed]}
            for item in model.tolerances
        ],
        "findings": findings,
        "changes": changes,
        "not_read": model.not_read,
    }


def diagonal(shape):
    return distance(*bounds(shape, False))


def view_deviation(model):
    return max(diagonal(body.shape) for body in model.bodies) * VIEW_FRACTION


def triangles(body, deviation):
    BRepMesh_IncrementalMesh(body.shape, deviation, False, VIEW_ANGLE_RAD, False)
    found = {}
    for name, face in body.faces.items():
        location = TopLoc_Location()
        mesh = BRep_Tool.Triangulation_s(face, location)
        if mesh is not None:
            move = location.Transformation()
            points = numpy.array(
                [
                    coordinates(mesh.Node(index).Transformed(move))
                    for index in range(1, mesh.NbNodes() + 1)
                ]
            )
            corners = [mesh.Triangle(index).Get() for index in range(1, mesh.NbTriangles() + 1)]
            found[name] = points[numpy.array(corners) - 1]
    return found


def triangulation(face):
    location = TopLoc_Location()
    mesh = BRep_Tool.Triangulation_s(face, location)
    if mesh is None:
        return None
    move = location.Transformation()
    points = [
        coordinates(mesh.Node(index).Transformed(move)) for index in range(1, mesh.NbNodes() + 1)
    ]
    order = (0, 2, 1) if is_reversed(face) else (0, 1, 2)
    corners = [mesh.Triangle(index).Get() for index in range(1, mesh.NbTriangles() + 1)]
    return numpy.array(points), numpy.array(corners).reshape(-1, 3)[:, order] - 1


def skin(shape):
    deviation = diagonal(shape) * VIEW_FRACTION
    BRepMesh_IncrementalMesh(shape, deviation, False, VIEW_ANGLE_RAD, False)
    points, triangles, faces, first = [], [], [], 0
    for index, face in enumerate(faces_of(shape)):
        found = triangulation(face)
        if found is None:
            continue
        points.append(found[0] * METRES)
        triangles.append(found[1] + first)
        faces.append(numpy.full(len(found[1]), index))
        first += len(found[0])
    if not points:
        points, triangles, faces = [numpy.zeros((0, 3))], [numpy.zeros((0, 3), int)], [numpy.zeros(0, int)]
    return {
        "points_m": numpy.concatenate(points),
        "triangles": numpy.concatenate(triangles),
        "faces": numpy.concatenate(faces),
        "deviation_m": deviation * METRES,
        "volume_m3": volume(shape)[0] * METRES**3,
        "area_m2": area(shape)[0] * METRES**2,
    }


def view(model, bodies):
    deviation = view_deviation(model)
    faces, edges = [], []
    for body in bodies:
        BRepMesh_IncrementalMesh(body.shape, deviation, False, VIEW_ANGLE_RAD, False)
        for name, face in body.faces.items():
            found = triangulation(face)
            if found is None:
                continue
            faces.append(
                {
                    "face": name,
                    "points_m": (found[0] * METRES).tolist(),
                    "triangles": found[1].tolist(),
                }
            )
        for name, edge in body.edges.items():
            points = GCPnts_TangentialDeflection(
                BRepAdaptor_Curve(edge), VIEW_ANGLE_RAD, deviation
            )
            edges.append(
                {
                    "edge": name,
                    "points_m": [
                        metres(points.Value(index)) for index in range(1, points.NbPoints() + 1)
                    ],
                }
            )
    return {
        "version": 1,
        "source_sha256": model.source["sha256"],
        "deviation_m": deviation * METRES,
        "faces": faces,
        "edges": edges,
    }
