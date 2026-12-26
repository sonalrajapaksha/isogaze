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
CHORD_M = 1.0
SPAN_M = 0.01
FAR_FIELD_CHORDS = 500.0
MIN_FAR_FIELD_CHORDS = 50.0
SPEED_M_S = 1.0
REYNOLDS = 6_000_000.0
MACH = 0.15
VISCOSITY_M2_S = SPEED_M_S * CHORD_M / REYNOLDS
FREESTREAM_K = 4e-7 * SPEED_M_S**2
TURBULENT_VISCOSITY_RATIO = 0.009
FREESTREAM_OMEGA = FREESTREAM_K / (TURBULENT_VISCOSITY_RATIO * VISCOSITY_M2_S)
MID_CHORD_X = 0.3
FORE_CELLS, AFT_CELLS, WAKE_CELLS, NORMAL_CELLS = 40, 60, 220, 220
FORE_GRADING = 6.0
AFT_GRADING = 4.0
WAKE_GRADING = 800.0
WALL_GRADING = 800.0
AIRFOIL_SAMPLES = 80
RESIDUAL_LIMIT = 1e-5
LIFT_SPREAD_LIMIT = 1e-3
DRAG_SPREAD_LIMIT = 1e-4
SOLVED_FIELDS = ("Ux", "Uy", "p", "k", "omega")
ANGLES_DEG = (0, 10, 15)
SETTINGS_FILE, LOG_FILE, REPORT_FILE = "settings.json", "solver.log", "report.json"
COEFFICIENTS_PATH = Path("postProcessing/airfoilCoeffs/0/coefficient.dat")
WRONG_VERSION, TIMED_OUT = 78, 124
STOP_MARGIN_S = 30

SCRIPT = """
set +e
source /usr/lib/openfoam/openfoam2412/etc/bashrc
set -e
test "${WM_PROJECT_VERSION#v}" = 2412 || exit 78
blockMesh
checkMesh -constant > log.mesh
cat log.mesh
grep -q "^Mesh OK[.]" log.mesh
simpleFoam
"""

VELOCITY = """
dimensions [0 1 -1 0 0 0 0];
internalField uniform ({ux:.12g} {uy:.12g} 0);
boundaryField
{{
    farField
    {{
        type freestreamVelocity;
        freestreamValue uniform ({ux:.12g} {uy:.12g} 0);
        value uniform ({ux:.12g} {uy:.12g} 0);
    }}
    airfoil {{ type noSlip; }}
    frontAndBack {{ type empty; }}
}}
"""

PRESSURE = """
dimensions [0 2 -2 0 0 0 0];
internalField uniform 0;
boundaryField
{
    farField
    {
        type freestreamPressure;
        freestreamValue uniform 0;
        value uniform 0;
    }
    airfoil { type zeroGradient; }
    frontAndBack { type empty; }
}
"""

TURBULENT_K = """
dimensions [0 2 -2 0 0 0 0];
internalField uniform {k_inf:.12e};
boundaryField
{{
    farField
    {{
        type freestream;
        freestreamValue uniform {k_inf:.12e};
        value uniform {k_inf:.12e};
    }}
    airfoil {{ type kLowReWallFunction; value uniform 1e-10; }}
    frontAndBack {{ type empty; }}
}}
"""

TURBULENT_OMEGA = """
dimensions [0 0 -1 0 0 0 0];
internalField uniform {omega_inf:.12e};
boundaryField
{{
    farField
    {{
        type freestream;
        freestreamValue uniform {omega_inf:.12e};
        value uniform {omega_inf:.12e};
    }}
    airfoil {{ type omegaWallFunction; value uniform {omega_inf:.12e}; }}
    frontAndBack {{ type empty; }}
}}
"""

TURBULENT_NUT = """
dimensions [0 2 -1 0 0 0 0];
internalField uniform 0;
boundaryField
{
    farField { type calculated; value uniform 0; }
    airfoil { type nutUSpaldingWallFunction; value uniform 0; }
    frontAndBack { type empty; }
}
"""

TURBULENCE_PROPERTIES = """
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
    airfoilCoeffs
    {{
        type forceCoeffs;
        libs (forces);
        writeControl timeStep;
        writeInterval 1;
        patches (airfoil);
        rho rhoInf;
        rhoInf 1;
        liftDir ({lift_x:.12g} {lift_y:.12g} 0);
        dragDir ({drag_x:.12g} {drag_y:.12g} 0);
        CofR (0.25 0 0);
        pitchAxis (0 0 1);
        magUInf {speed:.12g};
        lRef {chord:.12g};
        Aref {area:.12g};
    }}
}}
"""

SCHEMES = """
ddtSchemes { default steadyState; }
gradSchemes
{
    default cellLimited Gauss linear 1;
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
laplacianSchemes { default Gauss linear limited corrected 0.5; }
interpolationSchemes { default linear; }
snGradSchemes { default limited 0.5; }
wallDist { method meshWave; }
"""

SOLUTION = """
solvers
{
    p { solver GAMG; smoother DICGaussSeidel; tolerance 1e-8; relTol 0.01; }
    "(U|k|omega)" { solver smoothSolver; smoother symGaussSeidel; tolerance 1e-9; relTol 0.01; }
}
SIMPLE
{
    nNonOrthogonalCorrectors 2;
    consistent no;
}
relaxationFactors
{
    fields { p 0.2; }
    equations { U 0.5; k 0.5; omega 0.5; }
}
"""


class AirfoilError(Exception):
    pass


@dataclass(frozen=True)
class ReferenceSource:
    id: str
    airfoil: str
    citation: str
    url: str
    reynolds: float
    mach: float


@dataclass(frozen=True)
class UncertainValue:
    value: float
    uncertainty: float

    @classmethod
    def new(cls, value, uncertainty):
        candidate = cls(float(value), float(uncertainty))
        return candidate if candidate.is_valid() else None

    @classmethod
    def from_range(cls, minimum, maximum):
        if not math.isfinite(minimum) or not math.isfinite(maximum) or minimum > maximum:
            return None
        value = 0.5 * (minimum + maximum)
        uncertainty = max(maximum - value, value - minimum)
        return cls.new(value, uncertainty)

    def is_valid(self):
        return (
            math.isfinite(self.value)
            and math.isfinite(self.uncertainty)
            and self.uncertainty >= 0.0
        )

    def lower_bound(self):
        return self.value - self.uncertainty

    def upper_bound(self):
        return self.value + self.uncertainty


@dataclass(frozen=True)
class CoefficientComparison:
    expected: UncertainValue
    measured: UncertainValue
    signed_error: float
    absolute_error: float
    relative_error: float | None
    combined_uncertainty: float
    normalized_error: float | None
    within_uncertainty: bool


@dataclass(frozen=True)
class AirfoilReferencePoint:
    source: ReferenceSource
    alpha_deg: float
    lift: UncertainValue
    drag: UncertainValue


@dataclass(frozen=True)
class AirfoilVerification:
    source: ReferenceSource
    alpha_deg: float
    lift: CoefficientComparison
    drag: CoefficientComparison
    passed: bool


@dataclass(frozen=True)
class NasaTmrSstmCodeResults:
    alpha_deg: float
    cfl3d_cl: float
    fun3d_cl: float
    nts_cl: float
    cfl3d_cd: float
    fun3d_cd: float
    nts_cd: float


@dataclass(frozen=True)
class Settings:
    alpha_deg: int = 10
    refinement: int = 1
    iterations: int = 2000
    window: int = 100
    far_field_chords: float = FAR_FIELD_CHORDS
    image: str = IMAGE


NASA_TMR_2DN00_SSTM = ReferenceSource(
    id="nasa_tmr_2dn00_sstm_3codes",
    airfoil="NACA 0012",
    citation="NASA Langley Turbulence Modeling Resource, 2DN00: 2D NACA 0012 Airfoil Validation Case, SSTm Model Results (CFL3D, FUN3D, NTS on 897x257 grid)",
    url="https://tmbwg.github.io/turbmodels/naca0012_val_sst.html",
    reynolds=REYNOLDS,
    mach=MACH,
)

NASA_TMR_SSTM_CODES = {
    0: NasaTmrSstmCodeResults(
        alpha_deg=0.0,
        cfl3d_cl=0.0,
        fun3d_cl=0.0,
        nts_cl=0.0,
        cfl3d_cd=0.00809,
        fun3d_cd=0.00808,
        nts_cd=0.00809,
    ),
    10: NasaTmrSstmCodeResults(
        alpha_deg=10.0,
        cfl3d_cl=1.0778,
        fun3d_cl=1.0840,
        nts_cl=1.0765,
        cfl3d_cd=0.01236,
        fun3d_cd=0.01253,
        nts_cd=0.01251,
    ),
    15: NasaTmrSstmCodeResults(
        alpha_deg=15.0,
        cfl3d_cl=1.5068,
        fun3d_cl=1.5109,
        nts_cl=1.5100,
        cfl3d_cd=0.02219,
        fun3d_cd=0.02275,
        nts_cd=0.02187,
    ),
}


def compare_coefficient(expected, measured):
    if not expected.is_valid() or not measured.is_valid():
        return None
    signed_error = measured.value - expected.value
    if measured.uncertainty == 0.0:
        combined_uncertainty = expected.uncertainty
    elif expected.uncertainty == 0.0:
        combined_uncertainty = measured.uncertainty
    else:
        combined_uncertainty = math.hypot(expected.uncertainty, measured.uncertainty)
    if not math.isfinite(signed_error) or not math.isfinite(combined_uncertainty):
        return None
    absolute_error = abs(signed_error)
    relative_error = None
    if expected.value != 0.0:
        candidate = absolute_error / abs(expected.value)
        if math.isfinite(candidate):
            relative_error = candidate
    normalized_error = None
    if combined_uncertainty > 0.0:
        candidate = absolute_error / combined_uncertainty
        if math.isfinite(candidate):
            normalized_error = candidate
    return CoefficientComparison(
        expected=expected,
        measured=measured,
        signed_error=signed_error,
        absolute_error=absolute_error,
        relative_error=relative_error,
        combined_uncertainty=combined_uncertainty,
        normalized_error=normalized_error,
        within_uncertainty=absolute_error <= combined_uncertainty,
    )


def verify_airfoil_reference(reference, measured_lift, measured_drag):
    if (
        not math.isfinite(reference.alpha_deg)
        or not reference.lift.is_valid()
        or not reference.drag.is_valid()
        or reference.drag.value < 0.0
        or measured_drag.value < 0.0
    ):
        return None
    lift = compare_coefficient(reference.lift, measured_lift)
    drag = compare_coefficient(reference.drag, measured_drag)
    if lift is None or drag is None:
        return None
    return AirfoilVerification(
        source=reference.source,
        alpha_deg=reference.alpha_deg,
        lift=lift,
        drag=drag,
        passed=lift.within_uncertainty and drag.within_uncertainty,
    )


def nasa_tmr_sstm_code_results(alpha_deg):
    if isinstance(alpha_deg, bool) or not math.isfinite(alpha_deg):
        return None
    key = int(alpha_deg)
    if float(key) != float(alpha_deg):
        return None
    return NASA_TMR_SSTM_CODES.get(key)


def nasa_tmr_sstm_reference(alpha_deg):
    results = nasa_tmr_sstm_code_results(alpha_deg)
    if results is None:
        return None
    lift = UncertainValue.from_range(
        min(results.cfl3d_cl, results.fun3d_cl, results.nts_cl),
        max(results.cfl3d_cl, results.fun3d_cl, results.nts_cl),
    )
    drag = UncertainValue.from_range(
        min(results.cfl3d_cd, results.fun3d_cd, results.nts_cd),
        max(results.cfl3d_cd, results.fun3d_cd, results.nts_cd),
    )
    return AirfoilReferencePoint(
        source=NASA_TMR_2DN00_SSTM,
        alpha_deg=results.alpha_deg,
        lift=lift,
        drag=drag,
    )


def verify_nasa_tmr_sstm(alpha_deg, measured_lift, measured_drag):
    reference = nasa_tmr_sstm_reference(alpha_deg)
    if reference is None:
        return None
    return verify_airfoil_reference(reference, measured_lift, measured_drag)


def naca0012_half_thickness(x):
    if not math.isfinite(x) or not 0.0 <= x <= 1.0:
        raise ValueError(f"chord coordinate {x} must lie in [0, 1]")
    return 0.594689181 * (
        0.298222773 * math.sqrt(x)
        - 0.127125232 * x
        - 0.357907906 * x**2
        + 0.291984971 * x**3
        - 0.105174606 * x**4
    )


def flow_directions(alpha_deg):
    radians = math.radians(alpha_deg)
    drag = (math.cos(radians), math.sin(radians))
    lift = (-math.sin(radians), math.cos(radians))
    return drag, lift


def format_point(x, y, z):
    return f"({x:.10f} {y:.10f} {z:.10f})"


def polyline_entry(start, end, points, z):
    coords = " ".join(format_point(x, y, z) for x, y in points)
    return f"    polyLine {start} {end} ({coords})"


def arc_entry(start, end, radius, angle_rad, z):
    x = CHORD_M + radius * math.cos(angle_rad)
    y = radius * math.sin(angle_rad)
    return f"    arc {start} {end} {format_point(x, y, z)}"


def build_block_mesh(settings):
    radius = settings.far_field_chords * CHORD_M
    scale = settings.refinement
    xm = MID_CHORD_X * CHORD_M
    ym = naca0012_half_thickness(MID_CHORD_X) * CHORD_M
    diag = radius * math.sqrt(0.5)
    base_vertices = [
        (0.0, 0.0),
        (xm, ym),
        (CHORD_M, 0.0),
        (CHORD_M + radius, 0.0),
        (xm, -ym),
        (CHORD_M - radius, 0.0),
        (CHORD_M - diag, diag),
        (CHORD_M, radius),
        (CHORD_M + radius, radius),
        (CHORD_M - diag, -diag),
        (CHORD_M, -radius),
        (CHORD_M + radius, -radius),
    ]
    vertex_lines = [
        f"    {format_point(x, y, z)}"
        for z in (0.0, SPAN_M)
        for x, y in base_vertices
    ]
    fore_x = [
        MID_CHORD_X * (1.0 - math.cos(0.5 * math.pi * index / (AIRFOIL_SAMPLES + 1)))
        for index in range(1, AIRFOIL_SAMPLES + 1)
    ]
    aft_x = [
        MID_CHORD_X + (1.0 - MID_CHORD_X) * math.sin(0.5 * math.pi * index / (AIRFOIL_SAMPLES + 1))
        for index in range(1, AIRFOIL_SAMPLES + 1)
    ]
    upper_fore = [(x * CHORD_M, naca0012_half_thickness(x) * CHORD_M) for x in fore_x]
    upper_aft = [(x * CHORD_M, naca0012_half_thickness(x) * CHORD_M) for x in aft_x]
    lower_fore = [(x * CHORD_M, -naca0012_half_thickness(x) * CHORD_M) for x in reversed(fore_x)]
    lower_aft = [(x * CHORD_M, -naca0012_half_thickness(x) * CHORD_M) for x in reversed(aft_x)]
    edge_lines = []
    for offset, z in ((0, 0.0), (12, SPAN_M)):
        edge_lines.extend(
            [
                polyline_entry(0 + offset, 1 + offset, upper_fore, z),
                polyline_entry(1 + offset, 2 + offset, upper_aft, z),
                polyline_entry(4 + offset, 0 + offset, lower_fore, z),
                polyline_entry(2 + offset, 4 + offset, lower_aft, z),
                arc_entry(5 + offset, 6 + offset, radius, 7.0 * math.pi / 8.0, z),
                arc_entry(6 + offset, 7 + offset, radius, 5.0 * math.pi / 8.0, z),
                arc_entry(9 + offset, 5 + offset, radius, -7.0 * math.pi / 8.0, z),
                arc_entry(10 + offset, 9 + offset, radius, -5.0 * math.pi / 8.0, z),
            ]
        )
    fore_cells = FORE_CELLS * scale
    aft_cells = AFT_CELLS * scale
    wake_cells = WAKE_CELLS * scale
    normal_cells = NORMAL_CELLS * scale
    blocks = "\n".join(
        [
            f"    hex (0 1 6 5 12 13 18 17) ({fore_cells} {normal_cells} 1) simpleGrading ({FORE_GRADING:.12g} {WALL_GRADING:.12g} 1)",
            f"    hex (1 2 7 6 13 14 19 18) ({aft_cells} {normal_cells} 1) simpleGrading ({1.0 / AFT_GRADING:.12g} {WALL_GRADING:.12g} 1)",
            f"    hex (4 0 5 9 16 12 17 21) ({fore_cells} {normal_cells} 1) simpleGrading ({1.0 / FORE_GRADING:.12g} {WALL_GRADING:.12g} 1)",
            f"    hex (2 4 9 10 14 16 21 22) ({aft_cells} {normal_cells} 1) simpleGrading ({AFT_GRADING:.12g} {WALL_GRADING:.12g} 1)",
            f"    hex (2 3 8 7 14 15 20 19) ({wake_cells} {normal_cells} 1) simpleGrading ({WAKE_GRADING:.12g} {WALL_GRADING:.12g} 1)",
            f"    hex (3 2 10 11 15 14 22 23) ({wake_cells} {normal_cells} 1) simpleGrading ({1.0 / WAKE_GRADING:.12g} {WALL_GRADING:.12g} 1)",
        ]
    )
    vertices = "\n".join(vertex_lines)
    edges = "\n".join(edge_lines)
    return f"""
scale 1;
vertices
(
{vertices}
);
blocks
(
{blocks}
);
edges
(
{edges}
);
boundary
(
    airfoil
    {{
        type wall;
        faces
        (
            (0 1 13 12)
            (1 2 14 13)
            (4 0 12 16)
            (2 4 16 14)
        );
    }}
    farField
    {{
        type patch;
        faces
        (
            (5 6 18 17)
            (6 7 19 18)
            (9 5 17 21)
            (10 9 21 22)
            (7 8 20 19)
            (3 8 20 15)
            (11 10 22 23)
            (11 3 15 23)
        );
    }}
    frontAndBack
    {{
        type empty;
        faces
        (
            (0 5 6 1)
            (1 6 7 2)
            (4 9 5 0)
            (2 10 9 4)
            (2 7 8 3)
            (3 11 10 2)
            (12 13 18 17)
            (13 14 19 18)
            (16 12 17 21)
            (14 16 21 22)
            (14 15 20 19)
            (15 14 22 23)
        );
    }}
);
mergePatchPairs ();
"""


def validate_settings(settings):
    if nasa_tmr_sstm_reference(settings.alpha_deg) is None:
        raise AirfoilError(f"unsupported angle of attack {settings.alpha_deg}; expected one of {ANGLES_DEG}")
    if settings.refinement not in (1, 2, 4):
        raise AirfoilError(f"refinement must be 1, 2 or 4, not {settings.refinement}")
    if settings.iterations < 1:
        raise AirfoilError(f"iterations must be at least 1, not {settings.iterations}")
    if not 1 <= settings.window <= settings.iterations:
        raise AirfoilError(
            f"averaging window {settings.window} must lie between 1 and iterations ({settings.iterations})"
        )
    if not math.isfinite(settings.far_field_chords) or settings.far_field_chords < MIN_FAR_FIELD_CHORDS:
        raise AirfoilError(
            f"far-field radius {settings.far_field_chords} chords must be at least {MIN_FAR_FIELD_CHORDS}"
        )


def write_dictionary(case, file, kind, body):
    path = case / file
    path.parent.mkdir(exist_ok=True)
    path.write_text(f"FoamFile {{ version 2.0; format ascii; class {kind}; object {path.name}; }}\n{body.strip()}\n")


def write_case(case, settings):
    validate_settings(settings)
    case.mkdir(parents=True)
    (drag_x, drag_y), (lift_x, lift_y) = flow_directions(settings.alpha_deg)
    ux, uy = SPEED_M_S * drag_x, SPEED_M_S * drag_y
    transport = f"transportModel Newtonian;\nnu [0 2 -1 0 0 0 0] {VISCOSITY_M2_S:.12e};"
    control = CONTROL.format(
        iterations=settings.iterations,
        lift_x=lift_x,
        lift_y=lift_y,
        drag_x=drag_x,
        drag_y=drag_y,
        speed=SPEED_M_S,
        chord=CHORD_M,
        area=CHORD_M * SPAN_M,
    )
    write_dictionary(case, "0/U", "volVectorField", VELOCITY.format(ux=ux, uy=uy))
    write_dictionary(case, "0/p", "volScalarField", PRESSURE)
    write_dictionary(case, "0/k", "volScalarField", TURBULENT_K.format(k_inf=FREESTREAM_K))
    write_dictionary(case, "0/omega", "volScalarField", TURBULENT_OMEGA.format(omega_inf=FREESTREAM_OMEGA))
    write_dictionary(case, "0/nut", "volScalarField", TURBULENT_NUT)
    write_dictionary(case, "constant/transportProperties", "dictionary", transport)
    write_dictionary(case, "constant/turbulenceProperties", "dictionary", TURBULENCE_PROPERTIES)
    write_dictionary(case, "system/blockMeshDict", "dictionary", build_block_mesh(settings))
    write_dictionary(case, "system/controlDict", "dictionary", control)
    write_dictionary(case, "system/fvSchemes", "dictionary", SCHEMES)
    write_dictionary(case, "system/fvSolution", "dictionary", SOLUTION)
    (case / SETTINGS_FILE).write_text(json.dumps(asdict(settings), indent=2) + "\n")


def container_command(case, name, image, wall_s):
    architecture = "arm64" if platform.machine().lower() in ("arm64", "aarch64") else "amd64"
    return [
        "docker", "run", "--rm", "--pull=never", "--name", name,
        "--platform", f"linux/{architecture}", "--init", "--network=none", "--read-only",
        "--cap-drop=ALL", "--security-opt=no-new-privileges", "--pids-limit=64",
        "--cpus=1", "--memory=2g", "--memory-swap=2g",
        "--user", f"{os.getuid()}:{os.getgid()}", "--workdir=/work",
        "--env=HOME=/tmp", "--env=LC_ALL=C",
        "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=32m",
        "--mount", f"type=bind,source={case.resolve()},target=/work",
        "--entrypoint=/bin/bash", image,
        "-c", 'exec timeout --kill-after=1s "$1" /bin/bash -ec "$2"', "isogaze", f"{wall_s}s", SCRIPT,
    ]


def solve(case, settings, wall_s):
    name = f"isogaze-naca0012-{uuid.uuid4().hex}"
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
        raise AirfoilError("the Docker CLI was not found on PATH") from error
    except BaseException as error:
        subprocess.run(["docker", "rm", "--force", name], capture_output=True)
        if isinstance(error, subprocess.TimeoutExpired):
            raise AirfoilError(f"the solve did not stop within {wall_s} s") from error
        raise
    if code == WRONG_VERSION:
        raise AirfoilError("the image does not contain OpenFOAM 2412")
    if code == TIMED_OUT:
        raise AirfoilError(f"the solve needs more than {wall_s} s")
    if code:
        tail = "\n".join(log_path.read_text(errors="replace").splitlines()[-20:])
        raise AirfoilError(f"the solver container exited with {code}:\n{tail}")


def read_residuals(log, iterations):
    *_, last = re.split(r"^Time = ", log, flags=re.MULTILINE)
    lines = last.splitlines()
    if lines[:1] != [str(iterations)] or "End" not in lines:
        raise AirfoilError(f"the log does not show all {iterations} iterations and a normal end")
    if not re.search(r"^Mesh OK\.$", log, re.MULTILINE):
        raise AirfoilError("checkMesh did not accept the mesh")
    final = dict(re.findall(r"Solving for (\w+), Initial residual = ([^\s,]+)", last))
    missing = [field for field in SOLVED_FIELDS if field not in final]
    if missing:
        raise AirfoilError(f"the log has no residual for {', '.join(missing)}")
    return {field: float(final[field]) for field in SOLVED_FIELDS}


def read_force_coefficients(case, settings):
    path = case / COEFFICIENTS_PATH
    if not path.is_file():
        raise AirfoilError(f"missing aerodynamic coefficient file {path}")
    columns = None
    rows = []
    for raw_line in path.read_text().splitlines():
        line = raw_line.strip()
        if not line:
            continue
        if line.startswith("#"):
            tokens = line.lstrip("#").split()
            if {"Time", "Cl", "Cd"}.issubset(tokens):
                columns = {name: index for index, name in enumerate(tokens)}
            continue
        if columns is None:
            raise AirfoilError(f"{path} has data before a column header with Time, Cl and Cd")
        values = [float(token) for token in line.split()]
        required = max(columns["Time"], columns["Cl"], columns["Cd"]) + 1
        if len(values) < required or not all(map(math.isfinite, (values[columns["Time"]], values[columns["Cl"]], values[columns["Cd"]]))):
            raise AirfoilError(f"{path} must hold finite Time, Cl and Cd values on each line")
        rows.append((values[columns["Time"]], values[columns["Cl"]], values[columns["Cd"]]))
    if columns is None:
        raise AirfoilError(f"{path} has no column header with Time, Cl and Cd")
    if len(rows) < settings.window:
        raise AirfoilError(f"{path} has {len(rows)} rows, fewer than window {settings.window}")
    if any(curr[0] <= prev[0] for prev, curr in zip(rows, rows[1:])):
        raise AirfoilError(f"{path} must have strictly increasing Time values")
    if abs(rows[-1][0] - settings.iterations) > 1e-9:
        raise AirfoilError(f"{path} ends at time {rows[-1][0]}, not {settings.iterations}")
    tail = rows[-settings.window :]
    lifts = [row[1] for row in tail]
    drags = [row[2] for row in tail]
    if min(drags) <= 0.0:
        raise AirfoilError(f"{path} has non-positive drag coefficient {min(drags)}")
    measured_lift = UncertainValue.from_range(min(lifts), max(lifts))
    measured_drag = UncertainValue.from_range(min(drags), max(drags))
    if measured_lift is None or measured_drag is None:
        raise AirfoilError(f"{path} produced invalid lift or drag uncertainty ranges")
    return measured_lift, measured_drag


def read_case(case):
    settings = Settings(**json.loads((case / SETTINGS_FILE).read_text()))
    validate_settings(settings)
    residuals = read_residuals((case / LOG_FILE).read_text(errors="replace"), settings.iterations)
    measured_lift, measured_drag = read_force_coefficients(case, settings)
    verification = verify_nasa_tmr_sstm(settings.alpha_deg, measured_lift, measured_drag)
    if verification is None:
        raise AirfoilError(f"coefficients at alpha = {settings.alpha_deg} deg cannot be verified")
    residuals_converged = all(
        math.isfinite(residual) and residual <= RESIDUAL_LIMIT for residual in residuals.values()
    )
    coefficients_settled = (
        measured_lift.uncertainty <= LIFT_SPREAD_LIMIT
        and measured_drag.uncertainty <= DRAG_SPREAD_LIMIT
    )
    converged = residuals_converged and coefficients_settled
    report = {
        "benchmark": "naca0012_nasa_tmr_sstm",
        "settings": asdict(settings),
        "residual_limit": RESIDUAL_LIMIT,
        "final_residuals": residuals,
        "lift_spread_limit": LIFT_SPREAD_LIMIT,
        "drag_spread_limit": DRAG_SPREAD_LIMIT,
        "coefficients_settled": coefficients_settled,
        "converged": converged,
        "verification": asdict(verification),
        "passed": converged and verification.passed,
    }
    (case / REPORT_FILE).write_text(json.dumps(report, indent=2) + "\n")
    return report


def positive(text):
    value = int(text)
    if value < 1:
        raise argparse.ArgumentTypeError("must be at least 1")
    return value


def far_field(text):
    value = float(text)
    if not math.isfinite(value) or value < MIN_FAR_FIELD_CHORDS:
        raise argparse.ArgumentTypeError(f"must be at least {MIN_FAR_FIELD_CHORDS}")
    return value


def parse_arguments(words):
    parser = argparse.ArgumentParser(description="NACA 0012 NASA TMR SSTm validation on the pinned OpenFOAM 2412 image")
    commands = parser.add_subparsers(dest="command", required=True)
    write = commands.add_parser("write", help="write the solver input into a new directory")
    run = commands.add_parser("run", help="write the input, solve it in Docker and compare lift and drag")
    read = commands.add_parser("read", help="compare lift and drag of a solved case")
    for command in (write, run, read):
        command.add_argument("case", type=Path)
    for command in (write, run):
        command.add_argument("--alpha", type=int, choices=ANGLES_DEG, default=Settings.alpha_deg)
        command.add_argument("--refinement", type=int, choices=(1, 2, 4), default=Settings.refinement)
        command.add_argument("--iterations", type=positive, default=Settings.iterations)
        command.add_argument("--window", type=positive, default=Settings.window)
        command.add_argument("--far-field", type=far_field, default=Settings.far_field_chords)
    run.add_argument("--wall-seconds", type=positive, default=3600)
    return parser.parse_args(words)


def main(words=None):
    arguments = parse_arguments(words)
    case = arguments.case
    try:
        if arguments.command != "read":
            settings = Settings(
                alpha_deg=arguments.alpha,
                refinement=arguments.refinement,
                iterations=arguments.iterations,
                window=arguments.window,
                far_field_chords=arguments.far_field,
            )
            write_case(case, settings)
            if arguments.command == "write":
                print(case)
                return 0
            solve(case, settings, arguments.wall_seconds)
        report = read_case(case)
    except (AirfoilError, OSError, ValueError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    print(json.dumps(report, indent=2))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    sys.exit(main())
