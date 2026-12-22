import argparse
import copy
import hashlib
import json
import math
import subprocess
import tempfile
from pathlib import Path


def field(quantity, association, unit, values):
    return {
        "quantity": quantity,
        "association": association,
        "unit": unit,
        "components": len(values),
        "values": values,
    }


def patch(name, pressure, velocity, flux):
    return {
        "patch": {"name": name, "conditions": {"p": pressure, "U": velocity}},
        "outward_mass_flow_kg_s": flux,
    }


def nodal_force(node_id, x, z_force):
    return {"node_id": node_id, "position_m": [x, 0, 0], "force_n": [0, 0, z_force]}


def clean_cfd():
    flow = math.pi / 8.0
    patches = [
        patch("inlet", "fixedValue", "zeroGradient", -flow),
        patch("outlet", "fixedValue", "zeroGradient", flow),
        patch("wall", "zeroGradient", "noSlip", 0),
    ]
    return {
        "kind": "simple-foam-laminar-duct",
        "residual_history": {"p": [0.01, 1e-7], "Ux": [0.01, 1e-8]},
        "monitor_history": {"volume_flow": [flow * 0.9999, flow, flow]},
        "mesh": {
            "minimum_volume_m3": 0.001,
            "maximum_non_orthogonality_deg": 10,
            "maximum_skewness": 0.2,
            "maximum_aspect_ratio": 3,
        },
        "patch_fluxes": patches,
        "expected_patches": [entry["patch"] for entry in patches],
        "fields": [field("absolute-pressure", "cell", "Pa", [101325])],
        "reference": {"measured": flow, "expected": flow},
    }


def clean_fea():
    deflection = -1.0 / 3.0
    return {
        "kind": "calculix-linear-cantilever",
        "solver": {"converged": True},
        "equilibrium_residual": {
            "norm_n": 0.0001,
            "maximum_n": 0.0001,
            "output_rounding_norm_n": 0.00001,
            "free_degrees_of_freedom": 12,
        },
        "mesh": {
            "minimum_scaled_jacobian": 0.95,
            "maximum_aspect_ratio": 2,
            "maximum_distortion": 0.05,
        },
        "reactions": [nodal_force(1, 0, 1)],
        "applied_loads": [nodal_force(2, 1, -1)],
        "load_regions": [{"name": "tip", "node_count": 1}],
        "constraint_regions": [{"name": "root", "node_count": 4}],
        "rigid_body_modes_constrained": True,
        "beam_length_m": 1,
        "fields": [
            field("displacement", "point", "m", [0, 0, deflection * 0.01]),
            field("stress", "point", "Pa", [20, 10, 5, 0, 0, 0]),
        ],
        "reference": {"measured": deflection * 0.01, "expected": deflection * 0.01},
    }


def cases(clean, defects):
    yield {"id": "clean", "inputs": clean, "check": None}
    for name, check, path, replacement in defects:
        inputs = copy.deepcopy(clean)
        target = inputs
        for key in path[:-1]:
            target = target[key]
        if replacement == "remove":
            del target[path[-1]]
        else:
            target[path[-1]] = replacement
        yield {"id": name, "inputs": inputs, "check": check}


def corpus():
    cfd = cases(clean_cfd(), [
        ("unconverged-residual", "cfd.residuals", ["residual_history", "p", -1], 0.02),
        ("negative-cell-volume", "cfd.mesh-quality", ["mesh", "minimum_volume_m3"], -0.001),
        ("mass-imbalance", "cfd.mass-balance", ["patch_fluxes", 1, "outward_mass_flow_kg_s"], 0.3),
        ("missing-patch", "cfd.boundary-consistency", ["patch_fluxes", 2], "remove"),
        ("negative-absolute-pressure", "cfd.physical-bounds", ["fields", 0, "values", 0], -5),
        ("reference-flow-mismatch", "cfd.reference-comparison", ["reference", "measured"], 0.4),
    ])
    fea = cases(clean_fea(), [
        ("unconverged-solver", "fea.convergence", ["solver", "converged"], False),
        ("zero-scaled-jacobian", "fea.mesh-quality", ["mesh", "minimum_scaled_jacobian"], 0),
        ("unbalanced-load", "fea.force-balance", ["reactions", 0, "force_n", 2], 0.8),
        ("empty-load-region", "fea.boundary-consistency", ["load_regions", 0, "node_count"], 0),
        ("large-displacement", "fea.physical-bounds", ["fields", 0, "values", 2], -0.4),
        ("reference-deflection-mismatch", "fea.reference-comparison", ["reference", "measured"], 1 / 300),
    ])
    return [*cfd, *fea]


CALCULIX_IMAGE = (
    "ale10tech/calculix-core@sha256:"
    "cb7a2dfb40482a322f6ebc38750a2e03c9487933149c7385de0efdda86eef370"
)
REAL_REFERENCE_TOLERANCE = {"absolute": 1e-10, "relative": 0.05}


def calculix_deck():
    lines = ["*NODE"]
    corners = [(-0.05, -0.05), (0.05, -0.05), (0.05, 0.05), (-0.05, 0.05)]
    for station in range(21):
        for corner, (y, z) in enumerate(corners):
            lines.append(f"{station * 4 + corner + 1},{station / 20},{y},{z}")
    lines.append("*ELEMENT,TYPE=C3D8I,ELSET=BEAM")
    for element in range(20):
        base = element * 4 + 1
        nodes = [base + offset for offset in [0, 4, 5, 1, 3, 7, 6, 2]]
        lines.append(",".join(map(str, [element + 1, *nodes])))
    lines.extend([
        "*NSET,NSET=ROOT", "1,2,3,4", "*NSET,NSET=TIP", "81,82,83,84",
        "*MATERIAL,NAME=BEAMMAT", "*ELASTIC", "2e11,0.3",
        "*SOLID SECTION,ELSET=BEAM,MATERIAL=BEAMMAT", "*BOUNDARY", "ROOT,1,3",
        "*STEP", "*STATIC", "*CLOAD", "TIP,3,-25", "*NODE PRINT,NSET=TIP", "U",
        "*END STEP",
    ])
    return ("\n".join(lines) + "\n").encode()


def capture_calculix(deck):
    with tempfile.TemporaryDirectory(prefix="isogaze-phase06-") as work:
        work = Path(work).resolve()
        (work / "beam.inp").write_bytes(deck)
        subprocess.run([
            "docker", "run", "--rm", "--network", "none", "--platform", "linux/amd64",
            "--mount", f"type=bind,source={work},target=/work", "--workdir", "/work",
            CALCULIX_IMAGE, "ccx", "-i", "beam",
        ], check=True)
        return (work / "beam.dat").read_bytes()


def calculix_reference(output):
    rows = []
    for line in output.decode().splitlines():
        columns = line.split()
        if len(columns) == 4 and columns[0] in {"81", "82", "83", "84"}:
            rows.append(float(columns[3]))
    if len(rows) != 4:
        raise ValueError("Expected one displacement record for each of four tip nodes")
    inertia = 0.1 * 0.1 ** 3 / 12
    expected = -100 / (3 * 2e11 * inertia)
    return {
        "reference": {"expected": expected, "measured": math.fsum(rows) / len(rows)},
        "tolerance": REAL_REFERENCE_TOLERANCE,
        "image": CALCULIX_IMAGE,
    }


def main():
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--capture-calculix", action="store_true")
    args = parser.parse_args()
    directory = Path(__file__).resolve().parents[1] / "fixtures" / "phase-06"
    path = directory / "verification.jsonl"
    data = "".join(json.dumps(case, sort_keys=True, allow_nan=False) + "\n" for case in corpus()).encode()
    deck = calculix_deck()
    captured = directory / "calculix-tip.dat"
    if args.capture_calculix:
        directory.mkdir(parents=True, exist_ok=True)
        captured.write_bytes(capture_calculix(deck))
    output = captured.read_bytes()
    record = json.dumps(calculix_reference(output), sort_keys=True, indent=2).encode() + b"\n"
    artifacts = [
        (path, data),
        (directory / "calculix-beam.inp", deck),
        (captured, output),
        (directory / "calculix-reference.json", record),
    ]
    checksum = "".join(f"{hashlib.sha256(data).hexdigest()}  {path.name}\n"
                       for path, data in artifacts).encode()
    artifacts.append((directory / "SHA256SUMS", checksum))
    if args.check:
        if any(not path.exists() or path.read_bytes() != data for path, data in artifacts):
            parser.exit(1, "Phase 06 corpus differs from generated fixtures.\n")
    else:
        directory.mkdir(parents=True, exist_ok=True)
        for path, data in artifacts:
            path.write_bytes(data)


if __name__ == "__main__":
    main()
