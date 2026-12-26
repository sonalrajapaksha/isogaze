import contextlib
import io
import json
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase, main, mock

import run_phase14_assemblies as runner

FIRST, SECOND, THIRD = NAMES = ("assembly-01", "assembly-02", "assembly-03")
SOLVES = "solves"
SOLVES_WHOLE = "solves only as a whole"
NEEDS_1_GB = "needs 1 GB"
BAD_MESH = "mesh abc fails its quality limits, so it was not solved: jacobian"
FULL_HOST = "the solve requests 4294967296 bytes of memory but the host has 100 bytes available"
FULL_STAGING_DISK = "the solve requests 1073741824 staging bytes but 100 bytes are free"
CONTAINER_LIMIT = "external tool resource limit exceeded: container memory: the program needs more than its limit of 1 MB"
MISSING_ENGINE = "external tool unavailable: Docker CLI was not found on PATH"
ENGINE_FAULTS = {
    "missing engine": MISSING_ENGINE,
    "stopped daemon": "external tool failed: container creation failed: Cannot connect to the Docker daemon",
    "small daemon": "the solve requests 2 cores and 4294967296 bytes of memory but Docker has 2 cores and 2000000000 bytes of memory",
    "client memory": "external tool resource limit exceeded: Docker client memory",
}
PLAN = {
    "family": "flange",
    "friction": 0.15,
    "parts": [{"name": "block", "material": "steel"}],
    "regions": [],
    "bolts": [],
    "conditions": [],
}
GEOMETRY = {
    "parts": [{"id": "part", "name": "block"}],
    "bodies": [
        {
            "id": "body",
            "part": "part",
            "volume_m3": 1.0,
            "centre_m": [0, 0, 0],
            "bounds": {"minimum_m": [0, 0, 0], "maximum_m": [1, 1, 1]},
        }
    ],
    "faces": [],
}
DRAFT = {
    "boundaries": [],
    "volumes": [],
    "region_sizes_m": {},
    "interactions": [{"kind": "contact", "behaviour": "friction", "bodies": ["body"], "surfaces": ["seat"]}],
}
RESULT = {"verification_report": {"checks": []}, "verification_verdict": "pass", "provenance": {}}


class StubProgram:
    def __init__(self):
        self.behaviour = dict.fromkeys(NAMES, SOLVES)
        self.unreadable = set()
        self.read_fault = {}
        self.contacts_fault = {}
        self.interrupted_at = None
        self.started = []

    def __call__(self, command, **_):
        words = command[1:]
        if words[:2] == ["geometry", "read"]:
            return self.read(Path(words[2]), Path(words[words.index("--out") + 1]))
        if words[:2] == ["regions", "contacts"]:
            name = Path(words[words.index("--cad") + 1]).read_text()
            if name in self.contacts_fault:
                stdout, stderr = self.contacts_fault[name]
                return CompletedProcess(command, 5, stdout, stderr)
            return CompletedProcess(command, 0, "{}", "")
        if words[:2] == ["regions", "draft-contacts"]:
            return CompletedProcess(command, 0, json.dumps(DRAFT), "")
        if words[0] == "mesh":
            return CompletedProcess(command, 0, "", "")
        if words[0] == "solve":
            memory_bytes = int(words[words.index("--memory-bytes") + 1])
        else:
            memory_bytes = json.loads(Path(words[1]).read_text())["pipeline"]["solve_resources"]["memory_bytes"]
        return self.solve(Path(words[1]).parent, memory_bytes, words[0] == "solve", Path(words[words.index("--out") + 1]))

    def read(self, shape, out):
        name = shape.read_text()
        if name == self.interrupted_at:
            raise KeyboardInterrupt
        self.started.append(name)
        if name in self.read_fault:
            stdout, stderr = self.read_fault[name]
            return CompletedProcess([], 5, stdout, stderr)
        if name in self.unreadable:
            return CompletedProcess([], 5, "", MISSING_ENGINE)
        out.mkdir()
        (out / "geometry.json").write_text(json.dumps(GEOMETRY))
        return CompletedProcess([], 0, "", "")

    def solve(self, folder, memory_bytes, in_parts, out):
        behaviour = self.behaviour[(folder / "shape.step").read_text()]
        if behaviour == NEEDS_1_GB:
            behaviour = SOLVES if memory_bytes >= 1024**3 else CONTAINER_LIMIT
        if behaviour == SOLVES_WHOLE:
            behaviour = BAD_MESH if in_parts else SOLVES
        if behaviour != SOLVES:
            return CompletedProcess([], 5, "", behaviour)
        out.write_text(json.dumps(RESULT))
        return CompletedProcess([], 0, "", "")


class AssemblyRunner(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.binary = self.root / "isogaze"
        self.binary.write_bytes(b"first build")
        self.report = self.root / "work" / "report.json"
        for name in NAMES:
            folder = self.root / "generated" / name
            folder.mkdir(parents=True)
            (folder / "shape.step").write_text(name)
            (folder / "plan.json").write_text(json.dumps(PLAN))
        self.stub = StubProgram()
        for target, replacement in (
            ("PROGRAM", self.binary),
            ("subprocess.run", self.stub),
            ("time.sleep", mock.DEFAULT),
        ):
            patch = mock.patch(f"run_phase14_assemblies.{target}", replacement)
            patch.start()
            self.addCleanup(patch.stop)

    def shape(self, name):
        return self.root / "generated" / name / "shape.step"

    def measure(self, *options):
        self.stub.started = []
        arguments = ["runner", str(self.root / "work"), "--generated", str(self.root / "generated"), *options]
        printed = io.StringIO()
        with mock.patch("sys.argv", arguments), contextlib.redirect_stdout(printed):
            runner.main()
        return printed.getvalue()

    def rows(self):
        return {entry["name"]: entry for entry in json.loads(self.report.read_text())}

    def test_a_higher_memory_limit_keeps_the_other_results(self):
        self.stub.behaviour[THIRD] = NEEDS_1_GB
        printed = self.measure("--memory-gb", "0.4")
        self.assertIn(f"not measured yet: {THIRD}\n", printed)
        printed = self.measure("--resume", "--only", THIRD)
        self.assertEqual(self.stub.started, [THIRD])
        self.assertEqual({name: row["memory_gb"] for name, row in self.rows().items()}, {FIRST: 0.4, SECOND: 0.4, THIRD: 4})
        self.assertIn("solved without help: 3 of 3", printed)

    def test_resume_repeats_a_failure_only_under_an_easier_limit(self):
        self.stub.behaviour[FIRST] = BAD_MESH
        self.measure("--memory-gb", "0.4")
        self.measure("--resume")
        self.assertEqual(self.stub.started, [FIRST])
        self.measure("--resume")
        self.assertEqual(self.stub.started, [])
        printed = self.measure("--resume", "--memory-gb", "0.4")
        self.assertEqual(self.stub.started, [])
        self.assertIn("solved without help: 2 of 3", printed)

    def test_resume_repeats_a_failure_in_parts_as_a_whole(self):
        self.stub.behaviour[FIRST] = SOLVES_WHOLE
        self.measure("--in-parts")
        self.assertFalse(self.rows()[FIRST]["solved"])
        self.measure("--resume")
        self.assertEqual(self.stub.started, [FIRST])
        self.assertTrue(self.rows()[FIRST]["solved"])

    def test_a_success_above_the_full_limit_does_not_settle_the_full_limit(self):
        self.measure("--memory-gb", "8")
        self.measure("--resume")
        self.assertEqual(self.stub.started, list(NAMES))

    def test_results_of_another_binary_stay_but_do_not_count(self):
        self.measure()
        self.binary.write_bytes(b"second build")
        printed = self.measure("--resume", "--only", SECOND)
        self.assertEqual(set(self.rows()), set(NAMES))
        self.assertIn(f"not measured yet: {FIRST}, {THIRD}\n", printed)
        self.assertIn(f"kept in the report but not counted: {FIRST}, {THIRD}\n", printed)
        self.assertIn("solved without help: 1 of 3", printed)
        self.binary.write_bytes(b"first build")
        self.measure("--resume")
        self.assertEqual(self.stub.started, [SECOND])

    def test_a_changed_shape_or_plan_runs_again(self):
        self.measure()
        plan = self.root / "generated" / FIRST / "plan.json"
        plan.write_text(json.dumps({**PLAN, "friction": 0.2}))
        self.measure("--resume")
        self.assertEqual(self.stub.started, [FIRST])

    def test_an_unavailable_engine_is_not_a_failure(self):
        for in_parts in ([], ["--in-parts"]):
            for title, fault in ENGINE_FAULTS.items():
                with self.subTest(title, in_parts=in_parts):
                    self.report.unlink(missing_ok=True)
                    self.stub.behaviour[FIRST] = fault
                    printed = self.measure(*in_parts)
                    self.assertNotIn(FIRST, self.rows())
                    self.assertIn(f"not measured yet: {FIRST}\n", printed)
                    self.stub.behaviour[FIRST] = SOLVES
                    printed = self.measure("--resume", *in_parts)
                    self.assertEqual(self.stub.started, [FIRST])
                    self.assertIn("solved without help: 3 of 3", printed)

    def test_an_engine_missing_while_reading_is_not_a_failure(self):
        self.stub.unreadable.add(FIRST)
        printed = self.measure()
        self.assertNotIn(FIRST, self.rows())
        self.assertIn(f"not measured yet: {FIRST}\n", printed)

    def test_an_engine_fault_in_a_rerun_makes_the_old_result_stale(self):
        self.measure()
        self.stub.behaviour[FIRST] = MISSING_ENGINE
        printed = self.measure("--only", FIRST)
        self.assertTrue(self.rows()[FIRST]["stale"])
        self.assertIn("solved without help: 2 of 3", printed)
        self.stub.behaviour[FIRST] = SOLVES
        self.measure("--resume")
        self.assertEqual(self.stub.started, [FIRST])
        self.assertNotIn("stale", self.rows()[FIRST])

    def test_a_full_host_is_tried_three_times_and_not_measured(self):
        self.stub.behaviour[FIRST] = FULL_HOST
        self.measure()
        self.assertEqual(self.stub.started, [FIRST, SECOND, THIRD, FIRST, FIRST])
        self.assertNotIn(FIRST, self.rows())

    def test_a_missing_shape_does_not_stop_the_selected_assembly(self):
        self.shape(THIRD).unlink()
        printed = self.measure("--only", FIRST)
        self.assertEqual(self.stub.started, [FIRST])
        self.assertNotIn("STEP file is missing", printed)
        self.assertIn(f"not measured yet: {SECOND}, {THIRD}\n", printed)
        self.assertIn("solved without help: 1 of 3", printed)

    def test_a_selected_missing_shape_is_not_measured_and_the_others_run(self):
        self.shape(FIRST).unlink()
        printed = self.measure()
        self.assertEqual(self.stub.started, [SECOND, THIRD])
        self.assertIn(f"{FIRST} is not measured, its STEP file is missing: {self.shape(FIRST)}", printed)
        self.assertIn("solved without help: 2 of 3", printed)

    def test_an_earlier_result_counts_again_when_its_shape_returns(self):
        self.measure()
        self.shape(FIRST).unlink()
        printed = self.measure("--resume")
        self.assertEqual(self.stub.started, [])
        self.assertIn(f"kept in the report but not counted: {FIRST}\n", printed)
        self.assertIn("solved without help: 2 of 3", printed)
        self.shape(FIRST).write_text(FIRST)
        printed = self.measure("--resume")
        self.assertEqual(self.stub.started, [])
        self.assertIn("solved without help: 3 of 3", printed)

    def test_an_interrupted_run_resumes_with_the_rest(self):
        for title in ("first run", "rerun"):
            with self.subTest(title):
                self.stub.interrupted_at = SECOND
                with self.assertRaises(KeyboardInterrupt):
                    self.measure()
                self.stub.interrupted_at = None
                self.measure("--resume")
                self.assertEqual(self.stub.started, [SECOND, THIRD])

    def test_a_result_without_a_fingerprint_does_not_count(self):
        self.report.parent.mkdir()
        self.report.write_text(json.dumps([{"name": FIRST, "solved": True}, {"name": "public", "solved": True}]))
        self.shape(FIRST).unlink()
        printed = self.measure("--resume")
        self.assertEqual(self.stub.started, [SECOND, THIRD])
        self.assertIn(f"kept in the report but not counted: {FIRST}, public\n", printed)

    def test_a_nonzero_exit_with_stdout_reports_engine_fault_or_stage_stop(self):
        self.stub.read_fault[FIRST] = ("partial output\n", MISSING_ENGINE)
        self.stub.contacts_fault[SECOND] = ("not json\n", "contact search failed")
        printed = self.measure()
        self.assertNotIn(FIRST, self.rows())
        self.assertIn(f"not measured yet: {FIRST}\n", printed)
        self.assertEqual(self.rows()[SECOND]["stage"], "contact search")
        self.assertFalse(self.rows()[SECOND]["solved"])
        self.assertTrue(self.rows()[THIRD]["solved"])

    def test_a_full_staging_disk_or_contact_host_full_is_retried_and_not_measured(self):
        self.stub.behaviour[FIRST] = FULL_STAGING_DISK
        self.stub.contacts_fault[SECOND] = ("", FULL_HOST)
        printed = self.measure()
        self.assertNotIn(FIRST, self.rows())
        self.assertNotIn(SECOND, self.rows())
        self.assertTrue(self.rows()[THIRD]["solved"])
        self.assertIn(f"not measured yet: {FIRST}, {SECOND}\n", printed)
        self.assertEqual(self.stub.started.count(FIRST), 3)
        self.assertEqual(self.stub.started.count(SECOND), 3)

    def test_an_unsettled_result_does_not_count_in_partial_runs(self):
        self.measure("--memory-gb", "8")
        printed = self.measure("--resume", "--only", FIRST)
        self.assertEqual(self.stub.started, [FIRST])
        self.assertIn(f"not measured yet: {SECOND}, {THIRD}\n", printed)
        self.assertIn(f"kept in the report but not counted: {SECOND}, {THIRD}\n", printed)
        self.assertIn("solved without help: 1 of 3", printed)

    def test_an_engine_fault_on_another_binary_does_not_mark_old_results_stale(self):
        self.measure()
        self.binary.write_bytes(b"second build")
        self.stub.behaviour[FIRST] = MISSING_ENGINE
        self.measure("--resume", "--only", FIRST)
        self.binary.write_bytes(b"first build")
        self.stub.behaviour[FIRST] = SOLVES
        printed = self.measure("--resume")
        self.assertEqual(self.stub.started, [])
        self.assertIn("solved without help: 3 of 3", printed)

    def test_a_gap_in_try_folders_does_not_collide(self):
        (self.root / "work" / f"{FIRST}-try-2").mkdir(parents=True)
        self.measure("--only", FIRST)
        self.assertTrue((self.root / "work" / f"{FIRST}-try-3" / "result.json").exists())

    def test_region_sizes_for_an_extra_surface_do_not_crash(self):
        sized = runner.sizes(GEOMETRY, {**DRAFT, "region_sizes_m": {"extra": 0.05}})
        self.assertIn("extra", sized)


if __name__ == "__main__":
    main()
