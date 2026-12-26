import contextlib
import io
import json
import math
import re
import subprocess
from dataclasses import asdict, replace
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase, main, mock

import phase15_step as step

ITERATIONS = 40
LOG = """End
Mesh OK.
End
Time = 39
smoothSolver:  Solving for Ux, Initial residual = 0.5, Final residual = 1e-3, No Iterations 2
Time = 40
smoothSolver:  Solving for Ux, Initial residual = 1e-07, Final residual = 1e-9, No Iterations 2
smoothSolver:  Solving for Uy, Initial residual = 2e-07, Final residual = 1e-9, No Iterations 2
GAMG:  Solving for p, Initial residual = {pressure}, Final residual = 1e-9, No Iterations 3
smoothSolver:  Solving for omega, Initial residual = {omega}, Final residual = 1e-9, No Iterations 2
smoothSolver:  Solving for k, Initial residual = 4e-07, Final residual = 1e-9, No Iterations 2
End
"""


def driver_seegmiller_stress(reattachment_over_h=6.26):
    reattachment_x = reattachment_over_h * step.STEP_HEIGHT_M
    corner_x = 0.25 * step.STEP_HEIGHT_M
    scale = 0.5 * step.SPEED_M_S**2

    def stress(position):
        if position < corner_x:
            signed_cf = 0.0004
        else:
            signed_cf = 0.001 * (position - reattachment_x) / step.STEP_HEIGHT_M
        return -signed_cf * scale

    return stress


def write_solution(
    case,
    stress=None,
    pressure="3e-07",
    omega="5e-07",
    faces=step.RECIRC_CELLS + step.OUTLET_CELLS,
    positions=None,
):
    if stress is None:
        stress = driver_seegmiller_stress()
    (case / step.LOG_FILE).write_text(LOG.format(pressure=pressure, omega=omega))
    folder = case / f"postProcessing/bottomShear/{ITERATIONS}"
    folder.mkdir(parents=True)
    if positions is None:
        positions = [(index + 0.5) * step.DOWNSTREAM_M / faces for index in range(faces)]
    rows = [f"{position} 0 0.005 {stress(position)} 1e-9 0" for position in positions]
    header = f"# wallShearStress  FACE_DATA {len(positions)}\n# x y z  wallShearStress_x wallShearStress_y wallShearStress_z"
    (folder / "wallShearStress_bottomWall.raw").write_text("\n".join([header, *rows]) + "\n")


class BackwardStepTest(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.case = Path(folder.name) / "case"

    def solved(self, **solution):
        step.write_case(self.case, step.Settings(iterations=ITERATIONS))
        write_solution(self.case, **solution)
        return self.case

    def command(self, *words):
        output, errors = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
            code = step.main([str(word) for word in words])
        return code, output.getvalue(), errors.getvalue()

    def test_comparison_gives_the_same_answers_as_the_core_library(self):
        h = step.STEP_HEIGHT_M
        exact = step.verify_backward_step(h, 6.26 * h)
        self.assertEqual(exact.reference, step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE)
        self.assertTrue(exact.passed)
        self.assertLess(exact.absolute_error, 1e-12)
        self.assertLess(exact.relative_error, 1e-12)
        self.assertTrue(step.verify_backward_step(h, 6.17 * h).passed)
        self.assertTrue(step.verify_backward_step(h, 6.35 * h).passed)
        self.assertFalse(step.verify_backward_step(h, 6.15 * h).passed)
        self.assertFalse(step.verify_backward_step(h, 6.37 * h).passed)
        zero = step.verify_backward_step(h, 0.0)
        self.assertFalse(zero.passed)
        self.assertEqual(zero.measured_reattachment_over_step_height, 0.0)

        samples = [
            (0.0 * h, 0.0004),
            (0.5 * h, -0.0008),
            (6.0 * h, -0.00026),
            (6.5 * h, 0.00024),
            (8.0 * h, 0.0012),
        ]
        result = step.verify_backward_step_wall_shear(h, samples)
        self.assertTrue(result.passed)
        self.assertAlmostEqual(result.measured_reattachment_over_step_height, 6.26, delta=1e-12)

        exact_zero = [(6.0 * h, -0.0002), (6.26 * h, 0.0), (7.0 * h, 0.0005)]
        self.assertAlmostEqual(step.reattachment_from_wall_shear(exact_zero), 6.26 * h, delta=1e-15)

        short_bubble = [(0.0, -0.001), (5.5 * h, -0.0003), (6.1 * h, 0.0003)]
        failed = step.verify_backward_step_wall_shear(h, short_bubble)
        self.assertFalse(failed.passed)
        self.assertAlmostEqual(failed.measured_reattachment_over_step_height, 5.8, delta=1e-12)

        for invalid in (math.nan, math.inf, -math.inf, -1.0):
            self.assertIsNone(step.verify_backward_step(invalid, 0.08))
            self.assertIsNone(step.verify_backward_step(h, invalid))
        self.assertIsNone(step.verify_backward_step(0.0, 0.08))
        self.assertIsNone(step.verify_backward_step(1e-308, 1e10))

        invalid_references = (
            replace(step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE, citation=""),
            replace(step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE, reynolds_step_height=0.0),
            replace(step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE, expansion_ratio=1.0),
            replace(step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE, reattachment_over_step_height=0.0),
            replace(step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE, uncertainty_over_step_height=-0.05),
            replace(step.DRIVER_SEEGMILLER_1985_ZERO_DEGREE, top_wall_divergence_deg=math.nan),
        )
        for reference in invalid_references:
            self.assertIsNone(step.verify_backward_step_against(reference, h, 6.26 * h))

        for bad_samples in (
            [],
            [(0.0, -0.1)],
            [(-0.1, -0.1), (1.0, 0.1)],
            [(1.0, -0.1), (1.0, 0.1)],
            [(2.0, -0.1), (1.0, 0.1)],
            [(0.0, math.nan), (1.0, 0.1)],
            [(0.0, 0.1), (1.0, 0.2)],
            [(0.0, -0.2), (1.0, -0.1)],
        ):
            self.assertIsNone(step.reattachment_from_wall_shear(bad_samples))

    def test_image_is_the_one_the_pipeline_pins(self):
        self.assertIn(step.IMAGE, (Path(step.__file__).parents[1] / "crates/isogaze-pipeline/src/lib.rs").read_text())

    def test_geometry_and_analytical_inlet_are_traceable_and_physical(self):
        self.assertAlmostEqual(step.OUTLET_HEIGHT_M / step.INLET_HEIGHT_M, 1.125, delta=1e-12)
        self.assertAlmostEqual(step.SPEED_M_S * step.STEP_HEIGHT_M / step.VISCOSITY_M2_S, 36_000.0, delta=1e-9)
        spec = step.inlet_specification()
        self.assertFalse(spec.measured_data)
        self.assertEqual(spec.kind, "analytical_power_law_equilibrium")
        self.assertAlmostEqual(spec.station_over_step_height, -4.0, delta=1e-12)
        self.assertAlmostEqual(spec.boundary_layer_over_step_height, 1.5, delta=1e-12)
        self.assertAlmostEqual(spec.power_law_exponent, 1.0 / 7.0, delta=1e-12)
        self.assertAlmostEqual(spec.momentum_thickness_reynolds, 5250.0, delta=1e-9)
        self.assertEqual(spec.reference_momentum_thickness_reynolds, 5000.0)
        self.assertGreater(spec.freestream_k_m2_s2, 0.0)
        self.assertGreater(spec.freestream_omega_1_s, 0.0)
        self.assertIn("not digitized experimental data", spec.basis)

        profile = step.analytical_inlet_profile()
        self.assertEqual(len(profile), 2 * spec.sample_count_per_wall)
        ys = [row[0] for row in profile]
        self.assertAlmostEqual(ys[0], step.STEP_HEIGHT_M, delta=1e-12)
        self.assertAlmostEqual(ys[-1], step.OUTLET_HEIGHT_M, delta=1e-12)
        self.assertTrue(all(y1 > y0 for y0, y1 in zip(ys, ys[1:])))
        self.assertEqual(profile[0][1], 0.0)
        self.assertEqual(profile[-1][1], 0.0)
        self.assertAlmostEqual(profile[spec.sample_count_per_wall - 1][1], step.SPEED_M_S, delta=1e-12)
        self.assertAlmostEqual(profile[spec.sample_count_per_wall][1], step.SPEED_M_S, delta=1e-12)
        for lower, upper in zip(profile[: spec.sample_count_per_wall], reversed(profile[spec.sample_count_per_wall :])):
            self.assertAlmostEqual(lower[1], upper[1], delta=1e-12)
            self.assertAlmostEqual(lower[2], upper[2], delta=1e-12)
            self.assertAlmostEqual(lower[3], upper[3], delta=1e-12)
        for _, u, k, omega in profile:
            self.assertTrue(all(map(math.isfinite, (u, k, omega))))
            self.assertGreater(k, 0.0)
            self.assertGreater(omega, 0.0)

    def test_written_dictionaries_are_balanced_and_configure_sst_and_refinement(self):
        code, _, _ = self.command("write", self.case, "--refinement", 2, "--iterations", ITERATIONS)
        self.assertEqual(code, 0)
        for path in [*self.case.glob("0/*"), *self.case.glob("constant/*"), *self.case.glob("system/*")]:
            text = path.read_text()
            self.assertEqual(text.count("{"), text.count("}"), path)
            self.assertEqual(text.count("("), text.count(")"), path)
        mesh = (self.case / "system/blockMeshDict").read_text()
        self.assertEqual(
            re.findall(r"\) \((\d+ \d+ 1)\) simpleGrading", mesh),
            ["48 128 1", "192 64 1", "192 128 1", "128 64 1", "128 128 1"],
        )
        self.assertIn("RASModel kOmegaSST;", (self.case / "constant/turbulenceProperties").read_text())
        schemes = (self.case / "system/fvSchemes").read_text()
        self.assertIn("default Gauss linear;", schemes)
        self.assertIn("div(phi,U) bounded Gauss linearUpwindV grad(U);", schemes)
        self.assertIn("div(phi,k) bounded Gauss upwind;", schemes)
        self.assertIn("div(phi,omega) bounded Gauss upwind;", schemes)
        self.assertNotIn("limitedLinear", schemes)
        self.assertIn("wallDist { method meshWave; }", schemes)
        solution = (self.case / "system/fvSolution").read_text()
        self.assertIn("consistent no;", solution)
        self.assertIn("fields { p 0.3; }", solution)
        self.assertIn("equations { U 0.5; k 0.5; omega 0.5; }", solution)
        for field in ("0/U", "0/k", "0/omega"):
            self.assertIn("type fixedProfile;", (self.case / field).read_text())
        self.assertIn("endTime 40;", (self.case / "system/controlDict").read_text())
        self.assertEqual(json.loads((self.case / step.INLET_FILE).read_text()), asdict(step.inlet_specification()))

    def test_signed_wall_shear_reattachment_passes_including_corner_eddy(self):
        code, output, _ = self.command("read", self.solved())
        report = json.loads(output)
        self.assertEqual(code, 0)
        self.assertEqual(report, json.loads((self.case / step.REPORT_FILE).read_text()))
        self.assertEqual(report["benchmark"], "backward_facing_step")
        self.assertEqual(report["inlet"], asdict(step.inlet_specification()))
        self.assertFalse(report["inlet"]["measured_data"])
        self.assertAlmostEqual(report["measured_reattachment_over_step_height"], 6.26, delta=1e-12)
        self.assertLess(report["absolute_error"], 1e-12)
        self.assertTrue(report["reattachment_passed"])
        self.assertTrue(report["passed"])

    def test_read_marks_missing_inlet_provenance_as_unrecorded(self):
        case = self.solved()
        (case / step.INLET_FILE).unlink()
        code, output, _ = self.command("read", case)
        report = json.loads(output)
        self.assertEqual(code, 0)
        self.assertEqual(report["inlet"], {"kind": "unrecorded", "measured_data": False})

    def test_wrong_reattachment_fails_the_benchmark(self):
        code, output, _ = self.command("read", self.solved(stress=driver_seegmiller_stress(5.8)))
        report = json.loads(output)
        self.assertEqual(code, 1)
        self.assertAlmostEqual(report["measured_reattachment_over_step_height"], 5.8, delta=1e-12)
        self.assertFalse(report["reattachment_passed"])
        self.assertFalse(report["passed"])

    def test_unconverged_solution_fails_even_when_reattachment_agrees(self):
        for params in ({"pressure": "1e-03"}, {"omega": "1e-03"}, {"pressure": "nan"}):
            with self.subTest(params), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, output, _ = self.command("read", self.solved(**params))
                report = json.loads(output)
                self.assertEqual((code, report["converged"], report["passed"]), (1, False, False))

    def test_unusable_results_are_refused(self):
        cases = {
            "crossing": {"stress": lambda x: -1.0},
            "finite": {"stress": lambda x: math.nan},
            "faces": {"faces": step.RECIRC_CELLS + step.OUTLET_CELLS - 1},
            "outside": {
                "positions": [
                    0.0 if index == 0 else (index + 0.5) * step.DOWNSTREAM_M / (step.RECIRC_CELLS + step.OUTLET_CELLS)
                    for index in range(step.RECIRC_CELLS + step.OUTLET_CELLS)
                ]
            },
        }
        for reason, solution in cases.items():
            with self.subTest(reason), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, _, errors = self.command("read", self.solved(**solution))
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)
                self.assertFalse((self.case / step.REPORT_FILE).exists())

    def test_interrupted_log_and_rejected_mesh_are_refused(self):
        removals = (
            ("2\nEnd\n", "normal end"),
            ("Time = 40\n", "normal end"),
            ("Mesh OK.\n", "checkMesh"),
            ("smoothSolver:  Solving for omega, Initial residual = 5e-07, Final residual = 1e-9, No Iterations 2\n", "omega"),
        )
        for removed, reason in removals:
            with self.subTest(removed), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                log = self.solved() / step.LOG_FILE
                log.write_text(log.read_text().replace(removed, ""))
                code, _, errors = self.command("read", self.case)
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)

    def test_run_solves_the_written_case_in_the_pinned_image(self):
        def docker(command, stdout, **_):
            self.assertTrue((self.case / "system/blockMeshDict").is_file())
            self.assertIn(step.IMAGE, command)
            self.assertIn("--pull=never", command)
            self.assertIn(f"type=bind,source={self.case.resolve()},target=/work", command)
            write_solution(self.case)
            return CompletedProcess(command, 0)

        with mock.patch.object(subprocess, "run", docker):
            code, output, _ = self.command("run", self.case, "--iterations", ITERATIONS)
        self.assertEqual(code, 0)
        self.assertTrue(json.loads(output)["passed"])

    def test_run_reports_an_engine_that_is_missing_wrong_or_slow(self):
        outcomes = {
            "not found on PATH": FileNotFoundError(),
            "does not contain OpenFOAM 2412": CompletedProcess([], step.WRONG_VERSION),
            "needs more than 1800 s": CompletedProcess([], step.TIMED_OUT),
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


if __name__ == "__main__":
    main()
