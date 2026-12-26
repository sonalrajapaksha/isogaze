#!/usr/bin/env python3
import argparse
import json
import math
import os
import platform
import re
import subprocess
import sys
import uuid
from dataclasses import asdict, dataclass
from pathlib import Path

IMAGE = "opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483"
SPEED_M_S = 1.0
PLATE_M = 1.0
UPSTREAM_M = 0.5
HEIGHT_M = 0.5
DEPTH_M = 0.01
REYNOLDS_LENGTH = 20_000.0
VISCOSITY_M2_S = SPEED_M_S * PLATE_M / REYNOLDS_LENGTH
PLATE_CELLS, UPSTREAM_CELLS, HEIGHT_CELLS = 100, 40, 80
STREAMWISE_GROWTH = 20
WALL_GROWTH = 100
STATIONS = (0.25, 0.5, 0.75)
RESIDUAL_LIMIT = 1e-5
SOLVED_FIELDS = ("Ux", "Uy", "p")
SETTINGS_FILE, LOG_FILE, REPORT_FILE = "settings.json", "solver.log", "report.json"
WRONG_VERSION, TIMED_OUT = 78, 124
STOP_MARGIN_S = 30

SCRIPT = """
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
test "${WM_PROJECT_VERSION#v}" = 2412 || exit 78
blockMesh
checkMesh -constant
simpleFoam
"""

BLOCK_MESH = """
scale 1;
vertices
(
    (-{upstream} 0 0) (0 0 0) ({plate} 0 0) (-{upstream} {height} 0) (0 {height} 0) ({plate} {height} 0)
    (-{upstream} 0 {depth}) (0 0 {depth}) ({plate} 0 {depth}) (-{upstream} {height} {depth}) (0 {height} {depth}) ({plate} {height} {depth})
);
blocks
(
    hex (0 1 4 3 6 7 10 9) ({upstream_cells} {height_cells} 1) simpleGrading ({upstream_growth} {wall_growth} 1)
    hex (1 2 5 4 7 8 11 10) ({plate_cells} {height_cells} 1) simpleGrading ({plate_growth} {wall_growth} 1)
);
edges ();
boundary
(
    inlet {{ type patch; faces ((0 6 9 3)); }}
    outlet {{ type patch; faces ((2 5 11 8)); }}
    top {{ type patch; faces ((3 9 10 4) (4 10 11 5)); }}
    upstream {{ type symmetryPlane; faces ((0 1 7 6)); }}
    plate {{ type wall; faces ((1 2 8 7)); }}
    sides {{ type empty; faces ((0 3 4 1) (1 4 5 2) (6 7 10 9) (7 8 11 10)); }}
);
mergePatchPairs ();
"""

VELOCITY = """
dimensions [0 1 -1 0 0 0 0];
internalField uniform ({speed} 0 0);
boundaryField
{{
    inlet {{ type fixedValue; value uniform ({speed} 0 0); }}
    outlet {{ type zeroGradient; }}
    top {{ type inletOutlet; inletValue uniform ({speed} 0 0); value uniform ({speed} 0 0); }}
    upstream {{ type symmetryPlane; }}
    plate {{ type noSlip; }}
    sides {{ type empty; }}
}}
"""

PRESSURE = """
dimensions [0 2 -2 0 0 0 0];
internalField uniform 0;
boundaryField
{
    inlet { type zeroGradient; }
    outlet { type fixedValue; value uniform 0; }
    top { type fixedValue; value uniform 0; }
    upstream { type symmetryPlane; }
    plate { type zeroGradient; }
    sides { type empty; }
}
"""

CONTROL = """
application simpleFoam;
startFrom startTime;
startTime 0;
stopAt endTime;
endTime {iterations};
deltaT 1;
writeControl timeStep;
writeInterval {iterations};
writeFormat ascii;
writePrecision 10;
runTimeModifiable false;
functions
{{
    wallShear
    {{
        type wallShearStress;
        libs (fieldFunctionObjects);
        patches (plate);
        executeControl writeTime;
        writeControl writeTime;
    }}
    plateShear
    {{
        type surfaces;
        libs (sampling);
        writeControl writeTime;
        fields (wallShearStress);
        surfaceFormat raw;
        formatOptions {{ raw {{ precision 10; }} }}
        surfaces {{ plate {{ type patch; patches (plate); interpolate false; }} }}
    }}
}}
"""

SCHEMES = """
ddtSchemes { default steadyState; }
gradSchemes { default Gauss linear; }
divSchemes
{
    default none;
    div(phi,U) bounded Gauss linearUpwind grad(U);
    div((nuEff*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes { default Gauss linear corrected; }
interpolationSchemes { default linear; }
snGradSchemes { default corrected; }
"""

SOLUTION = """
solvers
{
    p { solver GAMG; smoother DICGaussSeidel; tolerance 1e-10; relTol 0.01; }
    U { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-11; relTol 0.01; }
}
SIMPLE { nNonOrthogonalCorrectors 0; consistent yes; }
relaxationFactors { equations { U 0.9; } }
"""


class PlateError(Exception):
    pass


@dataclass(frozen=True)
class Settings:
    refinement: int = 1
    iterations: int = 3000
    image: str = IMAGE


@dataclass(frozen=True)
class FlatPlateBenchmark:
    expected_local_cf: float
    relative_error: float
    passed: bool


def verify_flat_plate(reynolds_x, measured_local_cf, relative_tolerance):
    if (
        not all(map(math.isfinite, (reynolds_x, measured_local_cf, relative_tolerance)))
        or reynolds_x <= 0
        or measured_local_cf < 0
        or not 0 <= relative_tolerance < 1
    ):
        return None
    expected = 0.664 / math.sqrt(reynolds_x)
    error = abs(measured_local_cf - expected) / expected
    return FlatPlateBenchmark(expected, error, error <= relative_tolerance)


def write_dictionary(case, file, kind, body):
    path = case / file
    path.parent.mkdir(exist_ok=True)
    path.write_text(f"FoamFile {{ version 2.0; format ascii; class {kind}; object {path.name}; }}\n{body.strip()}\n")


def write_case(case, settings):
    case.mkdir(parents=True)
    scale = settings.refinement
    mesh = BLOCK_MESH.format(
        upstream=UPSTREAM_M,
        plate=PLATE_M,
        height=HEIGHT_M,
        depth=DEPTH_M,
        upstream_cells=UPSTREAM_CELLS * scale,
        plate_cells=PLATE_CELLS * scale,
        height_cells=HEIGHT_CELLS * scale,
        upstream_growth=1 / STREAMWISE_GROWTH,
        plate_growth=STREAMWISE_GROWTH,
        wall_growth=WALL_GROWTH,
    )
    transport = f"transportModel Newtonian;\nnu [0 2 -1 0 0 0 0] {VISCOSITY_M2_S:e};"
    write_dictionary(case, "0/U", "volVectorField", VELOCITY.format(speed=SPEED_M_S))
    write_dictionary(case, "0/p", "volScalarField", PRESSURE)
    write_dictionary(case, "constant/transportProperties", "dictionary", transport)
    write_dictionary(case, "constant/turbulenceProperties", "dictionary", "simulationType laminar;")
    write_dictionary(case, "system/blockMeshDict", "dictionary", mesh)
    write_dictionary(case, "system/controlDict", "dictionary", CONTROL.format(iterations=settings.iterations))
    write_dictionary(case, "system/fvSchemes", "dictionary", SCHEMES)
    write_dictionary(case, "system/fvSolution", "dictionary", SOLUTION)
    (case / SETTINGS_FILE).write_text(json.dumps(asdict(settings), indent=2) + "\n")


def container_command(case, name, image, wall_s):
    architecture = "arm64" if platform.machine().lower() in ("arm64", "aarch64") else "amd64"
    return [
        "docker", "run", "--rm", "--pull=never", "--name", name,
        "--platform", f"linux/{architecture}", "--init", "--network=none", "--read-only",
        "--cap-drop=ALL", "--security-opt=no-new-privileges", "--pids-limit=64",
        "--cpus=1", "--memory=1g", "--memory-swap=1g",
        "--user", f"{os.getuid()}:{os.getgid()}", "--workdir=/work",
        "--env=HOME=/tmp", "--env=LC_ALL=C",
        "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m",
        "--mount", f"type=bind,source={case.resolve()},target=/work",
        "--entrypoint=/bin/bash", image,
        "-c", 'exec timeout --kill-after=1s "$1" /bin/bash -ec "$2"', "isogaze", f"{wall_s}s", SCRIPT,
    ]


def solve(case, settings, wall_s):
    name = f"isogaze-flat-plate-{uuid.uuid4().hex}"
    log_path = case / LOG_FILE
    try:
        with log_path.open("w") as log:
            code = subprocess.run(
                container_command(case, name, settings.image, wall_s),
                stdout=log,
                stderr=subprocess.STDOUT,
                timeout=wall_s + STOP_MARGIN_S,
            ).returncode
    except FileNotFoundError as error:
        raise PlateError("the Docker CLI was not found on PATH") from error
    except BaseException as error:
        subprocess.run(["docker", "rm", "--force", name], capture_output=True)
        if isinstance(error, subprocess.TimeoutExpired):
            raise PlateError(f"the solve did not stop within {wall_s} s") from error
        raise
    if code == WRONG_VERSION:
        raise PlateError("the image does not contain OpenFOAM 2412")
    if code == TIMED_OUT:
        raise PlateError(f"the solve needs more than {wall_s} s")
    if code:
        tail = "\n".join(log_path.read_text(errors="replace").splitlines()[-20:])
        raise PlateError(f"the solver container exited with {code}:\n{tail}")


def read_residuals(log, iterations):
    *_, last = re.split(r"^Time = ", log, flags=re.MULTILINE)
    lines = last.splitlines()
    if lines[:1] != [str(iterations)] or "End" not in lines:
        raise PlateError(f"the log does not show all {iterations} iterations and a normal end")
    if not re.search(r"^Mesh OK\.$", log, re.MULTILINE):
        raise PlateError("checkMesh did not accept the mesh")
    final = dict(re.findall(r"Solving for (\w+), Initial residual = ([^\s,]+)", last))
    missing = [field for field in SOLVED_FIELDS if field not in final]
    if missing:
        raise PlateError(f"the log has no residual for {', '.join(missing)}")
    return {field: float(final[field]) for field in SOLVED_FIELDS}


def read_local_friction(case, settings):
    path = case / f"postProcessing/plateShear/{settings.iterations}/wallShearStress_plate.raw"
    rows = [
        [float(value) for value in line.split()]
        for line in path.read_text().splitlines()
        if line.strip() and not line.startswith("#")
    ]
    if any(len(row) != 6 or not all(map(math.isfinite, row)) for row in rows):
        raise PlateError(f"{path} must hold a finite position and stress vector on each line")
    faces = sorted((row[0], -row[3] / (0.5 * SPEED_M_S**2)) for row in rows)
    expected = PLATE_CELLS * settings.refinement
    if len(faces) != expected:
        raise PlateError(f"{path} has {len(faces)} plate faces, not {expected}")
    if faces[0][0] <= 0 or faces[-1][0] >= PLATE_M:
        raise PlateError(f"{path} has faces outside the plate")
    reversed_at = [position for position, friction in faces if friction <= 0]
    if reversed_at:
        raise PlateError(f"the flow at the plate is reversed or stopped at x = {reversed_at[0]} m")
    return faces


def read_case(case, tolerance):
    settings = Settings(**json.loads((case / SETTINGS_FILE).read_text()))
    residuals = read_residuals((case / LOG_FILE).read_text(errors="replace"), settings.iterations)
    faces = read_local_friction(case, settings)
    stations = []
    for fraction in STATIONS:
        position, friction = min(faces, key=lambda face: abs(face[0] - fraction * PLATE_M))
        reynolds = SPEED_M_S * position / VISCOSITY_M2_S
        benchmark = verify_flat_plate(reynolds, friction, tolerance)
        if benchmark is None:
            raise PlateError(f"the friction at x = {position} m cannot be compared with tolerance {tolerance}")
        stations.append({"x_m": position, "reynolds_x": reynolds, "measured_local_cf": friction, **asdict(benchmark)})
    converged = all(residual <= RESIDUAL_LIMIT for residual in residuals.values())
    report = {
        "benchmark": "laminar_flat_plate",
        "settings": asdict(settings),
        "relative_tolerance": tolerance,
        "residual_limit": RESIDUAL_LIMIT,
        "final_residuals": residuals,
        "converged": converged,
        "stations": stations,
        "passed": converged and all(station["passed"] for station in stations),
    }
    (case / REPORT_FILE).write_text(json.dumps(report, indent=2) + "\n")
    return report


def positive(text):
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return value


def fraction(text):
    value = float(text)
    if not 0 <= value < 1:
        raise argparse.ArgumentTypeError("must be at least 0 and below 1")
    return value


def parse_arguments(words):
    parser = argparse.ArgumentParser(description="Laminar flat plate benchmark on the pinned OpenFOAM 2412 image")
    commands = parser.add_subparsers(dest="command", required=True)
    write = commands.add_parser("write", help="write the solver input into a new directory")
    run = commands.add_parser("run", help="write the input, solve it in Docker and compare the friction")
    read = commands.add_parser("read", help="compare the friction of a solved case")
    for command in (write, run, read):
        command.add_argument("case", type=Path)
    for command in (write, run):
        command.add_argument("--refinement", type=int, choices=(1, 2, 4), default=Settings.refinement)
        command.add_argument("--iterations", type=positive, default=Settings.iterations)
    for command in (run, read):
        command.add_argument("--tolerance", type=fraction, default=0.05)
    run.add_argument("--wall-seconds", type=positive, default=1800)
    return parser.parse_args(words)


def main(words=None):
    arguments = parse_arguments(words)
    case = arguments.case
    try:
        if arguments.command != "read":
            settings = Settings(arguments.refinement, arguments.iterations)
            write_case(case, settings)
            if arguments.command == "write":
                print(case)
                return 0
            solve(case, settings, arguments.wall_seconds)
        report = read_case(case, arguments.tolerance)
    except (PlateError, OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, indent=2))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
