import math
import re
from collections import defaultdict
from pathlib import Path

from OCP.BOPAlgo import BOPAlgo_ArgumentAnalyzer, BOPAlgo_SelfIntersect
from OCP.BRep import BRep_Builder, BRep_Tool
from OCP.BRepAdaptor import BRepAdaptor_Surface
from OCP.BRepAlgoAPI import BRepAlgoAPI_Defeaturing
from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeSolid, BRepBuilderAPI_Sewing
from OCP.BRepCheck import BRepCheck_Analyzer
from OCP.BRepClass3d import BRepClass3d_SolidClassifier
from OCP.BRepExtrema import BRepExtrema_DistShapeShape
from OCP.BRepTopAdaptor import BRepTopAdaptor_FClass2d
from OCP.BRepTools import BRepTools, BRepTools_ReShape
from OCP.gp import gp_Dir, gp_Lin, gp_Pnt, gp_Pnt2d
from OCP.IntCurvesFace import IntCurvesFace_ShapeIntersector
from OCP.ShapeFix import ShapeFix_FixSmallFace, ShapeFix_Shape, ShapeFix_Wireframe
from OCP.ShapeUpgrade import ShapeUpgrade_UnifySameDomain
from OCP.TopAbs import TopAbs_IN, TopAbs_OUT, TopAbs_SHELL, TopAbs_SOLID, TopAbs_WIRE
from OCP.TopLoc import TopLoc_Location
from OCP.TopoDS import TopoDS, TopoDS_Compound, TopoDS_Shell

from measure import (
    area,
    bounds,
    diagonal,
    distance,
    dot,
    length,
    metres,
    outward,
    surface,
    topology_of,
    triangles,
    view_deviation,
    volume,
)
from model import METRES, edges_of, explore, faces_of
import step
from crossing import touching
from outcome import Refusal, refuse

WORK = Path("/work")
ROUND_TRIPS = 4
SETTLED = 1e-9
WRITTEN_DIFFERENCE = 1e-6
FULL_TURN = 2 * math.pi - 1e-3
LARGEST_LIKELY = 10_000.0
SMALLEST_LIKELY = 1.0
SAME_FACE = 1e-6
CHECKED_FACES = 1_000
TOUCHING = 1e-3
ENTITY = re.compile(r"\b(?:body|face|edge)-\d+\b")
DECLARED_MISMATCH = 0.01
DEFAULTS = {
    "small_edge_m": 1e-3,
    "sliver_width_m": 5e-4,
    "small_radius_m": 1e-2,
    "small_detail_m": 1e-2,
    "thin_wall_m": 5e-3,
    "gap_m": 2e-3,
}


def limits(model, asked):
    size = max(diagonal(body.shape) for body in model.bodies)
    chosen = {
        name: size * fraction if asked[name] is None else asked[name] / METRES
        for name, fraction in DEFAULTS.items()
    }
    chosen["volume"] = asked["maximum_volume_change"]
    chosen["area"] = asked["maximum_area_change"]
    return chosen


def millimetres(value):
    return f"{value:.4g} mm"


class Report:
    def __init__(self):
        self.findings = []
        self.changes = []

    def add(self, kind, message, body, faces=(), edges=(), size=None, at=None, change=None):
        entry = {
            "message": message,
            "size_m": None if size is None else size * METRES,
            "at_m": at and [value * METRES for value in at],
            "bodies": [item.id for item in (body if isinstance(body, list) else [body])],
            "faces": list(faces),
            "edges": list(edges),
        }
        self.findings.append({"kind": kind, **entry})
        if change:
            self.changes.append(
                {
                    "id": f"change-{len(self.changes) + 1}",
                    "kind": change,
                    "reason": message,
                    "size_m": (size or 0.0) * METRES,
                    "bodies": entry["bodies"],
                    "faces": entry["faces"],
                    "edges": entry["edges"],
                    "state": "proposed",
                    "effect": None,
                    "skipped": None,
                }
            )


    def repeat(self, body, findings, changes, other):
        names = {body.id: other.id}
        for items, list_of in ((lambda one: one.faces, faces_of), (lambda one: one.edges, edges_of)):
            ids = [{hash(shape): name for name, shape in items(one).items()} for one in (body, other)]
            names.update(
                (ids[0][hash(old)], ids[1][hash(new)])
                for old, new in zip(list_of(body.shape), list_of(other.shape))
            )
        move = other.shape.Location().Multiplied(body.shape.Location().Inverted()).Transformation()

        def moved(point):
            place = gp_Pnt(*(value / METRES for value in point)).Transformed(move)
            return [value * METRES for value in (place.X(), place.Y(), place.Z())]

        def renamed(entry):
            text = "reason" if "reason" in entry else "message"
            return {
                **entry,
                **{key: [names[name] for name in entry[key]] for key in ("bodies", "faces", "edges")},
                text: ENTITY.sub(lambda found: names.get(found[0], found[0]), entry[text]),
            }

        for entry in findings:
            self.findings.append({**renamed(entry), "at_m": entry["at_m"] and moved(entry["at_m"])})
        for entry in changes:
            self.changes.append({**renamed(entry), "id": f"change-{len(self.changes) + 1}"})


def examine(model, allowed, review=True):
    report = Report()
    check_size(model, report)
    known = {}
    deviation = view_deviation(model) if review else None
    for body in model.bodies:
        own = hash(body.shape.Located(TopLoc_Location()))
        if own in known:
            report.repeat(*known[own], body)
            continue
        first = len(report.findings), len(report.changes)
        examine_body(model, report, body, allowed, deviation)
        known[own] = body, report.findings[first[0] :], report.changes[first[1] :]
    find_repeated_bodies(report, model)
    return report.findings, report.changes


def examine_body(model, report, body, allowed, deviation):
    topology = topology_of(body)
    measured = {name: area(face) for name, face in body.faces.items()}
    kinds = {name: surface(face) for name, face in body.faces.items()}
    duplicates = find_duplicates(report, body, measured, kinds)
    find_openings(report, body, topology, allowed)
    slivers = find_slivers(report, body, topology, measured, allowed, duplicates)
    find_small_edges(report, body, topology, allowed, slivers)
    if deviation is None:
        return
    holes = find_round_features(report, body, topology, kinds, allowed)
    find_details(report, body, topology, holes, allowed)
    check_shape(model, report, body, kinds, deviation)
    if body.solid and len(body.faces) <= CHECKED_FACES:
        find_thin_walls(report, body, kinds, allowed)


def note_unchecked(model, body, what):
    entry = {
        "entity": what,
        "count": len(body.faces),
        "meaning": f"{body.id} has more than {CHECKED_FACES} faces, so this check did not run",
    }
    if entry not in model.not_read:
        model.not_read.append(entry)


def check_size(model, report):
    corners = [bounds(body.shape, False) for body in model.bodies]
    low = [min(corner[0][axis] for corner in corners) for axis in range(3)]
    high = [max(corner[1][axis] for corner in corners) for axis in range(3)]
    size = distance(low, high)
    if not SMALLEST_LIKELY <= size <= LARGEST_LIKELY:
        report.add(
            "unlikely_size",
            f"The model is {size * METRES:.4g} m across in the declared unit, "
            f"{model.source['unit']}. Check the unit before you use it",
            model.bodies,
            size=size,
        )
    for title, declared, bodies in model.declared:
        measured = {
            "volume": sum(volume(body.shape)[0] for body in bodies if body.solid),
            "area": sum(area(body.shape)[0] for body in bodies),
        }
        for name, value in declared.items():
            if abs(measured[name] - value) > DECLARED_MISMATCH * max(abs(value), 1e-12):
                power = {"volume": 3, "area": 2}[name]
                report.add(
                    "size_mismatch",
                    f"{title}: the file states a {name} of {value * METRES**power:.6g} m{power}, "
                    f"but the shape has {measured[name] * METRES**power:.6g} m{power}. "
                    "The unit or the shape in the file is wrong",
                    bodies,
                )


def find_openings(report, body, topology, allowed):
    loose = [name for name, kind in topology.joins.items() if kind == "open"]
    if not loose:
        return
    size, at = 0.0, None
    matched = True
    for name in loose:
        nearest, place = min(
            (
                edge_offset(body.edges[name], body.edges[other])
                for other in loose
                if other != name
            ),
            default=(math.inf, None),
            key=lambda item: item[0],
        )
        if nearest > allowed["gap_m"]:
            matched = False
        elif nearest >= size:
            size, at = nearest, place
    faces = sorted({face for name in loose for face in topology.faces[name]})
    if matched:
        report.add(
            "gap",
            f"{len(loose)} edges are not joined. The widest gap is {millimetres(size)}",
            body,
            faces,
            loose,
            size,
            at,
            "close_gap",
        )
    else:
        report.add(
            "open_shell",
            f"The surface is open at {len(loose)} edges, so the body has no volume. "
            "A face is missing. Isogaze does not invent it",
            body,
            faces,
            loose,
            at=[value / METRES for value in metres(length(body.edges[loose[0]])[1])],
        )


def edge_offset(first, second):
    from OCP.BRepAdaptor import BRepAdaptor_Curve
    from OCP.BRepBuilderAPI import BRepBuilderAPI_MakeVertex

    curve = BRepAdaptor_Curve(first)
    start, end = curve.FirstParameter(), curve.LastParameter()
    worst, place = 0.0, None
    for step in (0.0, 0.25, 0.5, 0.75, 1.0):
        point = curve.Value(start + (end - start) * step)
        gap = BRepExtrema_DistShapeShape(BRepBuilderAPI_MakeVertex(point).Vertex(), second).Value()
        if gap >= worst:
            worst, place = gap, [point.X(), point.Y(), point.Z()]
    return worst, place


def find_duplicates(report, body, measured, kinds):
    groups = defaultdict(list)
    for name, (size, centre) in measured.items():
        place = tuple(round(value, 4) for value in (centre.X(), centre.Y(), centre.Z()))
        groups[(round(size, 4), place, kinds[name][0]["type"])].append(name)
    extra = set()
    for names in groups.values():
        if len(names) > 1 and all(
            abs(dot(kinds[names[0]][1], kinds[name][1])) > 1 - SAME_FACE for name in names[1:]
        ):
            extra.update(names[1:])
            report.add(
                "duplicate_face",
                f"{', '.join(names)} are the same face {len(names)} times",
                body,
                names[1:],
                size=math.sqrt(measured[names[0]][0]),
                change="remove_duplicate_face",
            )
    return extra


def find_repeated_bodies(report, model):
    if len(model.bodies) < 2:
        return
    seen = {}
    for body in model.bodies:
        if not body.solid:
            continue
        size, centre = volume(body.shape)
        key = tuple(
            round(value, 4) for value in (size, centre.X(), centre.Y(), centre.Z(), area(body.shape)[0])
        )
        if key in seen:
            report.add(
                "duplicate_face",
                f"{body.id} is in the same place as {seen[key].id}. Remove one of them in the CAD file",
                [seen[key], body],
            )
        seen.setdefault(key, body)


def find_slivers(report, body, topology, measured, allowed, skipped):
    found = set()
    for name, (size, centre) in measured.items():
        around = sum(length(body.edges[edge])[0] for edge in topology.edges[name])
        width = 2 * size / around if around else 0.0
        if name not in skipped and around and width < allowed["sliver_width_m"]:
            found.add(name)
            report.add(
                "sliver_face",
                f"{name} is only {millimetres(width)} wide and {millimetres(around / 2)} long",
                body,
                [name],
                size=width,
                at=[centre.X(), centre.Y(), centre.Z()],
                change="remove_sliver_face",
            )
    return found


def find_small_edges(report, body, topology, allowed, slivers):
    for name, edge in body.edges.items():
        size, centre = length(edge)
        if size < allowed["small_edge_m"] and not slivers.intersection(topology.faces[name]):
            report.add(
                "small_edge",
                f"{name} is only {millimetres(size)} long",
                body,
                topology.faces[name],
                [name],
                size,
                [centre.X(), centre.Y(), centre.Z()],
                "remove_small_edge",
            )


def turn_of(face):
    first, last, _, _ = BRepTools.UVBounds_s(face)
    return last - first


def find_details(report, body, topology, holes, allowed):
    limit = allowed["small_detail_m"]
    boxes = {}

    def box(name):
        if name not in boxes:
            boxes[name] = bounds(body.faces[name], False)
        return boxes[name]

    taken = set(holes)
    for carrier, face in body.faces.items():
        outer = BRepTools.OuterWire_s(face)
        for wire in explore(face, TopAbs_WIRE):
            if wire.IsSame(outer):
                continue
            inner = {hash(edge) for edge in edges_of(wire)}
            start = {
                other
                for name in topology.edges[carrier]
                if hash(body.edges[name]) in inner
                for other in topology.faces[name]
                if other != carrier
            }
            group, waiting = set(), list(start)
            low, high = [math.inf] * 3, [-math.inf] * 3
            while waiting and distance(low, high) <= limit or not group and waiting:
                name = waiting.pop()
                if name in group:
                    continue
                group.add(name)
                first, last = box(name)
                low, high = list(map(min, low, first)), list(map(max, high, last))
                waiting.extend(set(topology.neighbours[name]) - group - {carrier})
            size = distance(low, high)
            if waiting or not group or size > limit or not taken.isdisjoint(group):
                continue
            taken |= group
            report.add(
                "small_detail",
                f"A detail of {len(group)} faces on {carrier}, {millimetres(size)} across. "
                "It may be engraved or raised text",
                body,
                sorted(group),
                size=size,
                at=[(a + b) / 2 for a, b in zip(low, high)],
                change="remove_detail",
            )


def find_round_features(report, body, topology, kinds, allowed):
    removed = set()
    holes = defaultdict(list)
    fillets = set()
    for name, (kind, _) in kinds.items():
        radius = kind.get("minor_radius_m", kind.get("radius_m"))
        if radius is None or radius / METRES >= allowed["small_radius_m"]:
            continue
        if kind["type"] == "cylinder" and kind["hollow"]:
            holes[hole_key(kind)].append(name)
        smooth = [edge for edge in topology.edges[name] if topology.joins[edge] == "smooth"]
        if len(smooth) >= 2 or (kind["type"] != "cylinder" and smooth):
            fillets.add(name)
    for names in holes.values():
        if sum(turn_of(body.faces[name]) for name in names) < FULL_TURN:
            continue
        fillets.difference_update(names)
        group = set(names)
        grown = True
        while grown:
            inside = {
                other
                for name in group
                for other in topology.neighbours[name]
                if other not in group and set(topology.neighbours[other]) <= group
            }
            group |= inside
            grown = bool(inside)
        removed |= group
        radius = kinds[names[0]][0]["radius_m"] / METRES
        report.add(
            "small_hole",
            f"A hole of {millimetres(2 * radius)} diameter",
            body,
            sorted(group),
            size=2 * radius,
            at=[value / METRES for value in metres(area(body.faces[names[0]])[1])],
            change="remove_hole",
        )
    while fillets:
        chain, open_ends = set(), [min(fillets)]
        while open_ends:
            name = open_ends.pop()
            if name in fillets:
                fillets.discard(name)
                chain.add(name)
                open_ends.extend(
                    other
                    for edge in topology.edges[name]
                    if topology.joins[edge] == "smooth"
                    for other in topology.faces[edge]
                    if other in fillets
                )
        radii = [
            kinds[name][0].get("minor_radius_m", kinds[name][0].get("radius_m")) / METRES
            for name in chain
        ]
        first = min(chain)
        report.add(
            "small_fillet",
            f"A fillet of {millimetres(max(radii))} radius"
            + (f" on {len(chain)} faces" if len(chain) > 1 else ""),
            body,
            sorted(chain),
            size=max(radii),
            at=[value / METRES for value in metres(area(body.faces[first])[1])],
            change="remove_fillet",
        )
    return removed


def hole_key(kind):
    axis = kind["axis"]
    lead = next(value for value in axis if abs(value) > 1e-9)
    axis = [value if lead > 0 else -value for value in axis]
    origin = [value / METRES for value in kind["origin_m"]]
    along = dot(axis, origin)
    foot = [value - along * part for value, part in zip(origin, axis)]
    return tuple(round(value, 4) + 0.0 for value in (*axis, *foot, kind["radius_m"] / METRES))


def check_shape(model, report, body, kinds, deviation):
    if not BRepCheck_Analyzer(body.shape).IsValid():
        report.add(
            "invalid_shape",
            f"OpenCASCADE finds {body.id} invalid. A mesh of it may fail",
            body,
        )
    if len(body.faces) > CHECKED_FACES:
        note_unchecked(model, body, "self-intersection and thin walls")
        return
    close = touching_faces(body, deviation)
    if not close:
        return
    if any(kinds[name][0]["type"] == "freeform" for name in close):
        report.add(
            "self_intersection",
            f"{body.id} seems to cut through itself. The faces cross when they are drawn with "
            f"triangles that are {millimetres(deviation)} from the surface. The exact test takes "
            "too long on free-form faces and was not made",
            body,
            close,
        )
        return
    analyzer = BOPAlgo_ArgumentAnalyzer()
    analyzer.SetShape1(together(body.faces[name] for name in close))
    analyzer.ArgumentTypeMode = False
    analyzer.SelfInterMode = True
    analyzer.SmallEdgeMode = False
    analyzer.RebuildFaceMode = False
    analyzer.TangentMode = False
    analyzer.MergeVertexMode = False
    analyzer.MergeEdgeMode = False
    analyzer.ContinuityMode = False
    analyzer.Perform()
    touched = set()
    for result in analyzer.GetCheckResult():
        if result.GetCheckStatus() == BOPAlgo_SelfIntersect:
            for shape in result.GetFaultyShapes1():
                name = model.identifier(body, shape)
                if name:
                    touched.add(name)
    if analyzer.HasFaulty():
        report.add(
            "self_intersection",
            f"{body.id} cuts through itself. Correct it in the CAD file",
            body,
            sorted(name for name in touched if name.startswith("face")),
            sorted(name for name in touched if name.startswith("edge")),
        )


def touching_faces(body, deviation):
    names = list(body.faces)
    meshes = triangles(body, deviation)
    close = touching([meshes.get(name, []) for name in names], deviation * TOUCHING)
    return [names[index] for index in sorted(close)]


def together(shapes):
    builder, compound = BRep_Builder(), TopoDS_Compound()
    builder.MakeCompound(compound)
    for shape in shapes:
        builder.Add(compound, shape)
    return compound


def inner_points(face):
    first_u, last_u, first_v, last_v = BRepTools.UVBounds_s(face)
    classifier = BRepTopAdaptor_FClass2d(face, 1e-6)
    for u in (0.5, 0.25, 0.75, 0.1, 0.9):
        for v in (0.5, 0.25, 0.75, 0.1, 0.9):
            place = (first_u + (last_u - first_u) * u, first_v + (last_v - first_v) * v)
            if classifier.Perform(gp_Pnt2d(*place)) == TopAbs_IN:
                yield place
                break


def find_thin_walls(report, body, kinds, allowed):
    search = IntCurvesFace_ShapeIntersector()
    search.Load(body.shape, 1e-6)
    thin = {}
    names = {hash(face): name for name, face in body.faces.items()}
    for name, face in body.faces.items():
        for u, v in inner_points(face):
            point, normal = outward(face, u, v)
            line = gp_Lin(gp_Pnt(*point), gp_Dir(*[-value for value in normal]))
            search.PerformNearest(line, 1e-4, allowed["thin_wall_m"])
            if not search.IsDone() or search.NbPnt() == 0:
                continue
            other = names.get(hash(search.Face(1)))
            depth = search.WParameter(1)
            if other is None or other == name:
                continue
            far = outward(body.faces[other], search.UParameter(1), search.VParameter(1))[1]
            if dot(normal, far) > -0.9:
                continue
            pair = tuple(sorted((name, other)))
            if pair not in thin or depth < thin[pair][0]:
                thin[pair] = (depth, point)
    for pair, (depth, point) in thin.items():
        report.add(
            "thin_wall",
            f"The wall between {pair[0]} and {pair[1]} is {millimetres(depth)} thick",
            body,
            pair,
            size=depth,
            at=point,
        )


def apply(model, proposed, decisions, allowed, skip=False):
    before = {}
    for change in proposed:
        reviewed = decisions.get(change["id"])
        if reviewed is None:
            continue
        for key in ("kind", "faces", "edges"):
            if reviewed[key] != change[key]:
                refuse(
                    f"{change['id']} is not the change that was reviewed. Read the file again"
                )
        change["state"] = reviewed["state"]
    unknown = decisions.keys() - {change["id"] for change in proposed}
    if unknown:
        refuse(f"{', '.join(sorted(unknown))} is not a proposed change of this file")
    bodies = {body.id: body for body in model.bodies}
    for change in proposed:
        if change["state"] != "accepted":
            continue
        body = bodies[change["bodies"][0]]
        baseline = before.setdefault(body.id, list(measures(body)))
        kept = (list(baseline), body.shape, body.solid, *map(dict, (body.faces, body.edges, body.colours)))
        try:
            carry_out(model, body, change, proposed, baseline, allowed)
        except Refusal as refusal:
            if not skip:
                raise
            baseline[:], body.shape, body.solid, body.faces, body.edges, body.colours = kept
            change["state"], change["skipped"], change["effect"] = "skipped", refusal.message, None
    for body in model.bodies:
        before.setdefault(body.id, measures(body))
    settle(model)
    for body in model.bodies:
        baseline, last = before[body.id], measures(body)
        check_deviation("writing the STEP file", body, baseline, last, allowed)
        made = [item for item in proposed if item["effect"] and item["bodies"][0] == body.id]
        if made:
            made[-1]["effect"]["volume_after_m3"] = last[0] and last[0] * METRES**3
            made[-1]["effect"]["area_after_m2"] = last[1] * METRES**2
    return proposed


def carry_out(model, body, change, proposed, baseline, allowed):
    first = measures(body)
    joined = set()
    if change["kind"] == "remove_duplicate_face":
        baseline[1] -= sum(area(body.faces[name])[0] for name in change["faces"])
    if not targets(change).isdisjoint({**body.faces, **body.edges}):
        present = topology_of(body)
        joined = set(make(model, body, change, allowed))
        joined -= set().union(*(targets(item) for item in proposed))
        check_consent(body, present, change, proposed, joined)
    last = measures(body)
    change["effect"] = {
        "volume_before_m3": first[0] and first[0] * METRES**3,
        "volume_after_m3": last[0] and last[0] * METRES**3,
        "area_before_m2": first[1] * METRES**2,
        "area_after_m2": last[1] * METRES**2,
        "joined_faces": sorted(joined),
    }
    check_deviation(change["id"], body, baseline, last, allowed)


def check_deviation(cause, body, baseline, last, allowed):
    for name, start, end in zip(("volume", "area"), baseline, last):
        moved = abs((end or 0.0) - start) / start if start else 0.0
        if moved > allowed[name]:
            refuse(
                f"{cause} changes the {name} of {body.id} by {moved:.3%} in total, "
                f"more than the declared {allowed[name]:.3%}. Nothing was changed"
            )


def settle(model):
    path = WORK / "settled.step"
    for _ in range(ROUND_TRIPS):
        before = [measures(body) for body in model.bodies]
        step.write(model, path)
        shapes = step.reread(path)
        path.unlink()
        if len(shapes) != len(model.bodies):
            refuse("writing the STEP file changes the number of bodies. Nothing was changed")
        for body, written in zip(model.bodies, shapes):
            take_written(model, body, written)
        if all(
            abs((new or 0.0) - (old or 0.0)) <= SETTLED * (old or 1.0)
            for body, first in zip(model.bodies, before)
            for old, new in zip(first, measures(body))
        ):
            return


def take_written(model, body, written):
    solids = list(explore(written, TopAbs_SOLID))
    written = solids[0] if len(solids) == 1 else written
    pairs = {}
    for list_of in (faces_of, edges_of):
        first, last = list_of(body.shape), list_of(written)
        if len(first) != len(last) or body.solid != (len(solids) == 1):
            refuse(f"writing {body.id} as a STEP file changes its faces. Nothing was changed")
        pairs.update((hash(old), new) for old, new in zip(first, last))
    model.replace(body, written, lambda old: [pairs[hash(old)]])


def targets(change):
    return set(change["edges" if change["kind"] == "remove_small_edge" else "faces"])


def check_consent(body, before, change, proposed, joined):
    accepted = set().union(*(targets(item) for item in proposed if item["state"] == "accepted"))
    faces = before.edges.keys() - body.faces.keys()
    around = {edge for face in faces for edge in before.edges[face]}
    small = set().union(
        *(item["edges"] for item in proposed if item["kind"] == "remove_small_edge")
    )
    edges = (before.faces.keys() & small) - body.edges.keys() - around
    extra = sorted((faces | edges) - accepted - joined)
    if extra:
        others = [item["id"] for item in proposed if not targets(item).isdisjoint(extra)]
        advice = f"Accept {', '.join(others)} too, or refuse" if others else "Refuse"
        refuse(
            f"{change['id']} also removes {', '.join(extra[:10])}, which nobody accepted. "
            f"{advice} {change['id']}"
        )


def check_written(model, path):
    written = step.reread(path)
    for name, measure, bodies in (
        ("volume", volume, [body for body in model.bodies if body.solid]),
        ("area", area, model.bodies),
    ):
        expected = sum(measure(body.shape)[0] for body in bodies)
        found = sum(measure(shape)[0] for shape in written) if bodies else 0.0
        if abs(found - expected) > WRITTEN_DIFFERENCE * expected:
            refuse(f"the changed STEP file has another {name} than the shape. Nothing was changed")


def measures(body):
    return (volume(body.shape)[0] if body.solid else None, area(body.shape)[0])


def make(model, body, change, allowed):
    kind = change["kind"]
    listed = {**body.faces, **body.edges}
    if kind != "close_gap" and any(name not in listed for name in targets(change)):
        refuse(f"an earlier accepted change already removed what {change['id']} needs")
    if kind == "close_gap":
        shape, follow = sew(body.shape, allowed["gap_m"])
    elif kind == "remove_duplicate_face":
        shape, follow = drop(body, change["faces"])
    elif kind == "remove_small_edge":
        shape, follow = merge_edges(body.shape, change["size_m"] / METRES * 1.01)
    else:
        shape, follow = defeature(body, change["faces"])
        if shape is None and kind == "remove_sliver_face":
            shape, follow = unite_neighbours(body, change["faces"])
            if shape is None:
                shape, follow = merge_face(body.shape, change["size_m"] / METRES)
    if shape is None:
        refuse(f"OpenCASCADE cannot make {change['id']} ({kind.replace('_', ' ')}). Refuse it or correct the CAD file")
    solids = list(explore(shape, TopAbs_SOLID))
    if body.solid and len(solids) != 1:
        refuse(f"{change['id']} would break {body.id} into {len(solids)} solids")
    result = solids[0] if solids else shape
    if solids and not BRepCheck_Analyzer(result).IsValid():
        refuse(f"{change['id']} would leave an invalid shape")
    if set(change["faces"]) and kind not in ("close_gap", "remove_small_edge"):
        if len(list(faces_of(result))) > len(body.faces) - len(change["faces"]):
            refuse(f"OpenCASCADE did not remove all faces of {change['id']}")
    body.solid = bool(solids)
    return model.replace(body, result, follow)


def defeature(body, names):
    tool = BRepAlgoAPI_Defeaturing()
    tool.SetShape(body.shape)
    for name in names:
        tool.AddFaceToRemove(body.faces[name])
    tool.SetToFillHistory(True)
    tool.Build()
    left = {hash(face) for face in faces_of(tool.Shape())} if tool.IsDone() else set()
    if not left or any(hash(body.faces[name]) in left for name in names):
        return None, None

    def follow(shape):
        if tool.IsDeleted(shape):
            return []
        return list(tool.Modified(shape)) or [shape]

    return tool.Shape(), follow


def follow_context(context):
    def follow(shape):
        new = context.Apply(shape)
        return [] if new.IsNull() else [new]

    return follow


def as_solid(shape):
    shells = [TopoDS.Shell_s(item) for item in explore(shape, TopAbs_SHELL)]
    if len(shells) != 1 or not BRep_Tool.IsClosed_s(shells[0]):
        return shape
    solid = BRepBuilderAPI_MakeSolid(shells[0]).Solid()
    outside = BRepClass3d_SolidClassifier(solid)
    outside.PerformInfinitePoint(1e-6)
    if outside.State() != TopAbs_OUT:
        solid = BRepBuilderAPI_MakeSolid(TopoDS.Shell_s(shells[0].Reversed())).Solid()
    return solid


def sew(shape, tolerance):
    tool = BRepBuilderAPI_Sewing(tolerance)
    for face in faces_of(shape):
        tool.Add(face)
    tool.Perform()

    sewn = as_solid(tool.SewedShape())
    def follow(old):
        return [tool.ModifiedSubShape(old) if tool.IsModifiedSubShape(old) else old]

    return sewn, follow


def drop(body, names):
    context = BRepTools_ReShape()
    for name in names:
        context.Remove(body.faces[name])
    left = context.Apply(body.shape)
    shell, builder = TopoDS_Shell(), BRep_Builder()
    builder.MakeShell(shell)
    for face in faces_of(left):
        builder.Add(shell, face)
    return sew(shell, 1e-5)


def merge_edges(shape, tolerance):
    tool = ShapeFix_Wireframe(shape)
    tool.SetPrecision(tolerance)
    tool.SetMaxTolerance(tolerance)
    tool.ModeDropSmallEdges = True
    tool.FixSmallEdges()
    return tool.Shape(), follow_context(tool.Context())


def unite_neighbours(body, names):
    allowed = {hash(edge) for name in names for edge in edges_of(body.faces[name])}
    tool = ShapeUpgrade_UnifySameDomain(body.shape, False, True, False)
    for edge in edges_of(body.shape):
        if hash(edge) not in allowed:
            tool.KeepShape(edge)
    tool.Build()
    result = tool.Shape()
    left = {hash(face) for face in faces_of(result)}
    if any(hash(body.faces[name]) in left for name in names):
        return None, None
    history = tool.History()

    def follow(old):
        if history.IsRemoved(old):
            return []
        return list(history.Modified(old)) or [old]

    return result, follow


def merge_face(shape, width):
    tool = ShapeFix_FixSmallFace()
    tool.Init(shape)
    tool.SetPrecision(width * 2)
    tool.SetMaxTolerance(width * 4)
    tool.Perform()
    clean = ShapeFix_Shape(tool.FixShape())
    clean.Perform()
    return clean.Shape(), follow_context(tool.Context())
