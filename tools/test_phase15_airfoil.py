import contextlib
import io
import json
import math
import re
import subprocess
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase, main, mock

import phase15_airfoil as airfoil

ITERATIONS = 40
WINDOW = 10
LOG = """End
Mesh OK.
End
Time = 39
smoothSolver:  Solving for Ux, Initial residual = 0.5, Final residual = 1e-3, No Iterations 2
Time = 40
smoothSolver:  Solving for Ux, Initial residual = 1e-07, Final residual = 1e-9, No Iterations 2
smoothSolver:  Solving for Uy, Initial residual = 2e-07, Final residual = 1e-9, No Iterations 2
GAMG:  Solving for p, Initial residual = {pressure}, Final residual = 1e-9, No Iterations 3
smoothSolver:  Solving for k, Initial residual = 3e-07, Final residual = 1e-9, No Iterations 2
smoothSolver:  Solving for omega, Initial residual = {omega}, Final residual = 1e-9, No Iterations 2
End
"""


def write_solution(
    case,
    alpha_deg=10,
    cl=None,
    cd=None,
    cl_spread=0.0,
    cd_spread=0.0,
    pressure="3e-07",
    omega="4e-07",
    steps=ITERATIONS,
    header="# Time\tCd\tCs\tCl\tCmRoll\tCmPitch\tCmYaw",
):
    reference = airfoil.nasa_tmr_sstm_reference(alpha_deg)
    lift_mid = reference.lift.value if cl is None else cl
    drag_mid = reference.drag.value if cd is None else cd
    (case / airfoil.LOG_FILE).write_text(LOG.format(pressure=pressure, omega=omega))
    path = case / airfoil.COEFFICIENTS_PATH
    path.parent.mkdir(parents=True, exist_ok=True)
    lines = ["# Force coefficients", header]
    for step in range(1, steps + 1):
        sign = 1.0 if step % 2 == 0 else -1.0
        cl_value = lift_mid + sign * cl_spread
        cd_value = drag_mid + sign * cd_spread
        lines.append(f"{step}\t{cd_value:.10f}\t0.0\t{cl_value:.10f}\t0.0\t0.0\t0.0")
    path.write_text("\n".join(lines) + "\n")


class AirfoilValidationTest(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.case = Path(folder.name) / "case"

    def solved(self, alpha_deg=10, window=WINDOW, **solution):
        settings = airfoil.Settings(alpha_deg=alpha_deg, iterations=ITERATIONS, window=window)
        airfoil.write_case(self.case, settings)
        write_solution(self.case, alpha_deg=alpha_deg, **solution)
        return self.case

    def command(self, *words):
        output, errors = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
            code = airfoil.main([str(word) for word in words])
        return code, output.getvalue(), errors.getvalue()

    def test_nasa_tmr_sstm_references_match_core_library(self):
        for angle in airfoil.ANGLES_DEG:
            codes = airfoil.nasa_tmr_sstm_code_results(angle)
            for cl, cd in (
                (codes.cfl3d_cl, codes.cfl3d_cd),
                (codes.fun3d_cl, codes.fun3d_cd),
                (codes.nts_cl, codes.nts_cd),
            ):
                verification = airfoil.verify_nasa_tmr_sstm(
                    angle,
                    airfoil.UncertainValue.new(cl, 0.0),
                    airfoil.UncertainValue.new(cd, 0.0),
                )
                self.assertTrue(verification.passed)
                self.assertEqual(verification.source, airfoil.NASA_TMR_2DN00_SSTM)

        ref10 = airfoil.nasa_tmr_sstm_reference(10)
        self.assertAlmostEqual(ref10.lift.lower_bound(), 1.0765, delta=1e-12)
        self.assertAlmostEqual(ref10.lift.upper_bound(), 1.0840, delta=1e-12)
        self.assertAlmostEqual(ref10.drag.lower_bound(), 0.01236, delta=1e-12)
        self.assertAlmostEqual(ref10.drag.upper_bound(), 0.01253, delta=1e-12)

        rss = airfoil.verify_airfoil_reference(
            ref10,
            airfoil.UncertainValue.new(1.085, 0.004),
            airfoil.UncertainValue.new(0.01245, 0.0),
        )
        self.assertAlmostEqual(rss.lift.combined_uncertainty, math.hypot(0.00375, 0.004), delta=1e-12)
        self.assertTrue(rss.passed)

        outside = airfoil.verify_nasa_tmr_sstm(
            10,
            airfoil.UncertainValue.new(1.095, 0.0),
            airfoil.UncertainValue.new(0.01245, 0.0),
        )
        self.assertFalse(outside.passed)

        for invalid in (math.nan, math.inf, -math.inf):
            self.assertIsNone(airfoil.UncertainValue.new(invalid, 0.01))
            self.assertIsNone(airfoil.UncertainValue.new(1.0, invalid))
            self.assertIsNone(airfoil.nasa_tmr_sstm_reference(invalid))
        self.assertIsNone(airfoil.UncertainValue.new(1.0, -0.001))
        self.assertIsNone(airfoil.UncertainValue.from_range(2.0, 1.0))
        self.assertIsNone(airfoil.nasa_tmr_sstm_reference(5))
        self.assertIsNone(
            airfoil.verify_nasa_tmr_sstm(
                10,
                airfoil.UncertainValue.new(1.08, 0.0),
                airfoil.UncertainValue.new(-0.01, 0.0),
            )
        )

    def test_image_is_the_one_the_pipeline_pins(self):
        self.assertIn(
            airfoil.IMAGE,
            (Path(airfoil.__file__).parents[1] / "crates/isogaze-pipeline/src/lib.rs").read_text(),
        )

    def test_naca0012_profile_is_closed_and_twelve_percent_thick(self):
        self.assertEqual(airfoil.naca0012_half_thickness(0.0), 0.0)
        self.assertAlmostEqual(airfoil.naca0012_half_thickness(1.0), 0.0, delta=1e-12)
        self.assertAlmostEqual(2.0 * airfoil.naca0012_half_thickness(0.3), 0.11894, delta=1e-4)
        for bad in (-0.1, 1.1, math.nan):
            with self.assertRaises(ValueError):
                airfoil.naca0012_half_thickness(bad)

    def test_written_case_has_balanced_dictionaries_proper_far_field_and_force_coeffs(self):
        code, _, _ = self.command(
            "write",
            self.case,
            "--alpha", 10,
            "--refinement", 2,
            "--iterations", ITERATIONS,
            "--window", WINDOW,
            "--far-field", 500,
        )
        self.assertEqual(code, 0)
        for path in [*self.case.glob("0/*"), *self.case.glob("constant/*"), *self.case.glob("system/*")]:
            text = path.read_text()
            self.assertEqual(text.count("{"), text.count("}"), path)
            self.assertEqual(text.count("("), text.count(")"), path)
        mesh = (self.case / "system/blockMeshDict").read_text()
        self.assertEqual(
            re.findall(r"\) \((\d+ \d+ 1)\) simpleGrading", mesh),
            ["80 440 1", "120 440 1", "80 440 1", "120 440 1", "440 440 1", "440 440 1"],
        )
        self.assertIn("501.0000000000 500.0000000000", mesh)
        self.assertIn("-499.0000000000 0.0000000000", mesh)
        self.assertIn("airfoil", mesh)
        self.assertIn("farField", mesh)
        self.assertIn("polyLine 0 1", mesh)
        self.assertIn("arc 5 6", mesh)
        control = (self.case / "system/controlDict").read_text()
        self.assertIn("type forceCoeffs;", control)
        self.assertIn("endTime 40;", control)
        drag, lift = airfoil.flow_directions(10)
        self.assertAlmostEqual(drag[0] * lift[0] + drag[1] * lift[1], 0.0, delta=1e-12)
        self.assertIn(f"dragDir ({drag[0]:.12g} {drag[1]:.12g} 0);", control)
        self.assertIn(f"liftDir ({lift[0]:.12g} {lift[1]:.12g} 0);", control)
        self.assertIn("freestreamVelocity", (self.case / "0/U").read_text())
        self.assertIn("freestreamPressure", (self.case / "0/p").read_text())
        self.assertIn("nutUSpaldingWallFunction", (self.case / "0/nut").read_text())
        self.assertIn("kOmegaSST", (self.case / "constant/turbulenceProperties").read_text())
        schemes = (self.case / "system/fvSchemes").read_text()
        self.assertIn("default cellLimited Gauss linear 1;", schemes)
        self.assertIn("wallDist { method meshWave; }", schemes)
        solution = (self.case / "system/fvSolution").read_text()
        self.assertIn("smoother DICGaussSeidel;", solution)
        self.assertIn("consistent no;", solution)
        self.assertIn("nNonOrthogonalCorrectors 2;", solution)
        self.assertIn("fields { p 0.2; }", solution)
        self.assertIn("equations { U 0.5; k 0.5; omega 0.5; }", solution)

    def test_nasa_sstm_coefficients_pass_at_all_published_angles(self):
        for angle in airfoil.ANGLES_DEG:
            with self.subTest(angle), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, output, _ = self.command("read", self.solved(alpha_deg=angle))
                report = json.loads(output)
                self.assertEqual(code, 0)
                self.assertEqual(report, json.loads((self.case / airfoil.REPORT_FILE).read_text()))
                self.assertTrue(report["passed"])
                self.assertTrue(report["converged"])
                self.assertEqual(report["verification"]["alpha_deg"], float(angle))

    def test_wrong_lift_or_drag_fails_the_benchmark(self):
        for label, overrides in (("lift", {"cl": 1.12}), ("drag", {"cd": 0.015})):
            with self.subTest(label), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, output, _ = self.command("read", self.solved(**overrides))
                report = json.loads(output)
                self.assertEqual(code, 1)
                self.assertFalse(report["passed"])
                self.assertFalse(report["verification"][label]["within_uncertainty"])

    def test_unconverged_residuals_or_oscillating_coefficients_fail(self):
        for label, overrides in (
            ("pressure", {"pressure": "1e-03"}),
            ("omega", {"omega": "nan"}),
            ("lift_oscillation", {"cl_spread": 0.005}),
            ("drag_oscillation", {"cd_spread": 0.0005}),
        ):
            with self.subTest(label), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, output, _ = self.command("read", self.solved(**overrides))
                report = json.loads(output)
                self.assertEqual((code, report["converged"], report["passed"]), (1, False, False))

    def test_unusable_results_are_refused(self):
        cases = {
            "non-positive drag": {"cd": -0.001},
            "finite": {"cl": math.nan},
            "ends at time": {"steps": ITERATIONS - 1},
            "fewer than window": {"steps": WINDOW - 1},
            "column header": {"header": "# Time\tFx\tFy"},
        }
        for reason, solution in cases.items():
            with self.subTest(reason), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, _, errors = self.command("read", self.solved(**solution))
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)
                self.assertFalse((self.case / airfoil.REPORT_FILE).exists())

    def test_interrupted_log_and_rejected_mesh_are_refused(self):
        removals = (
            ("No Iterations 2\nEnd\n", "normal end"),
            ("Time = 40\n", "normal end"),
            ("Mesh OK.\n", "checkMesh"),
            ("Solving for omega", "omega"),
        )
        for removed, reason in removals:
            with self.subTest(removed), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                log = self.solved() / airfoil.LOG_FILE
                log.write_text(log.read_text().replace(removed, ""))
                code, _, errors = self.command("read", self.case)
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)

    def test_run_solves_the_written_case_in_the_pinned_image(self):
        def docker(command, stdout, **_):
            self.assertTrue((self.case / "system/blockMeshDict").is_file())
            self.assertIn(airfoil.IMAGE, command)
            self.assertIn("--pull=never", command)
            self.assertIn(f"type=bind,source={self.case.resolve()},target=/work", command)
            write_solution(self.case, alpha_deg=15)
            return CompletedProcess(command, 0)

        with mock.patch.object(subprocess, "run", docker):
            code, output, _ = self.command(
                "run", self.case, "--alpha", 15, "--iterations", ITERATIONS, "--window", WINDOW
            )
        self.assertEqual(code, 0)
        self.assertTrue(json.loads(output)["passed"])

    def test_run_reports_an_engine_that_is_missing_wrong_or_slow(self):
        outcomes = {
            "not found on PATH": FileNotFoundError(),
            "does not contain OpenFOAM 2412": CompletedProcess([], airfoil.WRONG_VERSION),
            "needs more than 3600 s": CompletedProcess([], airfoil.TIMED_OUT),
            "exited with 125": CompletedProcess([], 125),
        }
        for reason, outcome in outcomes.items():
            with self.subTest(reason), TemporaryDirectory() as folder:
                with mock.patch.object(subprocess, "run", side_effect=[outcome]):
                    code, _, errors = self.command("run", Path(folder) / "case")
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)

    def test_stuck_container_is_removed(self):
        with mock.patch.object(subprocess, "run") as docker:
            docker.side_effect = [subprocess.TimeoutExpired("docker", 1), CompletedProcess([], 0)]
            code, _, errors = self.command("run", self.case)
        started, removed = (call.args[0] for call in docker.call_args_list)
        self.assertEqual(code, 2)
        self.assertIn("did not stop", errors)
        self.assertEqual(removed, ["docker", "rm", "--force", started[started.index("--name") + 1]])

    def test_an_existing_directory_is_never_overwritten(self):
        self.case.mkdir()
        code, _, _ = self.command("write", self.case)
        self.assertEqual(code, 2)
        self.assertEqual(list(self.case.iterdir()), [])

    def test_window_larger_than_iterations_is_refused(self):
        code, _, errors = self.command("write", self.case, "--iterations", 20, "--window", 30)
        self.assertEqual(code, 2)
        self.assertIn("averaging window", errors)
        self.assertFalse(self.case.exists())


if __name__ == "__main__":
    main()
