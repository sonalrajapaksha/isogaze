import json
import math
from pathlib import Path
import random
import sys

sys.path[:0] = ["/engine/site", "/engine/pure.zip"]
from build123d import (
    Align,
    Box,
    CenterOf,
    Compound,
    Cylinder,
    GeomType,
    Location,
    Plane,
    Pos,
    Rot,
    Solid,
    Unit,
    export_step,
    import_step,
)
from OCP.BRepAlgoAPI import BRepAlgoAPI_Cut
from OCP.TopTools import TopTools_ListOfShape

NEAR_MM = 1e-5
LOW = (Align.MIN, Align.MIN, Align.MIN)
STAND = (Align.CENTER, Align.CENTER, Align.MIN)


def dotted(a, b):
    return sum(x * y for x, y in zip(a, b))


def flat(shape, normal, level, within=None):
    found = []
    for face in shape.faces():
        if face.geom_type != GeomType.PLANE:
            continue
        centre = tuple(face.center())
        if dotted(tuple(face.normal_at()), normal) < 1 - 1e-9:
            continue
        if abs(dotted(centre, normal) - level) > NEAR_MM:
            continue
        if within and not all(
            low - NEAR_MM <= value <= high + NEAR_MM
            for value, (low, high) in zip(centre, within)
        ):
            continue
        found.append(face)
    return found


def round_face(shape, along, point, radius):
    found = []
    for face in shape.faces():
        if face.geom_type != GeomType.CYLINDER or abs(face.radius - radius) > NEAR_MM:
            continue
        axis = face.axis_of_rotation
        if abs(dotted(tuple(axis.direction), along)) < 1 - 1e-9:
            continue
        away = [a - b for a, b in zip(tuple(axis.position), point)]
        reach = dotted(away, along)
        if math.dist(away, [reach * value for value in along]) <= NEAR_MM:
            found.append(face)
    return found


def enclosure(p):
    x, y, z, wall = p["length"], p["width"], p["height"], p["wall"]
    shape = Box(x, y, z, align=LOW) - Pos(wall, wall, wall) * Box(
        x - 2 * wall, y - 2 * wall, z, align=LOW
    )
    for name, (at_x, at_y, radius) in p["posts"].items():
        shape += Pos(at_x, at_y, wall) * Cylinder(radius + 2.5, z / 2, align=STAND)
    if p["rib"] is not None:
        shape += Pos(p["rib"], wall, wall) * Box(3, y - 2 * wall, 6, align=LOW)
    for name, (at_x, at_y, radius) in p["posts"].items():
        shape -= Pos(at_x, at_y, wall) * Cylinder(radius, z, align=STAND)
    if p["fan"]:
        at_y, at_z, radius = p["fan"]
        shape -= Pos(x, at_y, at_z) * Rot(0, 90, 0) * Cylinder(radius, 4 * wall)
    for at_y in p["vents"]:
        shape -= Pos(-wall, at_y, z / 2) * Box(3 * wall, 4, z / 3, align=(Align.MIN, Align.CENTER, Align.CENTER))
    for name, (at_x, at_y, radius) in p["holes"].items():
        shape -= Pos(at_x, at_y, 0) * Cylinder(radius, 4 * wall)
    regions = {
        "inlet_wall": flat(shape, (-1, 0, 0), 0),
        "fan_wall": flat(shape, (1, 0, 0), x),
        "front": flat(shape, (0, -1, 0), 0),
        "underside": flat(shape, (0, 0, -1), 0),
        "rim": flat(shape, (0, 0, 1), z),
        "floor": flat(shape, (0, 0, 1), wall, ((2 * wall, x - 2 * wall), (wall, y - wall), (0, z))),
    }
    regions["floor"] = [
        face
        for face in regions["floor"]
        if all(
            math.dist(tuple(face.center())[:2], (at_x, at_y)) > NEAR_MM
            for at_x, at_y, _ in p["posts"].values()
        )
    ]
    if p["fan"]:
        regions["fan_bore"] = round_face(shape, (1, 0, 0), (x, *p["fan"][:2]), p["fan"][2])
    for group in ("posts", "holes"):
        for name, (at_x, at_y, radius) in p[group].items():
            regions[name] = round_face(shape, (0, 0, 1), (at_x, at_y, 0), radius)
    return shape, regions


def enclosure_start(random):
    x, y, z = random.randrange(130, 190, 5), random.randrange(80, 120, 5), random.randrange(40, 65, 5)
    return {
        "length": x,
        "width": y,
        "height": z,
        "wall": random.choice([3, 4]),
        "posts": {
            "post_a": (14, 13, 1.6),
            "post_b": (x - 17, 13, 1.6),
            "post_c": (14, y - 15, 1.6),
            "post_d": (x - 17, y - 15, 2.1),
        },
        "rib": None,
        "fan": (y / 2, z / 2 + 2, z / 4),
        "vents": [y / 2 + step * 11 for step in range(-2, 3)],
        "holes": {
            "drain": (x * 0.4, y * 0.3, 2.5),
            "cable": (x * 0.62, y * 0.7, 6),
        },
    }


def pump(p):
    height, inner, outer = p["height"], p["bore"], p["body"]
    shape = Cylinder(p["flange"], p["plate"], align=STAND) + Cylinder(outer, height, align=STAND)
    shape += Pos(0, 0, height * 0.6) * Rot(0, 90, 0) * Cylinder(p["pipe"] + 4, p["reach"], align=STAND)
    shape += Pos(-outer - 14, -10, 0) * Box(outer, 20, p["foot"], align=LOW)
    shape -= Pos(0, 0, p["plate"]) * Cylinder(inner, height, align=STAND)
    shape -= Pos(0, 0, height * 0.6) * Rot(0, 90, 0) * Cylinder(p["pipe"], 2 * p["reach"], align=STAND)
    if p["shaft"]:
        shape -= Pos(p["shaft"][0], p["shaft"][1], 0) * Cylinder(p["shaft"][2], 4 * p["plate"])
    for name, (angle, circle, radius) in p["holes"].items():
        at = [circle * math.cos(math.radians(angle)), circle * math.sin(math.radians(angle))]
        shape -= Pos(*at, 0) * Cylinder(radius, 4 * p["plate"])
    if p["groove"] is not None:
        shape -= Pos(p["groove"], 0, height) * Box(3, 4 * outer, 3)
    regions = {
        "base": flat(shape, (0, 0, -1), 0),
        "rim": flat(shape, (0, 0, 1), height),
        "well": flat(shape, (0, 0, 1), p["plate"], ((-inner, inner), (-inner, inner), (0, height))),
        "outlet": flat(shape, (1, 0, 0), p["reach"]),
        "chamber": round_face(shape, (0, 0, 1), (0, 0, 0), inner),
        "duct": round_face(shape, (1, 0, 0), (0, 0, height * 0.6), p["pipe"]),
        "edge": round_face(shape, (0, 0, 1), (0, 0, 0), p["flange"]),
    }
    regions["well"] = [face for face in regions["well"] if math.hypot(*tuple(face.center())[:2]) < inner / 2]
    if p["shaft"]:
        regions["shaft"] = round_face(shape, (0, 0, 1), (*p["shaft"][:2], 0), p["shaft"][2])
    for name, (angle, circle, radius) in p["holes"].items():
        at = (circle * math.cos(math.radians(angle)), circle * math.sin(math.radians(angle)), 0)
        regions[name] = round_face(shape, (0, 0, 1), at, radius)
    return shape, regions


def pump_start(random):
    body = random.randrange(28, 40, 2)
    return {
        "height": random.randrange(44, 64, 4),
        "bore": body - 6,
        "body": body,
        "flange": body + 16,
        "plate": random.choice([6, 7, 8]),
        "pipe": random.choice([6, 7, 8]),
        "reach": body + random.randrange(20, 34, 2),
        "foot": random.choice([10, 12]),
        "shaft": (0, 0, 5),
        "groove": None,
        "holes": {
            f"bolt_{name}": (angle, body + 9, 2.75)
            for name, angle in (("a", 45), ("b", 135), ("c", 225), ("d", 315))
        },
    }


def changed(random, kind, before):
    after = json.loads(json.dumps(before))
    is_enclosure = "fan" in before
    holes = after["holes"]
    if kind == "resize":
        for name in random.sample(["length", "width", "height"] if is_enclosure else ["height", "reach", "plate"], 2):
            after[name] += random.choice([1, 2, 3])
    elif kind == "move":
        name = random.choice(sorted(holes))
        a, b, radius = holes[name]
        holes[name] = (a + random.choice([-9, 7, 11]), b + (random.choice([-5, 4]) if is_enclosure else 0), radius)
    elif kind == "move_main":
        if is_enclosure:
            y, z, radius = after["fan"]
            after["fan"] = (y + random.choice([-8, 6, 10]), z - 1, radius)
        else:
            after["shaft"] = (random.choice([-4, 3, 6]), random.choice([-3, 0, 5]), 5)
    elif kind == "resize_hole":
        name = random.choice(sorted(holes))
        a, b, radius = holes[name]
        holes[name] = (a, b, radius + random.choice([-0.5, 0.75, 1]))
    elif kind == "add":
        radius = random.choice([1.5, 2, 3.5, holes[sorted(holes)[0]][2]])
        holes["added"] = (before["length"] * 0.5, before["width"] * 0.5, radius) if is_enclosure else (90, before["body"] + 9, radius)
    elif kind == "remove":
        del holes[random.choice(sorted(holes))]
    elif kind == "remove_main":
        after["fan" if is_enclosure else "shaft"] = None
    elif kind == "split":
        if is_enclosure:
            after["rib"] = before["length"] * random.choice([0.28, 0.5, 0.74])
        else:
            after["groove"] = random.choice([-9, 0, 8])
    return after


def carried(shape, regions, location):
    index = {hash(face.wrapped): place for place, face in enumerate(shape.faces())}
    moved = shape.moved(location)
    faces = moved.faces()
    return moved, {
        name: [faces[index[hash(face.wrapped)]] for face in found] for name, found in regions.items()
    }


def any_turn(random):
    axis = [random.uniform(-1, 1) for _ in range(3)]
    angle = random.choice([90, 180, random.uniform(10, 350), random.uniform(10, 350)])
    if angle in (90, 180):
        axis = random.choice([[1, 0, 0], [0, 1, 0], [0, 0, 1]])
    move = [random.uniform(-40, 40) for _ in range(3)]
    return Pos(*move) * Location((0, 0, 0), tuple(axis), angle), {"axis": axis, "angle": angle, "move_mm": move}


def cut(solid, tool):
    arguments, tools = TopTools_ListOfShape(), TopTools_ListOfShape()
    arguments.Append(solid.wrapped)
    tools.Append(tool.wrapped)
    operation = BRepAlgoAPI_Cut()
    operation.SetArguments(arguments)
    operation.SetTools(tools)
    operation.Build()
    if not operation.IsDone():
        raise ValueError("the cut failed")
    result = Compound(operation.Shape())
    solids = result.solids()
    if len(solids) != 1 or not solids[0].is_valid or solids[0].volume >= solid.volume * (1 - 1e-7):
        raise ValueError("the cut gave no single changed solid")
    faces = {hash(face.wrapped): face for face in solids[0].faces()}

    def image(face):
        modified = operation.Modified(face.wrapped)
        if modified.Size() or operation.IsDeleted(face.wrapped):
            keys = [hash(item) for item in modified]
        else:
            keys = [hash(face.wrapped)]
        return [faces[key] for key in dict.fromkeys(keys) if key in faces]

    return solids[0], image


def tool_on(random, solid, face, kind):
    size = max(tuple(solid.bounding_box().size))
    width = math.sqrt(face.area)
    plane = Plane(face)
    for _ in range(60):
        across, along = random.uniform(-0.45, 0.45) * width, random.uniform(-0.45, 0.45) * width
        point = plane.from_local_coords((across, along, 0))
        if face.is_inside(point):
            break
    else:
        raise ValueError("no place on the face")
    if kind == "drill":
        return plane.location * Pos(across, along, 0) * Cylinder(width * random.choice([0.03, 0.045, 0.06]), 4 * size)
    return plane.location * Pos(across, 0, 0) * Box(width * 0.04, 4 * size, width * 0.03)


def drilled(random, solid, face, radius_from=None):
    tool = tool_on(random, solid, face, "drill")
    if radius_from is not None:
        radius = radius_from
        centre = tool.faces().filter_by(GeomType.CYLINDER)[0].axis_of_rotation
        tool = Plane(origin=tuple(centre.position), z_dir=tuple(centre.direction)).location * Cylinder(
            radius, 4 * max(tuple(solid.bounding_box().size))
        )
    side = tool.faces().filter_by(GeomType.CYLINDER)[0]
    shape, image = cut(solid, tool)
    return shape, image, image(side), side.radius


def imported(random, solid, kind):
    planes = sorted(solid.faces().filter_by(GeomType.PLANE), key=lambda face: -face.area)
    top = random.choice(planes[:4])
    others = random.sample([face for face in solid.faces() if hash(face.wrapped) != hash(top.wrapped)], 7)
    chosen = {"cut_face": top, **{f"face_{place}": face for place, face in enumerate(others)}}
    whole = {name: [face] for name, face in chosen.items()}

    def through(image):
        return {name: image(face) for name, face in chosen.items()}

    if kind == "turn":
        location, details = any_turn(random)
        after, regions = carried(solid, whole, location)
        return (solid, whole), (after, regions), details
    if kind in ("split", "merge"):
        shape, image = cut(solid, tool_on(random, solid, top, "groove"))
        sides = ((solid, whole), (shape, through(image)))
        return (*(sides if kind == "split" else sides[::-1]), {})
    shape, image, bore, radius = drilled(random, solid, top)
    first = (shape, {**through(image), "bore": bore})
    if kind == "add":
        return (solid, whole), (shape, through(image)), {"radius_mm": radius}
    if kind == "remove":
        return first, (solid, whole), {"radius_mm": radius}
    shape, image, bore, _ = drilled(random, solid, top, radius)
    return first, (shape, {**through(image), "bore": bore}), {"radius_mm": radius}


def sign(face):
    centre = tuple(face.center(CenterOf.MASS))
    return {
        "area_m2": face.area * 1e-6,
        "centre_m": [value * 1e-3 for value in centre],
        "is_flat": face.geom_type == GeomType.PLANE,
    }


def write(folder, before, after, family, kind, details):
    truth = {}
    regions = {}
    for name, faces in before[1].items():
        if not faces:
            continue
        regions[name] = [sign(face) for face in faces]
        truth[name] = [sign(face) for face in after[1].get(name, [])]
    folder.mkdir(parents=True)
    for name, shape in (("before", before[0]), ("after", after[0])):
        solids = shape.solids()
        if len(solids) != 1 or not solids[0].is_valid:
            raise ValueError("the shape is not one valid solid")
        export_step(solids[0], str(folder / f"{name}.step"), unit=Unit.MM)
    (folder / "plan.json").write_text(
        json.dumps({"change": f"{family}: {kind}", "details": details, "regions": regions, "truth": truth})
    )


OWN = ["resize", "move", "move_main", "resize_hole", "add", "remove", "remove_main", "split", "merge", "turn"]
PAIRS = [("resize", "move"), ("resize", "remove"), ("split", "resize"), ("resize", "add"), ("move", "resize_hole")]


def main():
    seed, sources, destination = int(sys.argv[1]), Path("/sources"), Path("/work")
    number = 0
    for family, build, begin in (("enclosure", enclosure, enclosure_start), ("pump", pump, pump_start)):
        for kind in [*OWN, *OWN, *PAIRS]:
            draw = random.Random(f"{seed}/{family}/{number}")
            start = begin(draw)
            details = {"before": start}
            if kind == "turn":
                before = build(start)
                location, turn = any_turn(draw)
                after = carried(*before, location)
                details["turn"] = turn
            elif kind == "merge":
                other = changed(draw, "split", start)
                before, after = build(other), build(start)
                details = {"before": other, "after": start}
            else:
                end = start
                for step in kind if isinstance(kind, tuple) else (kind,):
                    end = changed(draw, step, end)
                before, after = build(start), build(end)
                details["after"] = end
            text = " and ".join(kind) if isinstance(kind, tuple) else kind
            write(destination / f"case-{number:03}", before, after, family, text, details)
            number += 1
    for source in sorted(sources.glob("*.step")):
        solid = Solid(import_step(source).solids()[0].wrapped)
        for kind in ["split", "merge", "move", "add", "remove", "turn"] * 3 + ["turn", "split"]:
            for attempt in range(40):
                draw = random.Random(f"{seed}/{source.name}/{number}/{attempt}")
                try:
                    before, after, details = imported(draw, solid, kind)
                except ValueError:
                    continue
                write(destination / f"case-{number:03}", before, after, source.stem, kind, {**details, "attempt": attempt})
                break
            else:
                raise SystemExit(f"{source.name}: no {kind} in 40 attempts")
            number += 1
    print(number)


main()
