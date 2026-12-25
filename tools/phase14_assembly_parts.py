import json
import math
import random
import sys
from pathlib import Path

sys.path[:0] = ["/engine/site", "/engine/pure.zip"]
from build123d import Align, Axis, Box, Color, Compound, Cylinder, Pos, Rot, Unit, export_step

LOW = (Align.CENTER, Align.CENTER, Align.MIN)
SPOT = 0.2


def box(x, y, z, at=(0, 0, 0)):
    return Pos(*at) * Box(x, y, z, align=LOW)


def rod(radius, height, at=(0, 0, 0)):
    return Pos(*at) * Cylinder(radius, height, align=LOW)


def drilled(part, holes, seat, low, high, faces):
    for x, y, radius in holes:
        part -= rod(radius, high - low + 2, (x, y, low - 1))
        if "top" in faces:
            part -= rod(seat, SPOT + 1, (x, y, high - SPOT))
        if "bottom" in faces:
            part -= rod(seat, SPOT + 1, (x, y, low - 1))
    return part


def bolt_area(radius):
    return 0.8 * math.pi * radius**2


def annulus(outer, inner):
    return math.pi * (outer**2 - inner**2)


class Plan:
    def __init__(self, family):
        self.family = family
        self.parts = []
        self.regions = []
        self.conditions = []
        self.bolts = []
        self.settings = {"friction": 0.15}

    def part(self, name, solid, material="steel"):
        solids = solid.solids()
        if len(solids) != 1 or not solids[0].is_valid:
            raise ValueError(f"{name} is not one valid solid")
        solids[0].label = name
        self.parts.append((name, solids[0], material))

    def region(self, name, part, normal=None, centre=None, radius=None):
        self.regions.append({"name": name, "part": part, "normal": normal, "centre": centre, "radius": radius})
        return name

    def hold(self, region, axes="xyz"):
        self.conditions.append({"region": region, "condition": "fixed", "axes": list(axes)})

    def force(self, region, vector):
        self.conditions.append({"region": region, "condition": "surface_force", "force_n": vector})

    def pressure(self, region, value):
        self.conditions.append({"region": region, "condition": "pressure", "pressure_pa": value})

    def bolt(self, name, upper, lower, x, y, top, bottom, radius, preload):
        head = self.region(f"{name}_head", upper, [0, 0, 1], [x, y, top])
        nut = self.region(f"{name}_nut", lower, [0, 0, -1], [x, y, bottom])
        self.bolts.append(
            {"name": name, "bodies": [upper, lower], "surfaces": [head, nut], "stress_area_mm2": bolt_area(radius), "preload_n": preload}
        )


def rounded(draw, low, high, step=0.5):
    return round(draw.uniform(low, high) / step) * step


def flange(draw):
    plan = Plan("flange")
    bore, hub, thickness = rounded(draw, 15, 25), rounded(draw, 5, 8), rounded(draw, 8, 14)
    bolt = draw.choice([4, 5, 6])
    count = draw.choice([4, 6, 8])
    circle = bore + hub + 2.4 * bolt + 2
    outer = circle + 2.4 * bolt
    length = rounded(draw, 20, 35)
    angle = [2 * math.pi * (k + 0.5) / count for k in range(count)]
    holes = [(circle * math.cos(a), circle * math.sin(a), bolt * 1.1) for a in angle]
    seat = 1.8 * bolt
    lower = rod(outer, thickness, (0, 0, -thickness)) + rod(bore + hub, length, (0, 0, -thickness - length))
    lower -= rod(bore, 2 * length + thickness, (0, 0, -thickness - length - 5))
    upper = rod(outer, thickness) + rod(bore + hub, length, (0, 0, thickness))
    upper -= rod(bore, 2 * length + thickness, (0, 0, -5))
    plan.part("lower", drilled(lower, holes, seat, -thickness, 0, "bottom"))
    plan.part("upper", drilled(upper, holes, seat, 0, thickness, "top"))
    preload = 0.6 * 6.4e8 * bolt_area(bolt) * 1e-6
    for k, (x, y, _) in enumerate(holes):
        plan.bolt(f"bolt{k + 1}", "upper", "lower", x, y, thickness - SPOT, -thickness + SPOT, bolt, preload)
    plan.hold(plan.region("foot", "lower", [0, 0, -1], [0, 0, -thickness - length]))
    pull = draw.uniform(0.1, 0.4) * preload * count
    plan.force(plan.region("mouth", "upper", [0, 0, 1], [0, 0, thickness + length]), [0.05 * pull, 0, pull])
    return plan


def bracket(draw):
    plan = Plan("bracket on a plate")
    width, foot, height = rounded(draw, 40, 60), rounded(draw, 40, 60), rounded(draw, 40, 70)
    wall, base = rounded(draw, 6, 10), rounded(draw, 10, 16)
    bolt = draw.choice([3, 4, 5])
    plate = box(foot + 60, width + 40, base, (0, 0, -base))
    arm = box(foot, width, wall) + box(wall, width, height, (-foot / 2 + wall / 2, 0, 0))
    x = foot / 2 - 3 * bolt
    holes = [(x, s * (width / 2 - 3 * bolt), bolt * 1.1) for s in (-1, 1)]
    plan.part("plate", drilled(plate, holes, 1.8 * bolt, -base, 0, "bottom"))
    plan.part("bracket", drilled(arm, holes, 1.8 * bolt, 0, wall, "top"), draw.choice(["steel", "aluminium"]))
    preload = 0.6 * 6.4e8 * bolt_area(bolt) * 1e-6
    for k, (x, y, _) in enumerate(holes):
        plan.bolt(f"bolt{k + 1}", "bracket", "plate", x, y, wall - SPOT, -base + SPOT, bolt, preload)
    plan.hold(plan.region("left", "plate", [-1, 0, 0]))
    plan.hold(plan.region("right", "plate", [1, 0, 0]))
    load = draw.uniform(0.02, 0.06) * preload
    plan.force(plan.region("top", "bracket", [0, 0, 1], [-foot / 2 + wall / 2, 0, height]), [draw.choice([-1, 1]) * load, 0, 0])
    return plan


def clevis(draw):
    plan = Plan("clevis with a pin")
    pin, cheek, eye = rounded(draw, 5, 9), rounded(draw, 7, 11), rounded(draw, 12, 20)
    gap, clearance = 0.3, draw.choice([0.02, 0.05])
    depth = 4 * pin
    reach = 3.5 * pin
    width = eye + 2 * gap + 2 * cheek
    fork = box(depth, width, reach + 2 * pin) - box(depth + 2, eye + 2 * gap, reach + 2 * pin, (0, 0, 10))
    fork -= Pos(0, 0, reach) * Rot(90, 0, 0) * Cylinder(pin + clearance, 2 * width)
    link = box(depth, eye, reach + 2 * pin, (0, 0, reach - 2 * pin))
    link -= Pos(0, 0, reach) * Rot(90, 0, 0) * Cylinder(pin + clearance, 2 * width)
    plan.part("fork", fork)
    plan.part("link", link)
    plan.part("pin", Pos(0, 0, reach) * Rot(90, 0, 0) * Cylinder(pin, width + 4))
    plan.hold(plan.region("base", "fork", [0, 0, -1], [0, 0, 0]))
    plan.force(plan.region("end", "link", [0, 0, 1]), [0, 0, draw.uniform(40, 120) * 2 * pin * eye])
    return plan


def press_fit(draw):
    plan = Plan("press fit")
    bore, shaft = rounded(draw, 5, 10), rounded(draw, 15, 22)
    outer, width = shaft + rounded(draw, 8, 18), rounded(draw, 12, 25)
    ends = rounded(draw, 8, 20)
    solid = rod(shaft, width + 2 * ends, (0, 0, -ends)) - rod(bore, width + 2 * ends + 2, (0, 0, -ends - 1))
    plan.part("shaft", solid)
    plan.part("ring", rod(outer, width) - rod(shaft, width + 2, (0, 0, -1)), draw.choice(["steel", "aluminium"]))
    plan.hold(plan.region("end", "shaft", [0, 0, -1]))
    plan.settings["interference_m"] = round(shaft * draw.uniform(4e-4, 9e-4), 4) * 1e-3
    plan.force(plan.region("side", "ring", [0, 0, 1]), [0, 0, -draw.uniform(500, 2500)])
    return plan


def bearing_seat(draw):
    plan = Plan("bearing seat")
    bore, wall, width = rounded(draw, 15, 24), rounded(draw, 4, 7), rounded(draw, 12, 20)
    seat = bore + wall
    height = 2 * seat + 20
    clearance = draw.choice([0.0, 0.01, 0.03])
    housing = box(2 * seat + 24, width, height) - Pos(0, 0, height / 2) * Rot(90, 0, 0) * Cylinder(seat, 2 * width)
    ring = Pos(0, 0, height / 2) * Rot(90, 0, 0) * (Cylinder(seat - clearance, width) - Cylinder(bore, 2 * width))
    plan.part("housing", Pos(0, 0, 0) * (Pos(0, 0, 0) * housing), draw.choice(["steel", "cast_iron"]))
    plan.part("ring", ring)
    plan.hold(plan.region("foot", "housing", [0, 0, -1]))
    plan.force(plan.region("race", "ring", radius=bore), [0, 0, -draw.uniform(20, 60) * bore * width])
    return plan


def clamp(draw):
    plan = Plan("clamp")
    tube, wall, width = rounded(draw, 14, 22), rounded(draw, 3, 5), rounded(draw, 24, 34)
    shell, bolt, gap = rounded(draw, 8, 12), draw.choice([3, 4]), 1.0
    ear = tube + shell + 5 * bolt
    height = tube + shell
    holes = [(s * (tube + shell + 1.5 * bolt), 0, bolt * 1.1) for s in (-1, 1)]
    half = box(2 * ear, width, 10, (0, 0, gap / 2)) + box(2 * (tube + shell), width, height - gap / 2, (0, 0, gap / 2))
    half -= Rot(90, 0, 0) * Cylinder(tube, 2 * width)
    upper = drilled(half, holes, 1.8 * bolt, gap / 2, 10 + gap / 2, "top")
    lower = Rot(180, 0, 0) * upper
    plan.part("lower", lower)
    plan.part("upper", upper)
    plan.part("tube", Rot(90, 0, 0) * (Cylinder(tube, width + 40) - Cylinder(tube - wall, width + 42)))
    preload = 0.15 * 6.4e8 * bolt_area(bolt) * 1e-6
    top = 10 + gap / 2 - SPOT
    for k, (x, y, _) in enumerate(holes):
        plan.bolt(f"bolt{k + 1}", "upper", "lower", x, y, top, -top, bolt, preload)
    plan.hold(plan.region("foot", "lower", [0, 0, -1], [0, 0, -height]))
    plan.force(plan.region("pull", "tube", [0, 1, 0]), [0, 0.1 * preload, 0])
    return plan


def stacked_plates(draw):
    plan = Plan("stacked plates")
    size = rounded(draw, 60, 80)
    level = 0.0
    count = draw.choice([3, 4, 5])
    for k in range(count):
        thickness = rounded(draw, 5, 12)
        plan.part(f"plate{k + 1}", box(size, size * draw.uniform(0.7, 0.95), thickness, (0, 0, level)), draw.choice(["steel", "aluminium"]))
        level += thickness
        size -= rounded(draw, 0, 6)
    plan.hold(plan.region("floor", "plate1", [0, 0, -1]))
    plan.pressure(plan.region("press", f"plate{count}", [0, 0, 1]), draw.uniform(1e6, 2e7))
    if draw.random() < 0.5:
        plan.force(plan.region("push", f"plate{count}", [-1, 0, 0]), [draw.uniform(50, 300), 0, 0])
    return plan


def snap_fit(draw):
    plan = Plan("snap fit")
    length, width, thick = rounded(draw, 25, 40), rounded(draw, 8, 14), rounded(draw, 2.5, 4)
    hook, nose = rounded(draw, 1.5, 2.5), rounded(draw, 4, 7)
    arm = box(12, width, 8, (0, 0, -8)) + box(thick, width, length)
    arm += box(thick + hook, width, nose, (hook / 2, 0, length - nose))
    catch = box(12, width + 10, 6, (thick / 2 + 0.2 + 6, 0, length - nose - 6))
    plan.part("hook", arm, "polymer")
    plan.part("catch", catch, draw.choice(["steel", "polymer"]))
    plan.hold(plan.region("back", "catch", [1, 0, 0]))
    base = plan.region("base", "hook", [0, 0, -1])
    plan.conditions.append({"region": base, "condition": "displacement", "displacement_m": [0, 0, -round(draw.uniform(0.02, 0.08), 3) * 1e-3]})
    return plan


FAMILIES = [flange, bracket, clevis, press_fit, bearing_seat, clamp, stacked_plates, snap_fit]
COLOURS = [Color(0.6, 0.6, 0.65), Color(0.35, 0.5, 0.7), Color(0.75, 0.55, 0.3), Color(0.4, 0.65, 0.45), Color(0.6, 0.45, 0.65)]


def main():
    seed, count = sys.argv[1], int(sys.argv[2])
    for number in range(count):
        family = FAMILIES[number % len(FAMILIES)]
        for attempt in range(20):
            draw = random.Random(f"{seed}/{number}/{attempt}")
            try:
                plan = family(draw)
                break
            except ValueError as error:
                print(f"assembly {number}, attempt {attempt}: {error}", file=sys.stderr)
        else:
            raise SystemExit(f"no valid {family.__name__} in 20 attempts")
        folder = Path("/work") / f"assembly-{number + 1:02}"
        folder.mkdir()
        solids = []
        for index, (_, solid, _) in enumerate(plan.parts):
            solid.color = COLOURS[index % len(COLOURS)]
            solids.append(solid)
        export_step(Compound(label="assembly", children=solids), str(folder / "shape.step"), unit=Unit.MM)
        document = {
            "family": plan.family,
            "parts": [{"name": name, "material": material, "volume_mm3": solid.volume} for name, solid, material in plan.parts],
            "regions": plan.regions,
            "conditions": plan.conditions,
            "bolts": plan.bolts,
            **plan.settings,
        }
        (folder / "plan.json").write_text(json.dumps(document, indent=1))
    print(count)


main()
