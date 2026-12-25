from dataclasses import dataclass, field

from OCP.TopAbs import TopAbs_EDGE, TopAbs_FACE, TopAbs_REVERSED, TopAbs_VERTEX
from OCP.TopExp import TopExp, TopExp_Explorer
from OCP.TopoDS import TopoDS
from OCP.TopTools import TopTools_IndexedMapOfShape
from OCP.BRep import BRep_Tool

from outcome import refuse

METRES = 1e-3
MAXIMUM_BODIES = 2_000
MAXIMUM_FACES = 50_000
MAXIMUM_EDGES = 200_000


def faces_of(shape):
    found = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_FACE, found)
    return [TopoDS.Face_s(found.FindKey(index)) for index in range(1, found.Extent() + 1)]


def edges_of(shape):
    found = TopTools_IndexedMapOfShape()
    TopExp.MapShapes_s(shape, TopAbs_EDGE, found)
    edges = [TopoDS.Edge_s(found.FindKey(index)) for index in range(1, found.Extent() + 1)]
    return [edge for edge in edges if not BRep_Tool.Degenerated_s(edge)]


def faces_by_edge(shape):
    found = {}
    for face in faces_of(shape):
        for edge in explore(face, TopAbs_EDGE):
            around = found.setdefault(hash(edge), [])
            if not around or not around[-1].IsSame(face):
                around.append(face)
    return found


@dataclass
class Body:
    id: str
    part: str
    shape: object
    solid: bool
    faces: dict = field(default_factory=dict)
    edges: dict = field(default_factory=dict)
    colours: dict = field(default_factory=dict)
    topology: object = None


class Model:
    def __init__(self, source):
        self.source = source
        self.parts = []
        self.bodies = []
        self.tolerances = []
        self.not_read = []
        self.declared = []
        self.next_face = 1
        self.next_edge = 1

    def add_part(self, name, parent, colour, placement):
        if len(self.parts) >= MAXIMUM_BODIES:
            refuse(f"the file places more than {MAXIMUM_BODIES} parts")
        identifier = f"part-{len(self.parts) + 1}"
        self.parts.append(
            {
                "id": identifier,
                "parent": parent,
                "name": name,
                "colour": colour,
                "placement": placement,
            }
        )
        return identifier

    def add_body(self, part, shape, solid):
        if len(self.bodies) >= MAXIMUM_BODIES:
            refuse(f"the file has more than {MAXIMUM_BODIES} bodies")
        body = Body(f"body-{len(self.bodies) + 1}", part, shape, solid)
        self.bodies.append(body)
        self.name_entities(body)
        return body

    def name_entities(self, body):
        known = {hash(face) for face in body.faces.values()}
        for face in faces_of(body.shape):
            if hash(face) not in known:
                body.faces[f"face-{self.next_face}"] = face
                self.next_face += 1
        known = {hash(edge) for edge in body.edges.values()}
        for edge in edges_of(body.shape):
            if hash(edge) not in known:
                body.edges[f"edge-{self.next_edge}"] = edge
                self.next_edge += 1
        if self.next_face > MAXIMUM_FACES or self.next_edge > MAXIMUM_EDGES:
            refuse(
                f"the file has more than {MAXIMUM_FACES} faces or {MAXIMUM_EDGES} edges"
            )

    def replace(self, body, shape, follow):
        joined = []
        for names, listed, kind in (
            (body.faces, faces_of(shape), TopoDS.Face_s),
            (body.edges, edges_of(shape), TopoDS.Edge_s),
        ):
            free = list(listed)
            present = {hash(item) for item in free}
            kept = {}
            for name, old in names.items():
                for new in follow(old):
                    match = next((item for item in free if item.IsSame(new)), None)
                    if match is not None:
                        free.remove(match)
                        kept[name] = kind(match)
                        break
                else:
                    if names is body.faces and any(hash(new) in present for new in follow(old)):
                        joined.append(name)
            names.clear()
            names.update(kept)
        body.colours = {
            name: colour for name, colour in body.colours.items() if name in body.faces
        }
        body.shape = shape
        self.name_entities(body)
        return joined

    def identifier(self, body, shape):
        for names in (body.faces, body.edges):
            for name, item in names.items():
                if item.IsSame(shape):
                    return name
        return None


def is_reversed(shape):
    return shape.Orientation() == TopAbs_REVERSED


def explore(shape, kind, avoid=None):
    explorer = (
        TopExp_Explorer(shape, kind) if avoid is None else TopExp_Explorer(shape, kind, avoid)
    )
    while explorer.More():
        yield explorer.Current()
        explorer.Next()


def vertices_of(shape):
    return [TopoDS.Vertex_s(item) for item in explore(shape, TopAbs_VERTEX)]
