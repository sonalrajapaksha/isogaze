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
from dataclasses import asdict, dataclass, replace
from pathlib import Path

IMAGE = "opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483"


@dataclass(frozen=True)
class BackwardStepReference:
    citation: str
    reynolds_step_height: float
    expansion_ratio: float
    top_wall_divergence_deg: float
    reattachment_over_step_height: float
    uncertainty_over_step_height: float


@dataclass(frozen=True)
class BackwardStepBenchmark:
    reference: BackwardStepReference
    measured_reattachment_over_step_height: float
    absolute_error: float
    relative_error: float
    passed: bool


@dataclass(frozen=True)
class InletSpecification:
    kind: str
    measured_data: bool
    basis: str
    station_over_step_height: float
    boundary_layer_over_step_height: float
    power_law_exponent: float
    momentum_thickness_reynolds: float
    reference_momentum_thickness_reynolds: float
    freestream_turbulence_intensity: float
    freestream_k_m2_s2: float
    freestream_omega_1_s: float
    sample_count_per_wall: int


DRIVER_SEEGMILLER_1985_ZERO_DEGREE = BackwardStepReference(
    citation="Driver, D. M. and Seegmiller, H. L. (1985), AIAA Journal 23(2):163-171 (DOI 10.2514/3.8890); NASA TMR 2DBFS",
    reynolds_step_height=36_000.0,
    expansion_ratio=1.125,
    top_wall_divergence_deg=0.0,
    reattachment_over_step_height=6.26,
    uncertainty_over_step_height=0.10,
)

STEP_HEIGHT_M = 0.0127
INLET_HEIGHT_M = 8.0 * STEP_HEIGHT_M
OUTLET_HEIGHT_M = INLET_HEIGHT_M * DRIVER_SEEGMILLER_1985_ZERO_DEGREE.expansion_ratio
UPSTREAM_M = 4.0 * STEP_HEIGHT_M
RECIRC_M = 12.0 * STEP_HEIGHT_M
DOWNSTREAM_M = 40.0 * STEP_HEIGHT_M
DEPTH_M = 0.01
SPEED_M_S = 44.2
REYNOLDS_STEP_HEIGHT = DRIVER_SEEGMILLER_1985_ZERO_DEGREE.reynolds_step_height
VISCOSITY_M2_S = SPEED_M_S * STEP_HEIGHT_M / REYNOLDS_STEP_HEIGHT
UPSTREAM_CELLS, RECIRC_CELLS, OUTLET_CELLS = 24, 96, 64
STEP_CELLS, UPPER_CELLS = 32, 64
UPSTREAM_GROWTH, RECIRC_GROWTH, OUTLET_GROWTH = 4, 1, 8
STEP_WALL_GROWTH, UPPER_WALL_GROWTH = 20, 50
CMU = 0.09
KAPPA = 0.41
BETA_1 = 0.075
BOUNDARY_LAYER_M = 1.5 * STEP_HEIGHT_M
INLET_POWER_LAW_EXPONENT = 1.0 / 7.0
REFERENCE_MOMENTUM_THICKNESS_REYNOLDS = 5000.0
FREESTREAM_TURBULENCE_INTENSITY = 0.01
INLET_SAMPLES_PER_WALL = 16
INLET_MIN_WALL_FRACTION = 0.005
RESIDUAL_LIMIT = 1e-5
SOLVED_FIELDS = ("Ux", "Uy", "p", "k", "omega")
SETTINGS_FILE, INLET_FILE, LOG_FILE, REPORT_FILE = "settings.json", "inlet.json", "solver.log", "report.json"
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
    (0 0 0) ({recirc} 0 0) ({downstream} 0 0)
    (-{upstream} {step} 0) (0 {step} 0) ({recirc} {step} 0) ({downstream} {step} 0)
    (-{upstream} {outlet} 0) (0 {outlet} 0) ({recirc} {outlet} 0) ({downstream} {outlet} 0)
    (0 0 {depth}) ({recirc} 0 {depth}) ({downstream} 0 {depth})
    (-{upstream} {step} {depth}) (0 {step} {depth}) ({recirc} {step} {depth}) ({downstream} {step} {depth})
    (-{upstream} {outlet} {depth}) (0 {outlet} {depth}) ({recirc} {outlet} {depth}) ({downstream} {outlet} {depth})
);
blocks
(
    hex (3 4 8 7 14 15 19 18) ({upstream_cells} {upper_cells} 1) simpleGrading ({upstream_growth} ((0.5 0.5 {upper_growth}) (0.5 0.5 {upper_shrink})) 1)
    hex (0 1 5 4 11 12 16 15) ({recirc_cells} {step_cells} 1) simpleGrading ({recirc_growth} ((0.5 0.5 {step_growth}) (0.5 0.5 {step_shrink})) 1)
    hex (4 5 9 8 15 16 20 19) ({recirc_cells} {upper_cells} 1) simpleGrading ({recirc_growth} ((0.5 0.5 {upper_growth}) (0.5 0.5 {upper_shrink})) 1)
    hex (1 2 6 5 12 13 17 16) ({outlet_cells} {step_cells} 1) simpleGrading ({outlet_growth} ((0.5 0.5 {step_growth}) (0.5 0.5 {step_shrink})) 1)
    hex (5 6 10 9 16 17 21 20) ({outlet_cells} {upper_cells} 1) simpleGrading ({outlet_growth} ((0.5 0.5 {upper_growth}) (0.5 0.5 {upper_shrink})) 1)
);
edges ();
boundary
(
    inlet {{ type patch; faces ((3 14 18 7)); }}
    outlet {{ type patch; faces ((2 6 17 13) (6 10 21 17)); }}
    topWall {{ type wall; faces ((7 18 19 8) (8 19 20 9) (9 20 21 10)); }}
    upstreamWall {{ type wall; faces ((3 4 15 14)); }}
    stepWall {{ type wall; faces ((0 11 15 4)); }}
    bottomWall {{ type wall; faces ((0 1 12 11) (1 2 13 12)); }}
    sides
    {{
        type empty;
        faces
        (
            (3 7 8 4) (0 4 5 1) (4 8 9 5) (1 5 6 2) (5 9 10 6)
            (14 15 19 18) (11 12 16 15) (15 16 20 19) (12 13 17 16) (16 17 21 20)
        );
    }}
);
mergePatchPairs ();
"""

VELOCITY = """
dimensions [0 1 -1 0 0 0 0];
internalField uniform ({speed} 0 0);
boundaryField
{{
    inlet
    {{
        type fixedProfile;
        profile table
        (
{profile}
        );
        direction (0 1 0);
        origin 0;
    }}
    outlet {{ type inletOutlet; inletValue uniform (0 0 0); value uniform ({speed} 0 0); }}
    topWall {{ type noSlip; }}
    upstreamWall {{ type noSlip; }}
    stepWall {{ type noSlip; }}
    bottomWall {{ type noSlip; }}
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
    topWall { type zeroGradient; }
    upstreamWall { type zeroGradient; }
    stepWall { type zeroGradient; }
    bottomWall { type zeroGradient; }
    sides { type empty; }
}
"""

TURBULENT_K = """
dimensions [0 2 -2 0 0 0 0];
internalField uniform {freestream};
boundaryField
{{
    inlet
    {{
        type fixedProfile;
        profile table
        (
{profile}
        );
        direction (0 1 0);
        origin 0;
    }}
    outlet {{ type inletOutlet; inletValue uniform {freestream}; value uniform {freestream}; }}
    topWall {{ type kLowReWallFunction; value uniform 1e-10; }}
    upstreamWall {{ type kLowReWallFunction; value uniform 1e-10; }}
    stepWall {{ type kLowReWallFunction; value uniform 1e-10; }}
    bottomWall {{ type kLowReWallFunction; value uniform 1e-10; }}
    sides {{ type empty; }}
}}
"""

TURBULENT_OMEGA = """
dimensions [0 0 -1 0 0 0 0];
internalField uniform {freestream};
boundaryField
{{
    inlet
    {{
        type fixedProfile;
        profile table
        (
{profile}
        );
        direction (0 1 0);
        origin 0;
    }}
    outlet {{ type inletOutlet; inletValue uniform {freestream}; value uniform {freestream}; }}
    topWall {{ type omegaWallFunction; value uniform {freestream}; }}
    upstreamWall {{ type omegaWallFunction; value uniform {freestream}; }}
    stepWall {{ type omegaWallFunction; value uniform {freestream}; }}
    bottomWall {{ type omegaWallFunction; value uniform {freestream}; }}
    sides {{ type empty; }}
}}
"""

TURBULENT_NUT = """
dimensions [0 2 -1 0 0 0 0];
internalField uniform 0;
boundaryField
{
    inlet { type calculated; value uniform 0; }
    outlet { type calculated; value uniform 0; }
    topWall { type nutUSpaldingWallFunction; value uniform 0; }
    upstreamWall { type nutUSpaldingWallFunction; value uniform 0; }
    stepWall { type nutUSpaldingWallFunction; value uniform 0; }
    bottomWall { type nutUSpaldingWallFunction; value uniform 0; }
    sides { type empty; }
}
"""

TURBULENCE = """
simulationType RAS;
RAS
{
    RASModel kOmegaSST;
    turbulence on;
    printCoeffs on;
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
        patches (bottomWall);
        executeControl writeTime;
        writeControl writeTime;
    }}
    bottomShear
    {{
        type surfaces;
        libs (sampling);
        writeControl writeTime;
        fields (wallShearStress);
        surfaceFormat raw;
        formatOptions {{ raw {{ precision 10; }} }}
        surfaces {{ bottomWall {{ type patch; patches (bottomWall); interpolate false; }} }}
    }}
}}
"""

SCHEMES = """
ddtSchemes { default steadyState; }
gradSchemes
{
    default Gauss linear;
    grad(U) cellLimited Gauss linear 1;
    grad(k) cellLimited Gauss linear 1;
    grad(omega) cellLimited Gauss linear 1;
}
divSchemes
{
    default none;
    div(phi,U) bounded Gauss linearUpwindV grad(U);
    div(phi,k) bounded Gauss upwind;
    div(phi,omega) bounded Gauss upwind;
    div((nuEff*dev2(T(grad(U))))) Gauss linear;
}
laplacianSchemes { default Gauss linear corrected; }
interpolationSchemes { default linear; }
snGradSchemes { default corrected; }
wallDist { method meshWave; }
"""

SOLUTION = """
solvers
{
    p { solver GAMG; smoother DICGaussSeidel; tolerance 1e-10; relTol 0.01; }
    U { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-11; relTol 0.01; }
    k { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-11; relTol 0.01; }
    omega { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-11; relTol 0.01; }
}
SIMPLE { nNonOrthogonalCorrectors 0; consistent no; }
relaxationFactors
{
    fields { p 0.3; }
    equations { U 0.5; k 0.5; omega 0.5; }
}
"""


class StepError(Exception):
    pass


@dataclass(frozen=True)
class Settings:
    refinement: int = 1
    iterations: int = 6000
    image: str = IMAGE


def reference_is_valid(reference):
    return (
        bool(reference.citation)
        and all(
            map(
                math.isfinite,
                (
                    reference.reynolds_step_height,
                    reference.expansion_ratio,
                    reference.top_wall_divergence_deg,
                    reference.reattachment_over_step_height,
                    reference.uncertainty_over_step_height,
                ),
            )
        )
        and reference.reynolds_step_height > 0.0
        and reference.expansion_ratio > 1.0
        and reference.reattachment_over_step_height > 0.0
        and reference.uncertainty_over_step_height >= 0.0
    )


def verify_backward_step(step_height, measured_reattachment_x):
    return verify_backward_step_against(
        DRIVER_SEEGMILLER_1985_ZERO_DEGREE,
        step_height,
        measured_reattachment_x,
    )


def verify_backward_step_against(reference, step_height, measured_reattachment_x):
    if (
        not reference_is_valid(reference)
        or not all(map(math.isfinite, (step_height, measured_reattachment_x)))
        or step_height <= 0.0
        or measured_reattachment_x < 0.0
    ):
        return None
    measured_over_step = measured_reattachment_x / step_height
    if not math.isfinite(measured_over_step):
        return None
    absolute_error = abs(measured_over_step - reference.reattachment_over_step_height)
    relative_error = absolute_error / reference.reattachment_over_step_height
    return BackwardStepBenchmark(
        reference=reference,
        measured_reattachment_over_step_height=measured_over_step,
        absolute_error=absolute_error,
        relative_error=relative_error,
        passed=absolute_error <= reference.uncertainty_over_step_height,
    )


def reattachment_from_wall_shear(samples):
    if len(samples) < 2:
        return None
    for position, shear in samples:
        if not math.isfinite(position) or not math.isfinite(shear) or position < 0.0:
            return None
    for (x0, _), (x1, _) in zip(samples, samples[1:]):
        if x1 <= x0:
            return None
    for (x0, s0), (x1, s1) in zip(samples, samples[1:]):
        if s0 < 0.0 and s1 >= 0.0:
            if s1 == 0.0:
                return x1
            crossing = x0 + (-s0) * (x1 - x0) / (s1 - s0)
            return crossing if math.isfinite(crossing) else None
    return None


def verify_backward_step_wall_shear(step_height, samples):
    reattachment_x = reattachment_from_wall_shear(samples)
    if reattachment_x is None:
        return None
    return verify_backward_step(step_height, reattachment_x)


def inlet_wall_distances():
    first_distance = INLET_MIN_WALL_FRACTION * BOUNDARY_LAYER_M
    steps = INLET_SAMPLES_PER_WALL - 2
    ratio = BOUNDARY_LAYER_M / first_distance
    return [0.0, *(first_distance * ratio ** (index / steps) for index in range(steps + 1))]


def inlet_friction_velocity():
    theta_m = (7.0 / 72.0) * BOUNDARY_LAYER_M
    re_theta = SPEED_M_S * theta_m / VISCOSITY_M2_S
    skin_friction = 0.0256 * re_theta**-0.25
    return SPEED_M_S * math.sqrt(0.5 * skin_friction), re_theta


def analytical_inlet_profile():
    distances = inlet_wall_distances()
    first_wall_distance = distances[1]
    wall_omega = 60.0 * VISCOSITY_M2_S / (BETA_1 * first_wall_distance**2)
    cmu_quarter = CMU**0.25
    cmu_half = math.sqrt(CMU)
    u_tau, _ = inlet_friction_velocity()
    freestream_k = 1.5 * (FREESTREAM_TURBULENCE_INTENSITY * SPEED_M_S) ** 2

    def point(y_m, wall_distance_m):
        if wall_distance_m <= 0.0:
            return (y_m, 0.0, 1e-10, wall_omega)
        fraction = wall_distance_m / BOUNDARY_LAYER_M
        u_m_s = SPEED_M_S * fraction**INLET_POWER_LAW_EXPONENT
        equilibrium_k = (u_tau**2 / cmu_half) * (1.0 - fraction) ** 2
        k_m2_s2 = max(freestream_k, equilibrium_k)
        mixing_length = min(KAPPA * wall_distance_m, 0.09 * BOUNDARY_LAYER_M)
        omega = math.sqrt(k_m2_s2) / (cmu_quarter * mixing_length)
        return (y_m, u_m_s, k_m2_s2, omega)

    lower = [point(STEP_HEIGHT_M + distance, distance) for distance in distances]
    upper = [point(OUTLET_HEIGHT_M - distance, distance) for distance in reversed(distances)]
    return [*lower, *upper]


def inlet_specification():
    _, re_theta = inlet_friction_velocity()
    profile = analytical_inlet_profile()
    freestream = profile[INLET_SAMPLES_PER_WALL - 1]
    return InletSpecification(
        kind="analytical_power_law_equilibrium",
        measured_data=False,
        basis=(
            "1/7th-power turbulent boundary-layer velocity profile with Schlichting skin-friction "
            "correlation, local-equilibrium k decay, and Prandtl mixing-length omega sized to "
            "Driver & Seegmiller (1985) delta/H = 1.5 at x/H = -4; not digitized experimental data"
        ),
        station_over_step_height=-UPSTREAM_M / STEP_HEIGHT_M,
        boundary_layer_over_step_height=BOUNDARY_LAYER_M / STEP_HEIGHT_M,
        power_law_exponent=INLET_POWER_LAW_EXPONENT,
        momentum_thickness_reynolds=re_theta,
        reference_momentum_thickness_reynolds=REFERENCE_MOMENTUM_THICKNESS_REYNOLDS,
        freestream_turbulence_intensity=FREESTREAM_TURBULENCE_INTENSITY,
        freestream_k_m2_s2=freestream[2],
        freestream_omega_1_s=freestream[3],
        sample_count_per_wall=INLET_SAMPLES_PER_WALL,
    )


def write_dictionary(case, file, kind, body):
    path = case / file
    path.parent.mkdir(exist_ok=True)
    path.write_text(f"FoamFile {{ version 2.0; format ascii; class {kind}; object {path.name}; }}\n{body.strip()}\n")


def write_case(case, settings):
    case.mkdir(parents=True)
    scale = settings.refinement
    profile = analytical_inlet_profile()
    inlet = inlet_specification()
    freestream_k = inlet.freestream_k_m2_s2
    freestream_omega = inlet.freestream_omega_1_s
    u_rows = "\n".join(f"            ({y:.8g} ({u:.8g} 0 0))" for y, u, _, _ in profile)
    k_rows = "\n".join(f"            ({y:.8g} {k:.8g})" for y, _, k, _ in profile)
    omega_rows = "\n".join(f"            ({y:.8g} {omega:.8g})" for y, _, _, omega in profile)
    mesh = BLOCK_MESH.format(
        upstream=UPSTREAM_M,
        recirc=RECIRC_M,
        downstream=DOWNSTREAM_M,
        step=STEP_HEIGHT_M,
        outlet=OUTLET_HEIGHT_M,
        depth=DEPTH_M,
        upstream_cells=UPSTREAM_CELLS * scale,
        recirc_cells=RECIRC_CELLS * scale,
        outlet_cells=OUTLET_CELLS * scale,
        step_cells=STEP_CELLS * scale,
        upper_cells=UPPER_CELLS * scale,
        upstream_growth=1 / UPSTREAM_GROWTH,
        recirc_growth=RECIRC_GROWTH,
        outlet_growth=OUTLET_GROWTH,
        step_growth=STEP_WALL_GROWTH,
        step_shrink=1 / STEP_WALL_GROWTH,
        upper_growth=UPPER_WALL_GROWTH,
        upper_shrink=1 / UPPER_WALL_GROWTH,
    )
    transport = f"transportModel Newtonian;\nnu [0 2 -1 0 0 0 0] {VISCOSITY_M2_S:e};"
    write_dictionary(case, "0/U", "volVectorField", VELOCITY.format(speed=SPEED_M_S, profile=u_rows))
    write_dictionary(case, "0/p", "volScalarField", PRESSURE)
    write_dictionary(case, "0/k", "volScalarField", TURBULENT_K.format(freestream=f"{freestream_k:.8g}", profile=k_rows))
    write_dictionary(
        case,
        "0/omega",
        "volScalarField",
        TURBULENT_OMEGA.format(freestream=f"{freestream_omega:.8g}", profile=omega_rows),
    )
    write_dictionary(case, "0/nut", "volScalarField", TURBULENT_NUT)
    write_dictionary(case, "constant/transportProperties", "dictionary", transport)
    write_dictionary(case, "constant/turbulenceProperties", "dictionary", TURBULENCE)
    write_dictionary(case, "system/blockMeshDict", "dictionary", mesh)
    write_dictionary(case, "system/controlDict", "dictionary", CONTROL.format(iterations=settings.iterations))
    write_dictionary(case, "system/fvSchemes", "dictionary", SCHEMES)
    write_dictionary(case, "system/fvSolution", "dictionary", SOLUTION)
    (case / SETTINGS_FILE).write_text(json.dumps(asdict(settings), indent=2) + "\n")
    (case / INLET_FILE).write_text(json.dumps(asdict(inlet), indent=2) + "\n")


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
    name = f"isogaze-backward-step-{uuid.uuid4().hex}"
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
        raise StepError("the Docker CLI was not found on PATH") from error
    except BaseException as error:
        subprocess.run(["docker", "rm", "--force", name], capture_output=True)
        if isinstance(error, subprocess.TimeoutExpired):
            raise StepError(f"the solve did not stop within {wall_s} s") from error
        raise
    if code == WRONG_VERSION:
        raise StepError("the image does not contain OpenFOAM 2412")
    if code == TIMED_OUT:
        raise StepError(f"the solve needs more than {wall_s} s")
    if code:
        tail = "\n".join(log_path.read_text(errors="replace").splitlines()[-20:])
        raise StepError(f"the solver container exited with {code}:\n{tail}")


def read_residuals(log, iterations):
    *_, last = re.split(r"^Time = ", log, flags=re.MULTILINE)
    lines = last.splitlines()
    if lines[:1] != [str(iterations)] or "End" not in lines:
        raise StepError(f"the log does not show all {iterations} iterations and a normal end")
    if not re.search(r"^Mesh OK\.$", log, re.MULTILINE):
        raise StepError("checkMesh did not accept the mesh")
    final = dict(re.findall(r"Solving for (\w+), Initial residual = ([^\s,]+)", last))
    missing = [field for field in SOLVED_FIELDS if field not in final]
    if missing:
        raise StepError(f"the log has no residual for {', '.join(missing)}")
    return {field: float(final[field]) for field in SOLVED_FIELDS}


def read_wall_shear(case, settings):
    path = case / f"postProcessing/bottomShear/{settings.iterations}/wallShearStress_bottomWall.raw"
    rows = [
        [float(value) for value in line.split()]
        for line in path.read_text().splitlines()
        if line.strip() and not line.startswith("#")
    ]
    if any(len(row) != 6 or not all(map(math.isfinite, row)) for row in rows):
        raise StepError(f"{path} must hold a finite position and stress vector on each line")
    faces = sorted((row[0], -row[3] / (0.5 * SPEED_M_S**2)) for row in rows)
    expected = (RECIRC_CELLS + OUTLET_CELLS) * settings.refinement
    if len(faces) != expected:
        raise StepError(f"{path} has {len(faces)} bottom wall faces, not {expected}")
    if faces[0][0] <= 0.0 or faces[-1][0] >= DOWNSTREAM_M:
        raise StepError(f"{path} has faces outside the bottom wall")
    return faces


def read_case(case, uncertainty=DRIVER_SEEGMILLER_1985_ZERO_DEGREE.uncertainty_over_step_height):
    settings = Settings(**json.loads((case / SETTINGS_FILE).read_text()))
    residuals = read_residuals((case / LOG_FILE).read_text(errors="replace"), settings.iterations)
    faces = read_wall_shear(case, settings)
    reattachment_x = reattachment_from_wall_shear(faces)
    if reattachment_x is None:
        raise StepError("no wall-shear reattachment crossing was found on the bottom wall")
    reference = replace(DRIVER_SEEGMILLER_1985_ZERO_DEGREE, uncertainty_over_step_height=uncertainty)
    benchmark = verify_backward_step_against(reference, STEP_HEIGHT_M, reattachment_x)
    if benchmark is None:
        raise StepError(f"reattachment x = {reattachment_x} m cannot be compared with uncertainty {uncertainty}")
    converged = all(math.isfinite(residual) and residual <= RESIDUAL_LIMIT for residual in residuals.values())
    inlet_path = case / INLET_FILE
    inlet = (
        json.loads(inlet_path.read_text())
        if inlet_path.is_file()
        else {"kind": "unrecorded", "measured_data": False}
    )
    report = {
        "benchmark": "backward_facing_step",
        "settings": asdict(settings),
        "inlet": inlet,
        "geometry": {
            "step_height_m": STEP_HEIGHT_M,
            "inlet_height_m": INLET_HEIGHT_M,
            "outlet_height_m": OUTLET_HEIGHT_M,
            "expansion_ratio": OUTLET_HEIGHT_M / INLET_HEIGHT_M,
            "upstream_length_m": UPSTREAM_M,
            "downstream_length_m": DOWNSTREAM_M,
            "top_wall_divergence_deg": reference.top_wall_divergence_deg,
        },
        "reference": asdict(benchmark.reference),
        "residual_limit": RESIDUAL_LIMIT,
        "final_residuals": residuals,
        "converged": converged,
        "reattachment_x_m": reattachment_x,
        "measured_reattachment_over_step_height": benchmark.measured_reattachment_over_step_height,
        "absolute_error": benchmark.absolute_error,
        "relative_error": benchmark.relative_error,
        "reattachment_passed": benchmark.passed,
        "passed": converged and benchmark.passed,
    }
    (case / REPORT_FILE).write_text(json.dumps(report, indent=2) + "\n")
    return report


def positive(text):
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return value


def non_negative(text):
    value = float(text)
    if not math.isfinite(value) or value < 0.0:
        raise argparse.ArgumentTypeError("must be finite and at least 0")
    return value


def parse_arguments(words):
    parser = argparse.ArgumentParser(description="Backward-facing step benchmark on the pinned OpenFOAM 2412 image")
    commands = parser.add_subparsers(dest="command", required=True)
    write = commands.add_parser("write", help="write the solver input into a new directory")
    run = commands.add_parser("run", help="write the input, solve it in Docker and compare reattachment")
    read = commands.add_parser("read", help="compare reattachment of a solved case")
    for command in (write, run, read):
        command.add_argument("case", type=Path)
    for command in (write, run):
        command.add_argument("--refinement", type=int, choices=(1, 2, 4), default=Settings.refinement)
        command.add_argument("--iterations", type=positive, default=Settings.iterations)
    for command in (run, read):
        command.add_argument(
            "--uncertainty",
            type=non_negative,
            default=DRIVER_SEEGMILLER_1985_ZERO_DEGREE.uncertainty_over_step_height,
        )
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
        report = read_case(case, arguments.uncertainty)
    except (StepError, OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, indent=2))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
