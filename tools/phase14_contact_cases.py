#!/usr/bin/env python3
import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "fixtures" / "capabilities"
STEEL = {"young_modulus_pa": 2.1e11, "poisson_ratio": 0.3}
LICENCE = "The case and its data are original to Isogaze, under CC0-1.0."


def material(name, modulus, ratio, **more):
    return {"name": name, "elastic": {"young_modulus_pa": modulus, "poisson_ratio": ratio}, **more}


def block(name, origin, size, divisions, faces, layers=None, grading=None, lines=None):
    shape = {
        "origin_m": origin,
        "size_m": size,
        "divisions": divisions[:2],
        "layers": layers or [{"name": name, "divisions": divisions[2]}],
        "element": "hexahedron20",
        "faces": faces,
    }
    if grading:
        shape["grading"] = grading
    if lines:
        shape["lines"] = lines
    return {"mesh": {"version": 1, "block": shape}}


def sector(name, inner, outer, angle, length, divisions, faces, grading=None, move=None, turns=None):
    shape = {
        "inner_radius_m": inner,
        "outer_radius_m": outer,
        "angle_deg": angle,
        "length_m": length,
        "divisions": divisions[:2],
        "layers": [{"name": name, "divisions": divisions[2]}],
        "element": "hexahedron20",
        "faces": faces,
    }
    if grading:
        shape["grading"] = grading
    part = {"mesh": {"version": 1, "cylinder_sector": shape}}
    if turns:
        part["turns"] = turns
    if move:
        part["move_m"] = move
    return part


def fixed(region, axes):
    return {"region": region, "condition": "fixed", "axes": list(axes)}


def force(region, vector):
    return {"region": region, "condition": "surface_force", "force_n": vector}


def pressure(region, value):
    return {"region": region, "condition": "pressure", "pressure_pa": value}


def moved(region, vector):
    return {"region": region, "condition": "displacement", "displacement_m": vector}


def static(name, conditions, large=False, after=None, increments=None):
    step = {"name": name, "analysis": "static", "displacement": "large" if large else "small"}
    if after:
        step["after"] = after
    if increments:
        step["increments"] = increments
    step["conditions"] = conditions
    return step


def contact(name, first, second, behaviour, **more):
    return {
        "kind": "contact",
        "name": name,
        "bodies": [first[0], second[0]],
        "surfaces": [first[1], second[1]],
        "behaviour": behaviour,
        **more,
    }


def output(name, quantity, value, tolerance, source, **where):
    return {
        "name": name,
        "quantity": quantity,
        **where,
        "relative_accuracy": tolerance,
        "expected": {"value": value, "relative_tolerance": tolerance, "source": source},
    }


UNITS = {
    "displacement": "m",
    "contact_pressure": "Pa",
    "contact_force": "N",
    "bolt_force": "N",
    "reaction_force": "N",
    "stress": "Pa",
}


def bodies_of(parts, materials):
    if isinstance(materials, str):
        return [{"name": name, "regions": [name], "material": materials} for name in parts]
    return [{"name": name, "regions": [name], "material": known} for name, known in materials.items()]


def save_bodies(capability, name, bodies):
    path = ROOT / capability / name / "case.json"
    document = json.loads(path.read_text())
    document["bodies"] = bodies
    write(path, document)


def write(path, document):
    path.write_text(json.dumps(document, indent=2) + "\n")


def layer_names(parts):
    for part in parts:
        shape = next(value for key, value in part["mesh"].items() if key != "version")
        for layer in shape["layers"]:
            yield layer["name"]


def save(capability, name, text, parts, materials, bodies, interactions, steps, outputs, mistake=None, study=None):
    folder = ROOT / capability / name
    folder.mkdir(parents=True, exist_ok=True)
    title, body = text
    write(folder / "mesh.json", {"version": 1, "parts": parts})
    write(
        folder / "case.json",
        {
            "version": 3,
            "intent": title + ".",
            "materials": materials,
            "bodies": bodies_of(list(layer_names(parts)), bodies),
            "interactions": interactions,
            "steps": steps,
            "outputs": outputs,
        },
    )
    if mistake:
        write(folder / "mistake.json", {"mistake": mistake[0], "flagged_by": mistake[1]})
    else:
        write(
            folder / "reference.json",
            [
                {
                    "quantity": f"outputs/{item['name']}/value",
                    "unit": UNITS[item["quantity"]],
                    "value": item["expected"]["value"],
                    "relative_tolerance": item["expected"]["relative_tolerance"],
                    "source": item["expected"]["source"],
                    "set": "known",
                }
                for item in outputs
            ],
        )
    if study:
        quantity, against, order, slack, meshes = study
        listed = []
        for label, size, others in meshes:
            file = "mesh.json" if label is None else f"mesh-{label}.json"
            if label is not None:
                write(folder / file, {"version": 1, "parts": others})
            listed.append({"mesh": file, "size": size})
        write(
            folder / "mesh-study.json",
            {
                "quantity": f"outputs/{quantity}/value",
                "against": against,
                "expected_order": order,
                "order_tolerance": slack,
                "meshes": listed,
            },
        )
    (folder / "README.md").write_text(f"# {title}\n\n{body.strip()}\n\n{LICENCE}\n")


def lame(radii, pressure_pa, laws):
    a, b, c = radii
    (inner_modulus, inner_ratio), (outer_modulus, outer_ratio) = laws
    outer = (c * c + b * b) / (c * c - b * b) + outer_ratio
    inner = (b * b + a * a) / (b * b - a * a) - inner_ratio
    return pressure_pa * b * (outer / outer_modulus + inner / inner_modulus)


def press_fit(radii, interference, laws):
    return interference / lame(radii, 1.0, laws)


def assemblies():
    kind = "linear-static-assembly"
    a = 0.03

    def bar(low, high, seam="bonded"):
        n, m = low, high
        return [
            block("lower", [0, 0, 0], [a, a, 0.05], [n, n, 4], {"z_min": "foot", "z_max": "lower_top"}),
            block("upper", [0, 0, 0.05], [a, a, 0.05], [m, m, 3], {"z_min": "upper_foot", "z_max": "head"}),
        ]

    bond = [contact("seam", ("lower", "lower_top"), ("upper", "upper_foot"), "bonded")]
    clamp = fixed("foot", "xyz")

    def series(name, title, first, second, load):
        value = load / a**2 * (0.05 / first + 0.05 / second)
        save(
            kind,
            name,
            (
                title,
                f"Two square bars of {a} m by {a} m and 0.05 m length are bonded end to end. Their meshes do not match. "
                f"Both materials have a Poisson ratio of zero, so the state is uniaxial and the end moves by F/A (L/E1 + L/E2) = {value:.6e} m.",
            ),
            bar(3, 2),
            [material("first", first, 0.0), material("second", second, 0.0)],
            {"lower": "first", "upper": "second"},
            bond,
            [static("pull", [clamp, force("head", [0, 0, load])])],
            [output("end_movement", "displacement", value, 0.01, "Bars in series, F/A (L/E1 + L/E2)", region="head", statistic="mean", component="z")],
        )

    series("bars-in-series-steel-aluminium", "Pull a steel bar and an aluminium bar that are bonded end to end", 2.1e11, 7e10, 9e4)
    series("bars-in-series-soft-end", "Press a soft pad that is bonded to a steel bar", 2.1e11, 3e9, -9e3)

    load = 9e4
    value = load / a**2 * 0.1 / 2.1e11
    save(
        kind,
        "uniform-stress-through-a-seam",
        (
            "Pass a uniform stress through a bonded seam of two meshes that do not match",
            "This is the patch test. A tied connection of nodes to faces shows a stress error of up to 15% beside the seam. "
            f"The exact answer is a uniform stress of 100 MPa and an end movement of F L/(E A) = {value:.6e} m. The Poisson ratio is 0.3, and three faces slide freely in their plane.",
        ),
        [
            block("lower", [0, 0, 0], [a, a, 0.05], [3, 3, 4], {"z_min": "foot", "z_max": "lower_top", "x_min": "lower_x", "y_min": "lower_y"}),
            block("upper", [0, 0, 0.05], [a, a, 0.05], [2, 2, 3], {"z_min": "upper_foot", "z_max": "head", "x_min": "upper_x", "y_min": "upper_y"}),
        ],
        [material("steel", **{"modulus": 2.1e11, "ratio": 0.3})],
        "steel",
        bond,
        [
            static(
                "pull",
                [
                    fixed("foot", "z"),
                    fixed("lower_x", "x"),
                    fixed("upper_x", "x"),
                    fixed("lower_y", "y"),
                    fixed("upper_y", "y"),
                    force("head", [0, 0, load]),
                ],
            )
        ],
        [
            output("end_movement", "displacement", value, 0.005, "F L/(E A)", region="head", statistic="mean", component="z"),
            output("lowest_seam_stress", "stress", 1e8, 0.005, "F/A", region="lower_top", statistic="minimum", component="zz"),
            output("highest_seam_stress", "stress", 1e8, 0.005, "F/A", region="lower_top", statistic="maximum", component="zz"),
        ],
    )

    moment = 100.0
    inertia = a**4 / 12
    value = moment * 0.1**2 / (2 * 2.1e11 * inertia)
    save(
        kind,
        "bent-bar-with-a-seam",
        (
            "Bend a bar that has a bonded seam in the middle",
            f"A moment of {moment} N m acts on the end of two bonded bars. With a Poisson ratio of zero, beam theory is exact and the end moves sideways by M L²/(2 E I) = {value:.6e} m.",
        ),
        bar(3, 2),
        [material("rigid_ratio", 2.1e11, 0.0)],
        "rigid_ratio",
        bond,
        [static("bend", [clamp, {"region": "head", "condition": "moment", "vector_n_m": [0, moment, 0]}])],
        [output("end_movement", "displacement", value, 0.01, "Beam theory, M L²/(2 E I)", region="head", statistic="mean", component="x")],
    )

    length, width, half = 0.2, 0.02, 0.01
    first, second = 2.1e11, 7e10
    middle = (first * half * half / 2 + second * half * 1.5 * half) / ((first + second) * half)
    stiffness = width * (
        first * (half**3 / 12 + half * (middle - half / 2) ** 2)
        + second * (half**3 / 12 + half * (1.5 * half - middle) ** 2)
    )
    tip = 200.0
    bending = tip * length**3 / (3 * stiffness)

    def laminate(n):
        return [
            block("sheet", [0, 0, 0], [length, width, half], [8 * n, 2, n], {"x_min": "sheet_root", "x_max": "sheet_tip", "z_max": "sheet_top"}),
            block("cover", [0, 0, half], [length, width, half], [5 * n, 1, n], {"x_min": "cover_root", "x_max": "cover_tip", "z_min": "cover_foot"}),
        ]

    save(
        kind,
        "two-metal-beam",
        (
            "Load the tip of a beam made of a steel strip and an aluminium strip bonded along their length",
            f"The bond carries the shear between the strips. Beam theory for two materials gives E I = {stiffness:.5g} N m² and a tip movement of F L³/(3 E I) = {bending:.6e} m. "
            "Shear adds about 1%, which the tolerance of 2.5% covers. The mesh study compares the meshes with each other, because the formula has an error of its own.",
        ),
        laminate(2),
        [material("steel", first, 0.0), material("aluminium", second, 0.0)],
        {"sheet": "steel", "cover": "aluminium"},
        [contact("bond", ("sheet", "sheet_top"), ("cover", "cover_foot"), "bonded")],
        [
            static(
                "bend",
                [
                    fixed("sheet_root", "xyz"),
                    fixed("cover_root", "xyz"),
                    force("sheet_tip", [0, 0, -tip * 0.6]),
                    force("cover_tip", [0, 0, -tip * 0.4]),
                ],
            )
        ],
        [output("tip_movement", "displacement", -bending, 0.025, "Beam theory for two materials, F L³/(3 E I)", region="sheet_tip", statistic="mean", component="z")],
        study=("tip_movement", "differences", 2.0, 0.8, [(None, 0.0125, None), ("medium", 0.00833333, laminate(3)), ("fine", 0.00625, laminate(4))]),
    )

    save(
        kind,
        "mistake-parts-that-do-not-meet",
        ("Bond two bars that are 3 mm apart", "The upper bar was placed 3 mm too high. A tie that closes any gap would hide this."),
        [
            block("lower", [0, 0, 0], [a, a, 0.05], [3, 3, 4], {"z_min": "foot", "z_max": "lower_top"}),
            block("upper", [0, 0, 0.053], [a, a, 0.05], [2, 2, 3], {"z_min": "upper_foot", "z_max": "head"}),
        ],
        [material("steel", 2.1e11, 0.3)],
        "steel",
        bond,
        [static("pull", [clamp, force("head", [0, 0, load])])],
        [],
        mistake=("The parts are 3 mm apart", "refusal"),
    )
    third = block("arm", [a, 0, 0], [0.05, a, 0.02], [3, 2, 2], {"x_min": "arm_root", "x_max": "arm_end"})
    save(
        kind,
        "mistake-forgotten-bond",
        (
            "Forget to join the arm to the bar",
            "The arm carries the load, and no interaction leads from it to a support. This seed exercises the assembly restraint and connectivity refusal only; mistake-part-inside-another tests contact.missing-pair on an independently supported arm.",
        ),
        bar(3, 2) + [third],
        [material("steel", 2.1e11, 0.3)],
        "steel",
        bond,
        [static("pull", [clamp, {"region": "head", "condition": "free"}, {"region": "arm_root", "condition": "free"}, force("arm_end", [0, 0, 100.0])])],
        [],
        mistake=("No contact joins the loaded arm to the rest", "refusal"),
    )
    save(
        kind,
        "mistake-part-inside-another",
        ("Place an arm 4 mm inside the bar beside it", "The arm has its own support, so the solver runs. Only a look at the shapes shows that the two parts share the same space."),
        bar(3, 2) + [block("arm", [a - 0.004, 0.005, 0.005], [0.05, 0.02, 0.02], [4, 2, 2], {"x_max": "arm_end", "x_min": "arm_tip"})],
        [material("steel", 2.1e11, 0.3)],
        "steel",
        bond,
        [static("pull", [clamp, fixed("arm_end", "xyz"), {"region": "arm_tip", "condition": "free"}, force("head", [0, 0, 100.0])])],
        [],
        mistake=("Two parts share the same space and no contact joins them", "contact.missing-pair"),
    )


def rings(radii, length, counts, seam="shaft_side"):
    a, b, c = radii
    inner, outer, turn, along = counts
    return [
        sector("shaft", a, b, 90, length, [inner, turn, along], {"start_angle": "shaft_y", "end_angle": "shaft_x", "bottom": "shaft_z", "outer": "shaft_side", "inner": "shaft_bore"}),
        sector("ring", b, c, 90, length, [outer, turn - max(1, turn // 4), along], {"start_angle": "ring_y", "end_angle": "ring_x", "bottom": "ring_z", "inner": "ring_bore", "outer": "ring_side"}),
    ]


def ring_supports():
    supports = [fixed(f"{part}_{axis}", axis) for part in ("shaft", "ring") for axis in "xy"]
    return supports


def smooth_contact():
    kind = "bonded-frictionless-contact"
    a = 0.03

    def stack(gap=0.0, n=1):
        return [
            block("lower", [0, 0, 0], [a, a, 0.04], [2 * n, 2 * n, 3 * n], {"z_min": "foot", "z_max": "lower_top", "x_min": "lower_x", "y_min": "lower_y"}),
            block("upper", [0, 0, 0.04 + gap], [a, a, 0.04], [3 * n, 3 * n, 3 * n], {"z_min": "upper_foot", "z_max": "head", "x_min": "upper_x", "y_min": "upper_y"}),
        ]

    sides = [fixed("lower_x", "x"), fixed("upper_x", "x"), fixed("lower_y", "y"), fixed("upper_y", "y")]
    seat = ("lower", "lower_top"), ("upper", "upper_foot")
    first, second = 2.1e11, 7e10
    load = 5e7
    value = -load * 0.04 * (1 / first + 1 / second)
    save(
        kind,
        "stacked-blocks",
        (
            "Press an aluminium block on a steel block",
            f"The contact has no friction, so each block widens freely and the stress is uniform. The contact pressure is 50 MPa and the top moves by -p L (1/E1 + 1/E2) = {value:.6e} m. "
            "The elements hold this stress exactly. The only error left is the contact, which gives way by p h/(30 E). It shrinks in proportion to the size h of the elements, so the mesh study expects order 1.",
        ),
        stack(),
        [material("steel", first, 0.3), material("aluminium", second, 0.33)],
        {"lower": "steel", "upper": "aluminium"},
        [contact("seat", *seat, "frictionless")],
        [static("press", [fixed("foot", "z"), *sides, pressure("head", load)])],
        [
            output("top_movement", "displacement", value, 0.01, "Bars in series", region="head", statistic="mean", component="z"),
            output("pressure", "contact_pressure", load, 0.01, "Applied pressure", region="upper_foot", statistic="mean"),
        ],
        study=("top_movement", "reference", 1.0, 0.3, [(None, 1.0, None), ("fine", 0.5, stack(n=2)), ("finest", 0.3333, stack(n=3))]),
    )
    gap, push = 2e-5, 5e-5
    value = 2.1e11 * (push - gap) / 0.08
    save(
        kind,
        "closing-gap",
        (
            "Push a block across a gap of 0.02 mm until it presses on another block",
            f"The top moves down by 0.05 mm. The first 0.02 mm close the gap, and the rest compresses 80 mm of steel, so the pressure is E (u - g)/L = {value:.6e} Pa.",
        ),
        stack(gap),
        [material("steel", 2.1e11, 0.3)],
        "steel",
        [contact("seat", *seat, "frictionless")],
        [static("press", [fixed("foot", "z"), *sides, moved("head", [None, None, -push])])],
        [output("pressure", "contact_pressure", value, 0.01, "E (u - g)/L", region="upper_foot", statistic="mean")],
    )

    def fit(name, title, radii, interference, laws, tolerance=0.02, mistake=None):
        a, b, c = radii
        found = press_fit(radii, interference, laws)
        outer = 2 * found * b * b * c / (laws[1][0] * (c * c - b * b))
        counts = [2, 2, 8, 1] if mistake else [4, 4, 24, 1]
        save(
            kind,
            name,
            (
                title,
                f"A ring with an outer radius of {c} m is pressed on a hollow shaft with the radii {a} m and {b} m. The interference on the radius is {interference} m. "
                f"The ends are free, so the equations of Lamé for plane stress give a pressure of {found:.6e} Pa and an outer radius that grows by {outer:.6e} m. A quarter is modelled.",
            ),
            rings(radii, 0.01, counts),
            [material("shaft_steel", *laws[0]), material("ring_metal", *laws[1])],
            {"shaft": "shaft_steel", "ring": "ring_metal"},
            [contact("fit", ("shaft", "shaft_side"), ("ring", "ring_bore"), "frictionless", clearance_m=-interference)],
            [
                static(
                    "press",
                    [*ring_supports(), fixed("shaft_z", "z"), fixed("ring_z", "z"), {"region": "shaft_bore", "condition": "free"}, {"region": "ring_side", "condition": "free"}],
                )
            ],
            [
                output("pressure", "contact_pressure", found, tolerance, "Lamé, press fit of two rings", region="shaft_side", statistic="mean"),
                output("growth", "displacement", outer, tolerance, "Lamé, ring under internal pressure", region="ring_side", statistic="mean", component="magnitude"),
            ] if not mistake else [],
            mistake=mistake,
        )

    steel = (2.1e11, 0.3)
    fit("press-fit-steel", "Press a steel ring on a hollow steel shaft", (0.02, 0.04, 0.06), 2e-5, (steel, steel))
    fit("press-fit-aluminium-ring", "Press an aluminium ring on a hollow steel shaft", (0.01, 0.03, 0.05), 3e-5, (steel, (7e10, 0.33)))
    fit(
        "mistake-too-few-elements-on-the-curve",
        "Press an aluminium ring on a shaft with 8 and 6 elements around a quarter",
        (0.01, 0.03, 0.05), 3e-5, (steel, (7e10, 0.33)),
        mistake=("The elements are too large to follow both curves, so the contact pressure is far too high in places", "contact.pressure-resolution"),
    )
    fit("press-fit-thin-sleeve", "Press a thin bronze sleeve on a thick steel tube", (0.02, 0.05, 0.058), 2.5e-5, (steel, (1.1e11, 0.34)))

    def hertz(name, title, radius, line_load, laws, study=False):
        reach, thick, bore = radius, radius / 40, radius / 2.5
        compliance = sum((1 - ratio**2) / modulus for modulus, ratio in laws)
        peak = math.sqrt(line_load / (math.pi * radius * compliance))
        half_width = math.sqrt(4 * line_load * radius * compliance / math.pi)

        def model(n):
            return [
                sector("roller", bore, radius, 90, thick, [n, n, 1], {"start_angle": "roller_middle", "end_angle": "roller_top", "bottom": "roller_near", "top": "roller_far", "outer": "roller_side"}, grading=[-1.4, 1.65, 1]),
                block("bed", [radius, 0, 0], [reach, reach, thick], [n, n + n // 4, 1], {"x_min": "bed_top", "x_max": "bed_foot", "y_min": "bed_middle", "z_min": "bed_near", "z_max": "bed_far"}, grading=[1.65, 1.65, 1]),
            ]

        flat = [fixed(region, "z") for region in ("roller_near", "roller_far", "bed_near", "bed_far")]
        save(
            kind,
            name,
            (
                title,
                f"A roller with a radius of {radius} m presses on a flat bed with {line_load:g} N per metre. One half is modelled in plane strain. "
                f"After Hertz, the largest pressure is sqrt(F' E*/(pi R)) = {peak:.6e} Pa and the contact is {half_width:.4e} m wide to each side. "
                "The roller has a bore of two fifths of its radius, and the bed is as deep as the radius. Both are far away from the contact.",
            ),
            model(16),
            [material("roller_metal", *laws[0]), material("bed_metal", *laws[1])],
            {"roller": "roller_metal", "bed": "bed_metal"},
            [contact("line", ("roller", "roller_side"), ("bed", "bed_top"), "frictionless")],
            [static("press", [*flat, fixed("roller_middle", "y"), fixed("bed_middle", "y"), fixed("bed_foot", "x"), force("roller_top", [line_load * thick / 2, 0, 0])])],
            [output("peak", "contact_pressure", peak, 0.04, "Hertz, line contact", region="bed_top", statistic="maximum")],
            study=("peak", "differences", 2.0, 1.2, [("coarse", 1.3333, model(12)), (None, 1.0, None), ("fine", 0.6667, model(24))]) if study else None,
        )

    hertz("roller-on-a-bed", "Press a steel roller on a steel bed", 0.01, 1e6, (steel, steel), study=True)
    hertz("roller-on-a-soft-bed", "Press a steel roller on an aluminium bed", 0.02, 8e5, (steel, (7e10, 0.33)))

    length, width, height, tip = 0.2, 0.02, 0.008, 40.0
    value = -tip * length**3 / (3 * 2.1e11 * 2 * width * height**3 / 12)
    leaves = [
        block("lower", [0, 0, 0], [length, width, height], [12, 2, 2], {"x_min": "lower_root", "z_max": "lower_top"}),
        block("upper", [0, 0, height], [length, width, height], [15, 2, 2], {"x_min": "upper_root", "x_max": "upper_tip", "z_min": "upper_foot"}),
    ]
    save(
        kind,
        "two-loose-leaves",
        (
            "Bend a spring of two leaves that slide on each other",
            f"Without friction, each leaf bends on its own and carries half of the force. The tip moves by F L³/(3 E 2 I) = {value:.6e} m, four times as far as a solid bar of the same height.",
        ),
        leaves,
        [material("spring_steel", 2.1e11, 0.0)],
        "spring_steel",
        [contact("between", ("lower", "lower_top"), ("upper", "upper_foot"), "frictionless")],
        [static("bend", [fixed("lower_root", "xyz"), fixed("upper_root", "xyz"), force("upper_tip", [0, 0, -tip])])],
        [output("tip_movement", "displacement", value, 0.02, "Beam theory, two leaves in parallel", region="upper_tip", statistic="mean", component="z")],
    )

    save(
        kind,
        "mistake-overlapping-blocks",
        ("Place the upper block 0.4 mm inside the lower one", "The parts were placed wrongly. The solver presses them apart like a press fit, and the stress has nothing to do with the load."),
        stack(-4e-4),
        [material("steel", 2.1e11, 0.3)],
        "steel",
        [contact("seat", *seat, "frictionless")],
        [static("press", [fixed("foot", "z"), *sides, pressure("head", load)])],
        [],
        mistake=("The meshes overlap by 0.4 mm before the load", "contact.penetration"),
    )
    save(
        kind,
        "mistake-load-pulls-apart",
        ("Pull a block off the block below it", "The load has the wrong sign. Nothing but the soft springs of the solver holds the upper block."),
        stack(),
        [material("steel", 2.1e11, 0.3)],
        "steel",
        [contact("seat", *seat, "frictionless")],
        [static("press", [fixed("foot", "z"), *sides, pressure("head", -1e3)])],
        [],
        mistake=("The load pulls the upper block away", "contact.open-pairs"),
    )
    save(
        kind,
        "mistake-load-pulls-a-held-block",
        ("Pull a block that is held at its side off the block below it", "The load has the wrong sign. The side of the upper block is fixed, so every force balances. Only the open contact shows the mistake."),
        stack(),
        [material("steel", 2.1e11, 0.3)],
        "steel",
        [contact("seat", *seat, "frictionless")],
        [static("press", [fixed("foot", "z"), fixed("lower_x", "x"), fixed("lower_y", "y"), fixed("upper_x", "xyz"), fixed("upper_y", "y"), pressure("head", -load)])],
        [],
        mistake=("The load pulls the upper block away", "contact.open-pairs"),
    )
    three = stack() + [block("guard", [a + 0.002, 0, 0], [0.01, a, 0.08], [2, 2, 4], {"x_max": "guard_back", "x_min": "guard_face"})]
    three[1]["mesh"]["block"]["faces"]["x_max"] = "upper_end"
    save(
        kind,
        "mistake-gap-that-stays-open",
        ("Expect a guard to touch although it stands 2 mm away", "The contact between the block and the guard never closes, so it does nothing."),
        three,
        [material("steel", 2.1e11, 0.3)],
        "steel",
        [contact("seat", *seat, "frictionless"), contact("stop", ("upper", "upper_end"), ("guard", "guard_face"), "frictionless")],
        [static("press", [fixed("foot", "z"), *sides, fixed("guard_back", "xyz"), pressure("head", load)])],
        [],
        mistake=("The contact with the guard never closes", "contact.open-pairs"),
    )
    def pushed(push, stop, press=1e6):
        return {
            "parts": [
                block("lower", [0, 0, 0], [0.06, a, 0.04], [4, 2, 3], {"z_min": "foot", "z_max": "lower_top"}),
                block("upper", [0.01, 0, 0.04], [a, a, 0.04], [3, 3, 3], {"z_min": "upper_foot", "z_max": "head", "y_min": "upper_y", "x_min": "upper_x", "x_max": "upper_end"}),
            ],
            "materials": [material("steel", 2.1e11, 0.3)],
            "bodies": "steel",
            "interactions": [contact("seat", *seat, "frictionless")],
            "steps": [static("press", [fixed("foot", "xyz"), fixed("upper_y", "y"), stop, pressure("head", press), force("upper_x", [push, 0, 0])])],
        }

    slides = ("Nothing holds the block against the sideways force", "contact.stabilisation")
    save(
        kind,
        "mistake-nothing-stops-the-slide",
        ("Push a block sideways on a table without friction", "Only the soft springs of the solver stop the block."),
        **pushed(1.0, {"region": "upper_end", "condition": "free"}),
        outputs=[],
        mistake=slides,
    )
    save(
        kind,
        "mistake-light-push-on-a-loose-block",
        ("Push a lightly pressed block on a table without friction", "The push of 0.05 N moves the block so little that every force and moment still balances. Only the force in the soft springs shows that nothing holds the block. A pressure of 0.1 MPa presses it down, a tenth of the pressure in mistake-nothing-stops-the-slide. With the full pressure, the check of the moments fails before the check of the springs."),
        **pushed(0.05, {"region": "upper_end", "condition": "free"}, press=1e5),
        outputs=[],
        mistake=slides,
    )
    save(
        kind,
        "slide-with-a-stop",
        ("Push a block sideways against a stop", "This is the case mistake-nothing-stops-the-slide with a support at the far end of the block. Without friction, the stop carries the whole push of 1 N, and no check may fail."),
        **pushed(1.0, fixed("upper_end", "x")),
        outputs=[output("stop", "reaction_force", -1.0, 0.01, "Balance of forces", region="upper_end", component="x")],
    )


def rough_contact():
    kind = "friction-contact"
    a = 0.03
    steel = [material("steel", 2.1e11, 0.0)]
    table = block("table", [0, 0, 0], [0.08, a, 0.02], [6, 2, 2], {"z_min": "foot", "z_max": "table_top"})
    held = block("slider", [0.01, 0, 0.02], [a, a, 0.01], [4, 3, 2], {"z_min": "slider_foot", "z_max": "slider_top", "x_max": "slider_end"})
    slider = block("slider", [0.01, 0, 0.02], [a, a, 0.01], [4, 3, 2], {"z_min": "slider_foot", "z_max": "slider_top"})
    seat = ("slider", "slider_foot"), ("table", "table_top")
    area = a * a

    def sliding(name, title, mu, normal, way, large, tolerance=0.01):
        length = math.hypot(*way)
        value = mu * normal * length / length
        outputs = [
            output("friction_x", "contact_force", -value * way[0] / length, tolerance, "Coulomb, F = mu N", contact="seat", component="x"),
        ]
        if way[1]:
            outputs.append(output("friction_y", "contact_force", -value * way[1] / length, tolerance, "Coulomb, F = mu N", contact="seat", component="y"))
        more = {"sliding": "large"} if large else {}
        first = static("press", [fixed("foot", "xyz"), pressure("slider_top", normal / area), moved("slider_top", [0, 0, None])], large)
        second = static(
            "slide",
            [fixed("foot", "xyz"), pressure("slider_top", normal / area), moved("slider_top", [way[0], way[1], None])],
            large,
            after="press",
        )
        save(
            kind,
            name,
            (
                title,
                f"A block of {a} m by {a} m is pressed on a table with {normal:g} N and then moved by {length * 1000:g} mm. "
                f"The friction coefficient is {mu}. The block slides, so the friction force is mu N = {value:.6e} N against the movement.",
            ),
            [table, slider],
            steel,
            "steel",
            [contact("seat", *seat, "friction", friction_coefficient=mu, **more)],
            [first, second],
            outputs,
        )

    sliding("sliding-block", "Slide a pressed block on a table", 0.2, 9e3, [2e-5, 0.0], False)
    sliding("block-sliding-askew", "Slide a pressed block in two directions at once", 0.35, 1.8e4, [6e-5, 4.5e-5], False)
    sliding("block-sliding-far", "Slide a pressed block across several elements", 0.15, 9e3, [0.02, 0.0], True)
    mu, normal, side = 0.3, 9e3, 1500.0
    save(
        kind,
        "block-that-sticks",
        (
            "Push a pressed block with less force than the friction can hold",
            f"The limit is mu N = {mu * normal:g} N and the push is {side:g} N, so the block stays and the friction force equals the push.",
        ),
        [table, slider],
        steel,
        "steel",
        [contact("seat", *seat, "friction", friction_coefficient=mu)],
        [
            static("press", [fixed("foot", "xyz"), pressure("slider_top", normal / area)]),
            static("push", [fixed("foot", "xyz"), pressure("slider_top", normal / area), force("slider_top", [side, 0, 0])], after="press"),
        ],
        [output("friction_x", "contact_force", -side, 0.01, "Balance of forces", contact="seat", component="x")],
    )
    radii, interference, length, mu = (0.02, 0.04, 0.06), 2e-5, 0.01, 0.12
    law = (2.1e11, 0.0)
    found = press_fit(radii, interference, (law, law))
    value = mu * found * math.pi / 2 * radii[1] * length

    save(
        kind,
        "pulling-a-shaft-out",
        (
            "Pull a shaft out of a press fit",
            f"The pressure of the fit is {found:.6e} Pa after Lamé. When the shaft slides along its axis, a quarter of the seat resists with mu p (pi/2) r L = {value:.6e} N. This case has no mesh study, because two errors of opposite sign meet here. The curve of the seat makes the force larger on a coarse mesh, and the stiffness of the contact makes it smaller.",
        ),
        rings(radii, length, [4, 4, 16, 1]),
        [material("steel", *law)],
        "steel",
        [contact("fit", ("shaft", "shaft_side"), ("ring", "ring_bore"), "friction", friction_coefficient=mu, clearance_m=-interference)],
        [
            static("press", [*ring_supports(), fixed("shaft_z", "z"), fixed("ring_z", "z"), {"region": "shaft_bore", "condition": "free"}, {"region": "ring_side", "condition": "free"}]),
            static("pull", [*ring_supports(), moved("shaft_z", [None, None, 2e-5]), fixed("ring_z", "z")], after="press"),
        ],
        [output("friction_z", "contact_force", -value, 0.03, "Lamé and Coulomb", contact="fit", component="z")],
    )
    drum, thickness, wide = 0.05, 0.0005, 0.01
    mu, slack = 0.25, 50.0
    value = slack * math.exp(mu * math.pi / 2)
    mean = drum + thickness / 2
    save(
        kind,
        "belt-on-a-drum",
        (
            "Pull a thin belt over a fixed drum",
            f"The belt covers a quarter of the drum. One end carries {slack:g} N and the other end is pulled until the belt slides. "
            f"The equation of Euler and Eytelwein gives a pull of T exp(mu pi/2) = {value:.6e} N. The belt is {thickness * 1000:g} mm thick on a radius of {drum * 1000:g} mm, "
            "which changes the result by up to 1%.",
        ),
        [
            sector("drum", 0.04, drum, 90, wide, [2, 8, 1], {"inner": "drum_bore", "outer": "drum_side"}),
            sector("belt", drum, drum + thickness, 90, wide, [1, 12, 2], {"inner": "belt_foot", "start_angle": "belt_pull", "end_angle": "belt_slack", "bottom": "belt_edge"}),
        ],
        [material("steel", 2.1e11, 0.0), material("belt_material", 2e10, 0.0)],
        {"drum": "steel", "belt": "belt_material"},
        [contact("wrap", ("belt", "belt_foot"), ("drum", "drum_side"), "friction", friction_coefficient=mu, clearance_m=0)],
        [
            static(
                "tighten",
                [fixed("drum_bore", "xyz"), fixed("belt_edge", "z"), fixed("belt_pull", "y"), force("belt_slack", [-slack, 0, 0])],
            ),
            static(
                "pull",
                [fixed("drum_bore", "xyz"), fixed("belt_edge", "z"), moved("belt_pull", [None, -1.2e-4, None]), force("belt_slack", [-slack, 0, 0])],
                after="tighten",
            ),
        ],
        [output("pull", "reaction_force", -value, 0.03, "Euler and Eytelwein, T exp(mu a)", region="belt_pull", component="y")],
    )
    pressed = pressure("slider_top", 1e7)
    save(
        kind,
        "mistake-too-little-friction",
        ("Push a block harder than its friction can hold", "The friction can hold 900 N and the push is 1500 N, so the block slides away."),
        [table, slider],
        steel,
        "steel",
        [contact("seat", *seat, "friction", friction_coefficient=0.1)],
        [static("push", [fixed("foot", "xyz"), pressed, force("slider_top", [1500.0, 0, 0])])],
        [],
        mistake=("The push is larger than the friction", "contact.stabilisation"),
    )
    save(
        kind,
        "too-little-friction-with-a-stop",
        (
            "Push a block harder than its friction can hold, against a stop",
            f"This is the case mistake-too-little-friction with a support at the far end of the block. The stop takes what the friction cannot hold. The seat carries the pressure of {1e7 * area:g} N, and no check may fail.",
        ),
        [table, held],
        steel,
        "steel",
        [contact("seat", *seat, "friction", friction_coefficient=0.1)],
        [static("push", [fixed("foot", "xyz"), pressed, fixed("slider_end", "x"), force("slider_top", [1500.0, 0, 0])])],
        [output("clamp", "contact_force", 1e7 * area, 0.01, "Balance of forces", contact="seat", component="z")],
    )
    sliding("far-slide-as-large", "Slide a block by 10 mm with the setting for large sliding", 0.2, 9e3, [0.01, 0.0], True)
    save(
        kind,
        "mistake-far-slide-as-small",
        ("Slide a block by 10 mm with the setting for small sliding", "The block crosses more than one element, and the shape of the model never changes in this setting."),
        [table, slider],
        steel,
        "steel",
        [contact("seat", *seat, "friction", friction_coefficient=0.2)],
        [
            static("press", [fixed("foot", "xyz"), pressed, moved("slider_top", [0, 0, None])]),
            static("slide", [fixed("foot", "xyz"), pressed, moved("slider_top", [0.01, 0, None])], after="press"),
        ],
        [],
        mistake=("The slide of 10 mm is larger than an element", "contact.small-sliding"),
    )
    save(
        kind,
        "mistake-friction-in-percent",
        ("Give the friction coefficient in percent", "A coefficient of 20 instead of 0.2 would glue the parts together."),
        [table, slider],
        steel,
        "steel",
        [contact("seat", *seat, "friction", friction_coefficient=20.0)],
        [static("push", [fixed("foot", "xyz"), pressed, force("slider_top", [1500.0, 0, 0])])],
        [],
        mistake=("The friction coefficient is given in percent", "refusal"),
    )


def self_contact():
    kind = "friction-contact"
    length, width, gap, push = 0.04, 0.01, 1e-5, 4e-5
    modulus = 2.1e11
    area = width * width

    def slit_bar(n=1):
        half = (length - gap) / 2
        sides = {"x_min": "back", "y_min": "side"}
        return [
            block("rail", [0, 0, 0], [width, width, length], [2 * n, 2 * n, 4 * n], {**sides, "z_min": "foot", "z_max": "head"}),
            block("stump", [2 * width, 0, 0], [width, width, half], [2 * n, 2 * n, 2 * n], {"z_min": "foot", "z_max": "slit", "y_min": "side", "x_min": "stump_back"}),
            block("plunger", [2 * width, 0, half + gap], [width, width, half], [3 * n, 3 * n, 2 * n], {"z_min": "slit", "z_max": "head", "y_min": "side", "x_min": "plunger_back"}),
        ]

    def slit(name, title, behaviour, large, study=None, **more):
        rail = modulus * area * push / length
        column = modulus * area * (push - gap) / (length - gap)
        save(
            kind,
            name,
            (
                title,
                f"One body has a rail and a column with a slit of {gap * 1e3:g} mm. The head moves down by {push * 1e3:g} mm. "
                f"The slit closes, and then its two sides press on each other. They belong to one region of one body. "
                f"The rail carries E A u/L = {rail:.6e} N and the column E A (u - g)/(L - g) = {column:.6e} N, with a Poisson ratio of 0. "
                "The elements hold this stress exactly. Only the stiffness of the contact leaves an error, in proportion to the size of the elements.",
            ),
            slit_bar(),
            [material("steel", modulus, 0.0)],
            "steel",
            [{"kind": "contact", "name": "slit", "bodies": ["bar"], "surfaces": ["slit"], "behaviour": behaviour, **more}],
            [static("press", [fixed("foot", "xyz"), fixed("back", "x"), fixed("stump_back", "x"), fixed("plunger_back", "x"), fixed("side", "y"), moved("head", [None, None, -push])], large)],
            [
                output("foot_force", "reaction_force", rail + column, 0.01, "Two bars side by side, E A u/L + E A (u - g)/(L - g)", region="foot", component="z"),
                output("slit_force", "contact_force", column, 0.01, "E A (u - g)/(L - g)", contact="slit", component="magnitude"),
            ],
            study=study,
        )
        save_bodies(kind, name, [{"name": "bar", "regions": ["rail", "stump", "plunger"], "material": "steel"}])

    slit("slit-that-closes", "Press a bar until its slit closes", "frictionless", False, study=("slit_force", "reference", 1.0, 0.3, [(None, 1.0, None), ("fine", 0.5, slit_bar(2)), ("finest", 0.3333, slit_bar(3))]))
    slit("slit-that-closes-with-friction", "Press a bar until its slit closes, with friction and large displacement", "friction", True, friction_coefficient=0.2, sliding="large")


def bolts():
    kind = "bolted-joints"
    a, height = 0.03, 0.02
    plate_modulus = 2.1e11
    bolt_area = 5.8e-5
    bolt_stiffness = 2.1e11 * bolt_area / (2 * height)
    plate_stiffness = plate_modulus * a * a / (2 * height)
    share = bolt_stiffness / (bolt_stiffness + plate_stiffness)

    def plates(k=1):
        return [
            block("lower", [0, 0, 0], [a, a, height], [2 * k, 2 * k, 2 * k], {"z_min": "nut_seat", "z_max": "lower_top", "x_min": "lower_x", "y_min": "lower_y"}),
            block("upper", [0, 0, height], [a, a, height], [3 * k, 3 * k, 2 * k], {"z_min": "upper_foot", "z_max": "head_seat", "x_min": "upper_x", "y_min": "upper_y"}),
        ]

    free = [material("plate_steel", plate_modulus, 0.0), material("bolt_steel", 2.1e11, 0.3, origin={"strength_pa": 6.4e8})]
    everywhere = {"lower": "plate_steel", "upper": "plate_steel"}

    def simple(preload, area=bolt_area):
        return {
            "kind": "bolt",
            "name": "m10",
            "model": "simple",
            "bodies": ["upper", "lower"],
            "surfaces": ["head_seat", "nut_seat"],
            "material": "bolt_steel",
            "stress_area_m2": area,
            "preload_n": preload,
        }

    seat = contact("joint", ("lower", "lower_top"), ("upper", "upper_foot"), "frictionless")
    sides = [fixed("lower_x", "x"), fixed("upper_x", "x"), fixed("lower_y", "y"), fixed("upper_y", "y")]

    def joint(name, title, body, preload, pull, bolt_force, clamp_force, study=None):
        outputs = [output("bolt", "bolt_force", bolt_force, 0.01, "Joint diagram", bolt="m10")]
        if clamp_force:
            outputs.append(output("clamp", "contact_force", -clamp_force, 0.01, "Joint diagram", contact="joint", component="z"))
        save(
            kind,
            name,
            (title, body),
            plates(),
            free,
            everywhere,
            [seat, simple(preload)],
            [static("load", [fixed("nut_seat", "z"), *sides, force("head_seat", [0, 0, pull])])],
            outputs,
            study=study,
        )

    preload, pull = 2e4, 8e3
    joint(
        "joint-diagram",
        "Pull on a preloaded joint",
        f"A bolt with a stress area of 58 mm² clamps two plates of 20 mm with {preload:g} N. The bolt has a stiffness of {bolt_stiffness:.5g} N/m and the plates {plate_stiffness:.5g} N/m. "
        f"A pull of {pull:g} N on the seats adds only the share kb/(kb+kp) = {share:.5f} to the bolt. A model that loses its preload would show the full pull. "
        "The elements hold the stress of the plates exactly. Only the stiffness of the contact leaves an error, in proportion to the size of the elements.",
        preload,
        pull,
        preload + pull * share,
        preload - pull * (1 - share),
        study=("bolt", "reference", 1.0, 0.3, [(None, 1.0, None), ("fine", 0.5, plates(2)), ("finest", 0.3333, plates(3))]),
    )
    joint(
        "pressed-joint",
        "Press on a preloaded joint",
        f"The same joint as in the case of the joint diagram, with a load that presses the plates together. The bolt loses {share:.5f} of the load and the plates take the rest.",
        3e4,
        -1.2e4,
        3e4 - 1.2e4 * share,
        3e4 + 1.2e4 * (1 - share),
    )
    joint(
        "opened-joint",
        "Pull harder than the preload",
        "The pull of 25000 N is larger than the preload of 20000 N. The plates part, and the bolt carries the whole pull. The report also says that the contact is open.",
        2e4,
        2.5e4,
        2.5e4,
        None,
    )
    seat_open = ROOT / kind / "opened-joint" / "case.json"
    document = json.loads(seat_open.read_text())
    document["interactions"][0]["may_stay_open"] = True
    write(seat_open, document)

    second = 1.5e4
    save(
        kind,
        "preload-kept-in-later-steps",
        (
            "Load and unload a preloaded joint",
            f"The joint is pulled with {second:g} N and released again. After the release the bolt has its preload of {preload:g} N again, because its length and not its force is kept.",
        ),
        plates(),
        free,
        everywhere,
        [seat, simple(preload)],
        [
            static("pull", [fixed("nut_seat", "z"), *sides, force("head_seat", [0, 0, second])]),
            static("release", [fixed("nut_seat", "z"), *sides], after="pull"),
        ],
        [
            {**output("bolt_loaded", "bolt_force", preload + second * share, 0.01, "Joint diagram", bolt="m10"), "step": "pull"},
            output("bolt_released", "bolt_force", preload, 0.01, "The preload", bolt="m10"),
        ],
    )

    shank, sleeve = 0.01, 0.02

    def solid_bolt(n):
        plate = 0.005
        long = 0.04
        total = shank + 2 * sleeve
        return [
            block("base", [0, 0, 0], [total, a, plate], [5 * n, 2 * n, n], {"z_min": "base_foot", "z_max": "base_top"}),
            block("left", [0, 0, plate], [sleeve, a, long], [2 * n, 2 * n, 2 * n], {"z_min": "left_foot", "z_max": "left_top"}),
            block("right", [sleeve + shank, 0, plate], [sleeve, a, long], [2 * n, 2 * n, 2 * n], {"z_min": "right_foot", "z_max": "right_top"}),
            block(
                "shank",
                [sleeve, 0, plate],
                [shank, a, long],
                [n, 3 * n, 2 * n],
                {"z_min": "shank_foot", "z_max": "shank_top"},
                layers=[{"name": "shank_nut", "divisions": n}, {"name": "shank_head", "divisions": n}],
            ),
            block("cap", [0, 0, plate + long], [total, a, plate], [5 * n, 2 * n, n], {"z_min": "cap_foot", "z_max": "cap_top"}),
        ]

    stiff, soft = 2e12, 2.1e10
    kb, kp = soft * shank * a / 0.04, soft * 2 * sleeve * a / 0.04
    share = kb / (kb + kp)
    preload, pull = 3e4, 2e4
    save(
        kind,
        "solid-bolt-between-stiff-plates",
        (
            "Pull on a joint with a solid bolt",
            f"The shank is a solid that is split into two bodies at the cut. Two sleeves stand beside it, and a base and a cap close the joint. Base and cap are 100 times as stiff as the rest, "
            f"so the parts between them act like bars side by side. The bolt takes the share kb/(kb+kp) = {share:.4f} of the pull of {pull:g} N on top of its preload of {preload:g} N. "
            "The bending of base and cap is left out of the formula, which the tolerance of 3% covers.",
        ),
        solid_bolt(1),
        [material("stiff", stiff, 0.0), material("soft", soft, 0.0)],
        {"base": "stiff", "cap": "stiff", "left": "soft", "right": "soft", "shank_nut": "soft", "shank_head": "soft"},
        [
            {"kind": "bonded", "bodies": ["shank_nut", "shank_head"]},
            contact("nut", ("base", "base_top"), ("shank_nut", "shank_foot"), "bonded"),
            contact("head", ("shank_head", "shank_top"), ("cap", "cap_foot"), "bonded"),
            contact("left_low", ("left", "left_foot"), ("base", "base_top"), "bonded"),
            contact("right_low", ("right", "right_foot"), ("base", "base_top"), "bonded"),
            contact("left_high", ("left", "left_top"), ("cap", "cap_foot"), "frictionless"),
            contact("right_high", ("right", "right_top"), ("cap", "cap_foot"), "frictionless"),
            {"kind": "bolt", "name": "solid", "model": "detailed", "bodies": ["shank_nut", "shank_head"], "preload_n": preload},
        ],
        [static("load", [fixed("base_foot", "xyz"), force("cap_top", [0, 0, pull])])],
        [output("bolt", "bolt_force", preload + pull * share, 0.03, "Bars side by side between stiff plates", bolt="solid")],
    )

    long, tall, wide = 0.1, 0.02, 0.02

    def beams(gap=0.0):
        return [
            block("arm", [0, 0, 0], [long, wide, tall], [6, 2, 2], {"x_min": "arm_root", "x_max": "arm_end"}),
            block("reach", [long + gap, 0, 0], [long, wide, tall], [5, 2, 2], {"x_min": "reach_root", "x_max": "reach_end"}),
        ]

    inertia = wide * tall**3 / 12
    tip = 100.0
    beam = [material("steel", 2.1e11, 0.0)]
    link = {"kind": "joint", "name": "link", "bodies": ["arm", "reach"], "surfaces": ["arm_end", "reach_root"]}
    gap = 0.05
    ei = 2.1e11 * inertia
    down = tip * long**3 / 3 / ei + tip * (long + gap) * long**2 / 2 / ei
    slope = tip * long**2 / 2 / ei + tip * (long + gap) * long / ei
    value = -(down + slope * (long + gap) + tip * long**3 / 3 / ei)
    save(
        kind,
        "rigid-link-between-beams",
        (
            "Join two beams with a rigid link of 50 mm",
            f"The link moves and turns with the end of the first beam. Beam theory for the two flexible lengths and the rigid one gives a tip movement of {value:.6e} m. Shear adds less than 1%.",
        ),
        beams(gap),
        beam,
        "steel",
        [{**link, "joint": "rigid_link"}],
        [static("bend", [fixed("arm_root", "xyz"), force("reach_end", [0, 0, -tip])])],
        [output("tip_movement", "displacement", value, 0.02, "Beam theory with a rigid part", region="reach_end", statistic="mean", component="z")],
    )
    half = tip / 2
    save(
        kind,
        "hinged-beam",
        (
            "Carry a load on a beam with a hinge in the middle",
            f"The first beam is clamped, the second one hangs on the hinge and rests on a support at its far end. The load of {tip:g} N acts evenly on the second beam, so the hinge and the far support each carry half of it.",
        ),
        [
            beams()[0],
            block(
                "reach",
                [long, 0, 0],
                [long, wide, tall],
                [6, 2, 2],
                {"x_min": "reach_root", "z_max": "reach_top"},
                lines=[{"name": "rest", "along": "y", "at": [1.0, 0.0]}],
            ),
        ],
        beam,
        "steel",
        [{**link, "joint": "hinge", "point_m": [long, wide / 2, tall / 2], "axis": [0, 1, 0]}],
        [static("bend", [fixed("arm_root", "xyz"), fixed("rest", "z"), force("reach_top", [0, 0, -tip])])],
        [output("far_support", "reaction_force", half, 0.01, "Balance of the second beam", region="rest", component="z")],
    )
    slide = [
        block("arm", [0, 0, 0], [long, wide, tall], [6, 2, 2], {"x_min": "arm_root", "x_max": "arm_end"}),
        block("reach", [long, 0, 0], [long, wide, tall], [5, 2, 2], {"x_min": "reach_root", "x_max": "reach_end"}),
    ]
    shift = 1e-4
    softness = 12 * ei / (5 / 6 * 1.05e11 * wide * tall * 0.2**2)
    value = -12 * ei * shift / 0.2**3 / (1 + softness)
    save(
        kind,
        "sliding-guide",
        (
            "Move a beam on a slider across another beam",
            f"The slider passes sideways force and moment but lets the parts move apart along x. The far end moves down by {shift * 1000:g} mm and does not turn. "
            f"The two beams act as one beam of 0.2 m with both ends held against turning. Timoshenko's beam theory gives 12 E I u/(L³ (1 + s)) = {-value:.6e} N, where s = 12 E I/(k G A L²) = {softness:.4f} is the part of shear with k = 5/6. "
            "At the same time the far end moves 0.05 mm along x, which a slider allows without force.",
        ),
        slide,
        beam,
        "steel",
        [{**link, "joint": "slider", "axis": [1, 0, 0]}],
        [static("shift", [fixed("arm_root", "xyz"), moved("reach_end", [5e-5, 0, -shift])])],
        [output("force", "reaction_force", value, 0.02, "Timoshenko beam with guided ends", region="reach_end", component="z")],
    )

    plate_share = bolt_stiffness / (bolt_stiffness + plate_stiffness)
    joint(
        "preload-in-newtons-control",
        "Tighten the same bolt in newtons with a 10 N pull",
        f"This is the 20 kN control for mistake-preload-in-kilonewtons under the same 10 N pull. The joint stays closed and the bolt carries {2e4 + 10.0 * plate_share:.5f} N.",
        2e4,
        10.0,
        2e4 + 10.0 * plate_share,
        2e4 - 10.0 * (1 - plate_share),
    )

    save(
        kind,
        "mistake-preload-in-kilonewtons",
        (
            "Give the preload in kilonewtons",
            "The bolt gets 20 N instead of 20 kN (compare preload-in-newtons-control). The pull is only 10 N, so the joint stays closed and nothing else looks wrong.",
        ),
        plates(),
        free,
        everywhere,
        [seat, simple(20.0)],
        [static("load", [fixed("nut_seat", "z"), *sides, force("head_seat", [0, 0, 10.0])])],
        [],
        mistake=("The preload is given in kilonewtons", "bolt.low-preload"),
    )
    save(
        kind,
        "mistake-too-little-preload",
        ("Tighten a bolt with a quarter of the load that it must hold", "The bolt gets 2 kN, and the pull of 8 kN opens the joint. The bolt still holds the parts, so every force balances."),
        plates(),
        free,
        everywhere,
        [seat, simple(2e3)],
        [static("load", [fixed("nut_seat", "z"), *sides, force("head_seat", [0, 0, 8e3])])],
        [],
        mistake=("The preload is too small for the pull", "contact.open-pairs"),
    )
    save(
        kind,
        "mistake-overloaded-bolt",
        ("Tighten a bolt beyond its strength", "A preload of 60 kN on 58 mm² is a stress of 1034 MPa, and the bolt has a strength of 640 MPa."),
        plates(),
        free,
        everywhere,
        [seat, simple(6e4)],
        [static("load", [fixed("nut_seat", "z"), *sides, force("head_seat", [0, 0, 8e3])])],
        [],
        mistake=("The preload is larger than the bolt can carry", "bolt.strength"),
    )
    whole = {"kind": "bolt", "name": "m10", "model": "detailed", "bodies": ["upper", "lower"], "preload_n": 2e4}
    save(
        kind,
        "mistake-cut-between-separate-parts",
        ("Put the cut of the bolt between two parts that do not share a mesh", "The preload would act on a surface that is not inside the bolt."),
        plates(),
        free,
        everywhere,
        [seat, whole],
        [static("load", [fixed("nut_seat", "z"), {"region": "head_seat", "condition": "free"}, *sides])],
        [],
        mistake=("The cut is not inside the bolt", "refusal"),
    )


if __name__ == "__main__":
    assemblies()
    smooth_contact()
    rough_contact()
    self_contact()
    bolts()
    sys.stdout.write("wrote the contact cases\n")
