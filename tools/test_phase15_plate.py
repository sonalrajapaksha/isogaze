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

import phase15_plate as plate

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
End
"""


def blasius_stress(position):
    return -0.5 * 0.664 / math.sqrt(position * plate.REYNOLDS_LENGTH)


def write_solution(case, stress=blasius_stress, pressure="3e-07", faces=plate.PLATE_CELLS):
    (case / plate.LOG_FILE).write_text(LOG.format(pressure=pressure))
    folder = case / f"postProcessing/plateShear/{ITERATIONS}"
    folder.mkdir(parents=True)
    positions = [(index + 0.5) / faces for index in range(faces)]
    rows = [f"{position} 0 0.005 {stress(position)} 1e-9 0" for position in positions]
    header = f"# wallShearStress  FACE_DATA {faces}\n# x y z  wallShearStress_x wallShearStress_y wallShearStress_z"
    (folder / "wallShearStress_plate.raw").write_text("\n".join([header, *rows]) + "\n")


class FlatPlateTest(TestCase):
    def setUp(self):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.case = Path(folder.name) / "case"

    def solved(self, **solution):
        plate.write_case(self.case, plate.Settings(iterations=ITERATIONS))
        write_solution(self.case, **solution)
        return self.case

    def command(self, *words):
        output, errors = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
            code = plate.main([str(word) for word in words])
        return code, output.getvalue(), errors.getvalue()

    def test_comparison_gives_the_same_answers_as_the_core_library(self):
        result = plate.verify_flat_plate(10_000, 2 * 0.332057336 / 100, 0.001)
        self.assertTrue(result.passed)
        self.assertAlmostEqual(result.expected_local_cf, 0.00664, delta=1e-12)
        self.assertFalse(plate.verify_flat_plate(10_000, 0.01328, 0.05).passed)
        for invalid in (math.nan, math.inf, -1.0):
            self.assertIsNone(plate.verify_flat_plate(invalid, 0.01, 0.05))
            self.assertIsNone(plate.verify_flat_plate(10_000, invalid, 0.05))
            self.assertIsNone(plate.verify_flat_plate(10_000, 0.01, invalid))
        self.assertIsNone(plate.verify_flat_plate(0, 0.01, 0.05))
        self.assertIsNone(plate.verify_flat_plate(10_000, 0.01, 1))

    def test_image_is_the_one_the_pipeline_pins(self):
        self.assertIn(plate.IMAGE, (Path(plate.__file__).parents[1] / "crates/isogaze-pipeline/src/lib.rs").read_text())

    def test_written_dictionaries_are_balanced_and_refinement_scales_the_mesh(self):
        code, _, _ = self.command("write", self.case, "--refinement", 2, "--iterations", ITERATIONS)
        self.assertEqual(code, 0)
        for path in [*self.case.glob("0/*"), *self.case.glob("constant/*"), *self.case.glob("system/*")]:
            text = path.read_text()
            self.assertEqual(text.count("{"), text.count("}"), path)
            self.assertEqual(text.count("("), text.count(")"), path)
        mesh = (self.case / "system/blockMeshDict").read_text()
        self.assertEqual(re.findall(r"\) \((\d+ \d+ 1)\) simpleGrading", mesh), ["80 160 1", "200 160 1"])
        self.assertIn("endTime 40;", (self.case / "system/controlDict").read_text())

    def test_blasius_stress_passes_at_every_station(self):
        code, output, _ = self.command("read", self.solved())
        report = json.loads(output)
        self.assertEqual(code, 0)
        self.assertEqual(report, json.loads((self.case / plate.REPORT_FILE).read_text()))
        self.assertEqual(len(report["stations"]), len(plate.STATIONS))
        for station in report["stations"]:
            self.assertAlmostEqual(station["reynolds_x"], station["x_m"] * plate.REYNOLDS_LENGTH)
            self.assertLess(station["relative_error"], 1e-12)

    def test_wrong_friction_fails_the_benchmark(self):
        code, output, _ = self.command("read", self.solved(stress=lambda x: 1.1 * blasius_stress(x)))
        self.assertEqual(code, 1)
        self.assertAlmostEqual(json.loads(output)["stations"][1]["relative_error"], 0.1)

    def test_unconverged_solution_fails_even_when_friction_agrees(self):
        for pressure in ("1e-03", "nan"):
            with self.subTest(pressure), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, output, _ = self.command("read", self.solved(pressure=pressure))
                report = json.loads(output)
                self.assertEqual((code, report["converged"], report["passed"]), (1, False, False))

    def test_unusable_results_are_refused(self):
        cases = {
            "reversed": {"stress": lambda x: -blasius_stress(x)},
            "finite": {"stress": lambda x: math.nan},
            "faces": {"faces": plate.PLATE_CELLS - 1},
        }
        for reason, solution in cases.items():
            with self.subTest(reason), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                code, _, errors = self.command("read", self.solved(**solution))
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)
                self.assertFalse((self.case / plate.REPORT_FILE).exists())

    def test_interrupted_log_and_rejected_mesh_are_refused(self):
        for removed, reason in (("3\nEnd\n", "normal end"), ("Time = 40\n", "normal end"), ("Mesh OK.\n", "checkMesh")):
            with self.subTest(removed), TemporaryDirectory() as folder:
                self.case = Path(folder) / "case"
                log = self.solved() / plate.LOG_FILE
                log.write_text(log.read_text().replace(removed, ""))
                code, _, errors = self.command("read", self.case)
                self.assertEqual(code, 2)
                self.assertIn(reason, errors)

    def test_run_solves_the_written_case_in_the_pinned_image(self):
        def docker(command, stdout, **_):
            self.assertTrue((self.case / "system/blockMeshDict").is_file())
            self.assertIn(plate.IMAGE, command)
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
            "does not contain OpenFOAM 2412": CompletedProcess([], plate.WRONG_VERSION),
            "needs more than 1800 s": CompletedProcess([], plate.TIMED_OUT),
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
