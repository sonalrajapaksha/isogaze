import argparse
from copy import deepcopy
import json
from math import exp, log, pi, sin, sqrt, tan
from pathlib import Path
from subprocess import run
from time import monotonic

ROOT = Path(__file__).resolve().parents[1] / "fixtures/capabilities"
STEADY = "steady-conduction"
TRANSIENT = "transient-conduction"
STRESS = "thermal-stress"
THICKNESS = 0.08
WIDTH = 0.04
AREA = WIDTH * WIDTH
K = 40.0
RHO = 7850.0
HEAT = 490.0
YOUNG = 210e9
POISSON = 0.3
EXPANSION = 1.2e-5
COLD = 300.0
HOT = 380.0
DELTA = HOT - COLD
KNOWN = []
MISTAKES = []
FACE_NAMES = ["x_min", "x_max", "y_min", "y_max", "z_min", "z_max"]
KIND = {
    STEADY: ("linear-steady-heat-conduction", "heat-transfer-steady", "C3D20R"),
    TRANSIENT: ("linear-transient-heat-conduction", "heat-transfer-transient", "C3D20R"),
    STRESS: ("linear-isotropic-thermoelasticity", "steady-temperature-then-static", "C3D20R"),
}


def material(capability, conductivity=K, name="material"):
    record = {"name": name}
    record["thermal"] = {"conductivity_w_m_k": conductivity}
    if capability == TRANSIENT:
        record["density_kg_m3"] = RHO
        record["thermal"]["specific_heat_j_kg_k"] = HEAT
    if capability == STRESS:
        record["elastic"] = {"young_modulus_pa": YOUNG, "poisson_ratio": POISSON}
        record["expansion"] = {"coefficient_per_k": EXPANSION, "stress_free_temperature_k": COLD}
    record["origin"] = {"valid": {"temperature_k": [275, 450]}}
    return record


def mesh(divisions=8, faces=FACE_NAMES, layers=None, transverse=None):
    return {
        "version": 1,
        "block": {
            "origin_m": [0, 0, 0],
            "size_m": [THICKNESS, WIDTH, WIDTH],
            "divisions": [divisions, transverse or max(2, divisions // 2)],
            "layers": layers or [{"name": "solid", "divisions": transverse or max(2, divisions // 2)}],
            "element": "hexahedron20",
            "faces": {name: name for name in faces},
        },
    }


def boundary(face, kind, **values):
    return {"region": face, "condition": kind, **values}


def fixed(face, kelvin):
    return boundary(face, "temperature", temperature_k=kelvin)


def default_faces(conditions, free="adiabatic", faces=FACE_NAMES):
    selected = {condition.get("region") for condition in conditions}
    return conditions + [boundary(face, free) for face in faces if face not in selected]


def output(quantity, value, unit, tolerance=0.005, name="primary", **place):
    return (
        {
            "name": name,
            "quantity": quantity,
            "relative_accuracy": tolerance,
            "expected": {
                "value": value,
                "relative_tolerance": tolerance,
                "source": "Analytic solution in this case's README",
            },
            **place,
        },
        {
            "quantity": f"outputs/{name}/value",
            "unit": unit,
            "value": value,
            "relative_tolerance": tolerance,
            "source": "Analytic solution in this case's README",
            "set": "known",
        },
    )


def case(capability, intent, conditions, outputs, *, materials=None, bodies=None, duration=None, dt=None, mechanics=None):
    initial = {"initial_temperature_k": HOT} if duration else {}
    records = materials or [material(capability)]
    bodies = bodies or [{"name": "solid", "regions": ["solid"], "material": records[0]["name"], **initial}]
    if mechanics is None:
        analysis = "steady_heat" if not duration else "transient_heat"
        steps = [{"name": "heat", "analysis": analysis, "conditions": conditions}]
        if duration:
            steps[0].update(duration_s=duration, time_step_s=dt)
    else:
        steps = [{"name": "stress", "analysis": "static", "displacement": "small", "conditions": mechanics}]
        if conditions:
            steps[0]["after"] = "heat"
            steps.insert(0, {"name": "heat", "analysis": "steady_heat", "conditions": conditions})
    document = {
        "version": 3, "intent": intent, "materials": records,
        "bodies": bodies, "steps": steps, "outputs": [found for found, _ in outputs],
    }
    if len(bodies) > 1:
        document["interactions"] = [{"kind": "bonded", "bodies": [body["name"] for body in bodies]}]
    return document, [reference for _, reference in outputs]


def store(name, capability, document, references, recipe, mesh_input):
    destination = ROOT / capability / name
    destination.mkdir(exist_ok=True, parents=True)
    KNOWN.append(destination)
    equations, step_type, element_family = KIND[capability]
    write(destination / "geometry.json", {"kind": {"equations": equations, "step_type": step_type, "element_family": element_family}})
    write(destination / "case.json", document)
    write(destination / "reference.json", references)
    write(destination / "mesh.json", mesh_input)
    (destination / "README.md").write_text(
        f"# {name.replace('-', ' ').capitalize()}\n\n{recipe}\n\n"
        "The geometry and loads are synthetic. They may be reused under CC0-1.0. "
        "The tabulated tolerance was set before running this case.\n"
    )
    return destination


def write(path, value):
    path.write_text(json.dumps(value, indent=2) + "\n")


def steady():
    centre = [THICKNESS / 2, WIDTH / 2, WIDTH / 2]
    two_temperatures = default_faces([fixed("x_min", HOT), fixed("x_max", COLD)])
    cases = [
        ("linear-plane-wall", "Check the linear temperature field and heat rate in a plane wall.", two_temperatures,
         [output("temperature", (HOT + COLD) / 2, "K", point_m=centre),
          output("heat_flow", K * AREA * DELTA / THICKNESS, "W", name="hot_face_power", region="x_min")],
         "The two opposing faces are held at 380 K and 300 K. Fourier's law gives Q = k A ΔT / L. The mean of the face temperatures is the temperature at the midpoint."),
        ("specified-flux-wall", "Check the temperature rise from a uniform imposed heat flux.",
         default_faces([boundary("x_min", "heat_flux", heat_flux_w_m2=15000), fixed("x_max", COLD)]),
         [output("temperature", COLD + 15000 * THICKNESS / K, "K", region="x_min", statistic="mean")],
         "A heat flux of 15,000 W/m² enters the left face. The opposite face is held at 300 K. Integrating the one-dimensional steady heat equation gives the rise qL/k."),
        ("slab-with-bulk-heating", "Check centre temperature under uniform volumetric heating with isothermal faces.",
         default_faces([fixed("x_min", COLD), fixed("x_max", COLD), {"body": "solid", "condition": "heat_source", "heat_source_w_m3": 2e5}]),
         [output("temperature", COLD + 2e5 * THICKNESS**2 / (8 * K), "K", point_m=centre)],
         "A uniformly generating slab has equal prescribed face temperatures. The quadratic particular solution gives its maximum rise q'''L²/(8k) at the centre."),
        ("wall-with-film", "Check the thermal resistance of conduction in series with a surface film.",
         default_faces([fixed("x_min", HOT), boundary("x_max", "convection", ambient_temperature_k=COLD, film_coefficient_w_m2_k=500)]),
         [output("heat_flow", AREA * DELTA / (THICKNESS / K + 1 / 500), "W", region="x_min")],
         "The hot face has a prescribed temperature and the cold face loses heat through a film. Series conduction and film resistance give Q = A ΔT/(L/k + 1/h)."),
    ]
    for name, intent, conditions, outputs, recipe in cases:
        document, references = case(STEADY, intent, conditions, outputs)
        store(name, STEADY, document, references, recipe, mesh())

    faces = ["inner", "outer", "start_angle", "end_angle", "top", "bottom"]
    conditions = default_faces([fixed("inner", HOT), fixed("outer", COLD)], faces=faces)
    length, inner, outer = 0.05, 0.02, 0.05
    power = (pi / 2) * length * K * DELTA / log(outer / inner)
    document, references = case(STEADY, "Check radial conduction with an insulated quarter cylinder.", conditions,
                                [output("heat_flow", power, "W", tolerance=0.02, region="inner")])
    def sector(n):
        return {"version": 1, "cylinder_sector": {
            "inner_radius_m": inner, "outer_radius_m": outer, "angle_deg": 90, "length_m": length,
            "divisions": [n, 2 * n], "layers": [{"name": "solid", "divisions": n}],
            "element": "hexahedron20", "faces": {face: face for face in faces},
        }}
    destination = store("radial-quarter-wall", STEADY, document, references,
                        "The radial steady temperature is linear in ln(r). The heat rate is θLkΔT/ln(rout/rin), where θ = π/2. The cut planes and ends are insulated.", sector(8))
    study(destination, references[0]["quantity"], 2.0, [(2, sector(2)), (4, sector(4)), (8, sector(8))])


def step_temperature(x_over_l, time_s, length):
    alpha = K / (RHO * HEAT)
    return COLD + DELTA * sum(
        4 * sin(i * pi * x_over_l) * exp(-alpha * (i * pi / length)**2 * time_s) / (i * pi)
        for i in range(1, 201, 2)
    )


def cooled_film_centre(time_s, h):
    alpha = K / (RHO * HEAT)
    half = THICKNESS / 2
    biot = h * half / K
    total = 0.0
    for i in range(16):
        low, high = i * pi, i * pi + pi / 2 - 1e-9
        for _ in range(55):
            mid = (low + high) / 2
            if mid * tan(mid) < biot:
                low = mid
            else:
                high = mid
        eigenvalue = (low + high) / 2
        coefficient = 4 * sin(eigenvalue) / (2 * eigenvalue + sin(2 * eigenvalue))
        total += coefficient * exp(-alpha * (eigenvalue / half)**2 * time_s)
    return COLD + DELTA * total


def transient():
    time_s = 30.0
    rate = 250000.0
    centre = [THICKNESS / 2, WIDTH / 2, WIDTH / 2]
    warming = {"body": "solid", "condition": "heat_source", "heat_source_w_m3": rate}
    film = 300.0
    cool = boundary("x_min", "convection", ambient_temperature_k=COLD, film_coefficient_w_m2_k=film)
    specs = [
        ("adiabatic-source-step", default_faces([warming]), HOT + rate * time_s / (RHO * HEAT), centre,
         "An insulated solid with a uniform source remains isothermal. Integrating ρc dT/dt = q''' gives the final temperature."),
        ("adiabatic-source-ramp", default_faces([{**warming, "history": [{"time_s": 0, "factor": 0}, {"time_s": time_s, "factor": 1}]}]),
         HOT + rate * time_s / (2 * RHO * HEAT), centre,
         "The uniform source ramps linearly from zero. The exact temperature rise is the integrated source energy divided by the volumetric heat capacity."),
        ("cold-faces-step", default_faces([fixed("x_min", COLD), fixed("x_max", COLD)]),
         step_temperature(0.5, time_s, THICKNESS), centre,
         "Uniform initial temperature and the zero-rise boundary at both faces give an odd sine series. The reference sums the first 100 odd modes at the midpoint."),
        ("asymmetric-fixed-faces", default_faces([fixed("x_min", COLD), fixed("x_max", 320.0)]),
         310.0 + (HOT - 310.0) * (step_temperature(0.5, time_s, THICKNESS) - COLD) / DELTA, centre,
         "The two prescribed face temperatures differ. The antisymmetric part of the solution cancels at mid-thickness. The remaining symmetric part is the cooled slab solution with the mean face temperature 310 K."),
        ("one-cold-face-and-insulated-end", default_faces([fixed("x_min", COLD)]),
         step_temperature(0.5, time_s, 2 * THICKNESS), [THICKNESS, WIDTH / 2, WIDTH / 2],
         "By reflection at the insulated face, this is half of a symmetric slab of twice the thickness. The reflected midpoint temperature is given by the odd sine series."),
        ("slab-with-two-films", default_faces([cool, {**cool, "region": "x_max"}]),
         cooled_film_centre(time_s, film), centre,
         "Each face cools through a film. The even cosine eigenfunctions have roots satisfying μ tan μ = hL/(2k). The reference sums the first sixteen roots."),
    ]
    for name, conditions, value, point, recipe in specs:
        outputs = [output("temperature", value, "K", tolerance=0.01, point_m=point, time_s=time_s)]
        document, references = case(TRANSIENT, "Check the final temperature of a transient slab.", conditions, outputs, duration=time_s, dt=0.25)
        destination = store(name, TRANSIENT, document, references, recipe, mesh(12, transverse=2))
        if name == "cold-faces-step":
            study(destination, references[0]["quantity"], 2.0,
                  [(3, mesh(3, transverse=2)), (6, mesh(6, transverse=2)), (12, mesh(12, transverse=2))],
                  against="differences")
            with (destination / "README.md").open("a") as stream:
                stream.write("\nThe spatial study compares successive mesh solutions at the same fixed time step. "
                             "Holding that step fixed separates spatial convergence from the time-discretisation error "
                             "observed against the continuous reference. The exact reference and its tolerance are unchanged.\n")
            for step, filename in [(1, "case-dt-coarse.json"), (0.5, "case-dt-medium.json")]:
                edited = deepcopy(document)
                edited["steps"][0]["time_step_s"] = step
                write(destination / filename, edited)
            write(destination / "time-study.json", {"quantity": references[0]["quantity"], "against": "reference",
                "expected_order": 1.0, "order_tolerance": 0.5, "cases": [
                {"case": "case-dt-coarse.json", "time_step_s": 1},
                {"case": "case-dt-medium.json", "time_step_s": 0.5},
                {"case": "case.json", "time_step_s": 0.25},
            ]})


def stress():
    xyz = [boundary("x_min", "fixed", axes=["x"]), boundary("y_min", "fixed", axes=["y"]), boundary("z_min", "fixed", axes=["z"])]
    end_x = boundary("x_max", "fixed", axes=["x"])
    end_y = boundary("y_max", "fixed", axes=["y"])
    end_z = boundary("z_max", "fixed", axes=["z"])
    centre = [THICKNESS/2, WIDTH/2, WIDTH/2]
    axial = -YOUNG * EXPANSION * DELTA
    specs = [
        ("free-expansion-block", [], xyz,
         output("displacement", EXPANSION * DELTA * THICKNESS, "m", region="x_max", statistic="mean", component="x"),
         "The three rolled reference planes remove rigid motion. A free block under uniform heating extends by αΔTL."),
        ("uni-axially-held-expansion", [], xyz + [end_x],
         output("stress", axial, "Pa", point_m=centre, component="xx"),
         "The displacement along x is suppressed, and the other two axes are free to expand. The thermoelastic law gives σxx = −EαΔT."),
        ("bi-axially-held-expansion", [], xyz + [end_x, end_y],
         output("stress", axial / (1 - POISSON), "Pa", point_m=centre, component="xx"),
         "Displacement along x and y is suppressed. Plane stress on the free z faces gives σxx = σyy = −EαΔT/(1−ν)."),
        ("three-axis-thermal-restraints", [], xyz + [end_x, end_y, end_z],
         output("stress", axial / (1 - 2 * POISSON), "Pa", point_m=centre, component="xx"),
         "Normal displacement vanishes on each pair of opposing faces. Isotropic linear elasticity gives the three equal normal stresses −EαΔT/(1−2ν)."),
        ("uni-axially-held-cooling", [], xyz + [end_x],
         output("stress", YOUNG * EXPANSION * 20, "Pa", point_m=centre, component="xx"),
         "The constrained axis cannot shorten as temperature decreases by 20 K. The exact axial stress is tensile with magnitude Eα×20 K."),
    ]
    for name, _, mechanics, ref, recipe in specs:
        prescribed = 280.0 if name.endswith("cooling") else HOT
        heat = [fixed(face, prescribed) for face in FACE_NAMES]
        document, references = case(STRESS, "Check the stress or expansion from a uniform temperature change.", heat,
                                    [ref], mechanics=default_faces(mechanics, free="free"))
        store(name, STRESS, document, references, recipe, mesh())

    faces = ["inner", "outer", "start_angle", "end_angle", "top", "bottom"]
    heat = default_faces([fixed("inner", HOT), fixed("outer", COLD)], faces=faces)
    mechanics = default_faces([
        boundary("start_angle", "fixed", axes=["y"]),
        boundary("end_angle", "fixed", axes=["x"]),
        boundary("top", "fixed", axes=["z"]),
        boundary("bottom", "fixed", axes=["z"]),
    ], free="free", faces=faces)
    inner, outer, length = 0.02, 0.05, 0.05
    radius = (inner + outer) / 2
    gradient = YOUNG * EXPANSION * DELTA / (2 * (1 - POISSON) * log(outer / inner))
    coefficient = gradient * log(outer / inner) / (1 / inner**2 - 1 / outer**2)
    sigma_r = gradient * log(radius / outer) + coefficient * (1 / radius**2 - 1 / outer**2)
    sigma_theta = sigma_r + gradient - 2 * coefficient / radius**2
    point = [radius / sqrt(2), radius / sqrt(2), length / 2]
    reference = output("stress", (sigma_r + sigma_theta) / 2, "Pa", 0.04,
                       point_m=point, component="xx")
    document, references = case(STRESS, "Check plane strain thermal stress from radial conduction.", heat,
                                [reference], mechanics=mechanics)
    def sector(n):
        return {"version": 1, "cylinder_sector": {
            "inner_radius_m": inner, "outer_radius_m": outer, "angle_deg": 90, "length_m": length,
            "divisions": [n, 2 * n], "layers": [{"name": "solid", "divisions": n}],
            "element": "hexahedron20", "faces": {face: face for face in faces},
        }}
    destination = store("radial-quarter-thermal-stress", STRESS, document, references,
                        "In plane strain the logarithmic radial temperature leads to σr = A + B/r² + G ln(r), with both radial faces traction free. Equilibrium gives σθ = σr + r dσr/dr. At 45 degrees, σxx is the mean of σr and σθ.", sector(8))
    study(destination, references[0]["quantity"], 2.0, [(2, sector(2)), (4, sector(4)), (8, sector(8))])


def study(destination, quantity, order, meshes, against="reference"):
    entries = []
    for (name, (n, generated)) in zip(["mesh-coarse.json", "mesh-medium.json", "mesh.json"], meshes):
        write(destination / name, generated)
        entries.append({"mesh": name, "size": 1 / n})
    write(destination / "mesh-study.json", {
        "quantity": quantity,
        "against": against,
        "expected_order": order,
        "order_tolerance": 0.5,
        "meshes": entries,
    })


def seed(capability, baseline, suffix, change, reason, check):
    source = ROOT / capability / baseline
    wrong = source.parent / f"mistake-{suffix}"
    wrong.mkdir(exist_ok=True)
    MISTAKES.append(wrong)
    document = json.loads((source / "case.json").read_text())
    change(document)
    (wrong / "mesh.json").write_bytes((source / "mesh.json").read_bytes())
    write(wrong / "case.json", document)
    write(wrong / "mistake.json", {"mistake": reason, "flagged_by": check})
    (wrong / "README.md").write_text(f"# Seeded mistake\n\n{reason}\n")


def mistakes():
    seed(STEADY, "linear-plane-wall", "conductivity-units", lambda case: case["materials"][0]["thermal"].update(conductivity_w_m_k=K / 10),
         "Conductivity was divided by ten while converting units.", "analysis.expected-values")
    seed(STEADY, "specified-flux-wall", "negative-heat-flux", lambda case: case["steps"][0]["conditions"][0].update(heat_flux_w_m2=-15000),
         "The prescribed heat flux was reversed.", "analysis.expected-values")
    seed(STEADY, "linear-plane-wall", "no-sink", lambda case: case["steps"][0].update(conditions=default_faces([])),
         "Both temperature constraints were omitted from a steady solve.", "refusal")
    seed(TRANSIENT, "adiabatic-source-step", "heat-capacity-units", lambda case: case["materials"][0]["thermal"].update(specific_heat_j_kg_k=HEAT / 10),
         "Specific heat was divided by ten.", "analysis.expected-values")
    seed(TRANSIENT, "cold-faces-step", "initial-temperature", lambda case: case["bodies"][0].update(initial_temperature_k=310),
         "The initially warm solid was initialised only ten kelvin above the sink.", "analysis.expected-values")
    seed(TRANSIENT, "adiabatic-source-step", "missing-density", lambda case: case["materials"][0].pop("density_kg_m3"),
         "The material has no mass density, leaving its heat capacity undefined.", "refusal")
    seed(STRESS, "uni-axially-held-expansion", "expansion-units", lambda case: case["materials"][0]["expansion"].update(coefficient_per_k=EXPANSION / 10),
         "The thermal expansion coefficient was divided by ten.", "analysis.expected-values")
    seed(STRESS, "uni-axially-held-expansion", "thermal-sign", lambda case: [load.update(temperature_k=280) for load in case["steps"][0]["conditions"] if load["condition"] == "temperature"],
         "The material was cooled instead of heated, reversing the sign of stress.", "analysis.expected-values")
    seed(STRESS, "uni-axially-held-expansion", "missing-supports", lambda case: case["steps"][1].update(conditions=default_faces([], free="free")),
         "Every support was removed and the body has unconstrained rigid motion.", "refusal")


def measure(binary, folder, case_name="case.json", mesh_name="mesh.json"):
    started = monotonic()
    process = run(
        [str(binary), "solve", str(folder / case_name), "--mesh", str(folder / mesh_name),
         "--cores", "2", "--memory-bytes", "268435456", "--disk-bytes", "134217728", "--wall-time", "30"],
        timeout=65, text=True, capture_output=True,
    )
    try:
        result = json.loads(process.stdout)
    except ValueError:
        result = {}
    return {
        "status": process.returncode,
        "elapsed_ms": round((monotonic() - started) * 1000),
        "stderr": process.stderr,
        "result": result,
    }


def quantity(result, path):
    for field in path.split("/"):
        result = result[field]
    return result


def compare(result, references):
    return [
        {
            "quantity": item["quantity"],
            "reference": item["value"],
            "observed": quantity(result, item["quantity"]),
            "pass": abs(quantity(result, item["quantity"]) - item["value"]) <= abs(item["value"]) * item["relative_tolerance"],
        }
        for item in references
    ]


def study_fit(samples, spec, references, size_field):
    reference = next(item["value"] for item in references if item["quantity"] == spec["quantity"])
    if any("evidence" not in sample["result"] for sample in samples):
        return {"pass": False, "reason": "at least one solve has no evidence"}
    sizes = [sample["request"][size_field] for sample in samples]
    if spec["against"] == "differences":
        values = [quantity(sample["result"]["evidence"], spec["quantity"]) for sample in samples]
        differences = [abs(first - second) for first, second in zip(values, values[1:])]
        if len(differences) != 2 or min(differences) <= 0:
            return {"pass": False, "differences": differences, "reason": "the spatial convergence slope is undefined"}
        order = log(differences[0] / differences[1]) / log(sizes[0] / sizes[1])
        return {"pass": order >= spec["expected_order"] - spec["order_tolerance"],
                "differences": differences, "estimated_order": order, "expected_order": spec["expected_order"]}
    errors = [
        abs(quantity(sample["result"]["evidence"], spec["quantity"]) - reference)
        for sample in samples
    ]
    if not all(error > 0 for error in errors):
        return {"pass": False, "errors": errors, "reason": "an exact printed value prevents measuring the order"}
    logs_h = [log(size) for size in sizes]
    logs_e = [log(error) for error in errors]
    mean_h = sum(logs_h) / len(logs_h)
    mean_e = sum(logs_e) / len(logs_e)
    order = sum((x - mean_h) * (y - mean_e) for x, y in zip(logs_h, logs_e)) / sum((x - mean_h)**2 for x in logs_h)
    decreasing = all(first > second for first, second in zip(errors, errors[1:]))
    return {
        "pass": decreasing and order >= spec["expected_order"] - spec["order_tolerance"],
        "errors": errors,
        "estimated_order": order,
        "expected_order": spec["expected_order"],
    }


def measurements(binary, target):
    records = {}
    for folder in KNOWN:
        record = measure(binary, folder)
        references = json.loads((folder / "reference.json").read_text())
        if "evidence" in record["result"]:
            record["references"] = compare(record["result"]["evidence"], references)
        for kind in ["mesh", "time"]:
            study_path = folder / f"{kind}-study.json"
            if not study_path.is_file():
                continue
            study_spec = json.loads(study_path.read_text())
            samples = [
                {"request": request, **measure(binary, folder, request.get("case", "case.json"), request.get("mesh", "mesh.json"))}
                for request in study_spec.get("meshes", study_spec.get("cases", []))
            ]
            record[f"{kind}_study"] = {
                "samples": samples,
                "fit": study_fit(samples, study_spec, references, "size" if kind == "mesh" else "time_step_s"),
            }
        records[str(folder.relative_to(ROOT))] = record
        write(target, records)
    for folder in MISTAKES:
        record = measure(binary, folder)
        expected = json.loads((folder / "mistake.json").read_text())["flagged_by"]
        if expected == "refusal":
            flagged = (
                record["status"] == 2
                and "isogaze: invalid case:" in record["stderr"]
                and not record["result"]
            )
        else:
            report = record["result"].get("verification_report", {})
            flagged = any(check["id"] == expected and check["verdict"] == "fail" for check in report.get("checks", []))
        records[str(folder.relative_to(ROOT))] = {**record, "flagged": flagged}
        write(target, records)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--measurements", type=Path)
    arguments = parser.parse_args()
    if bool(arguments.binary) != bool(arguments.measurements):
        parser.error("--binary and --measurements are used together")
    steady()
    transient()
    stress()
    mistakes()
    if arguments.binary:
        measurements(arguments.binary.resolve(strict=True), arguments.measurements)
