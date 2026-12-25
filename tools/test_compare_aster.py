import json
from pathlib import Path
from subprocess import CompletedProcess
from tempfile import TemporaryDirectory
from unittest import TestCase, mock

import compare_aster


class ComparisonBatch(TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        root = Path(directory.name)
        self.binary = root / "isogaze"
        self.binary.write_bytes(b"offline test")
        self.folder = root / "solid" / "cube-aster"
        self.folder.mkdir(parents=True)
        self.case = self.folder / "case.json"
        self.case.write_text("{}")
        self.result = root / "comparison.json"

    def compare(self):
        return compare_aster.compare(self.binary, self.folder, "a" * 64, self.result, 2)

    @mock.patch("compare_aster.time.sleep")
    @mock.patch("compare_aster.subprocess.run")
    def test_resumes_only_matching_successes(self, run, sleep):
        refused = CompletedProcess([], 6, "", "refused: solver comparison needs 20 bytes but only 3 bytes are available (0 held)")
        success = CompletedProcess([], 0, '{"passed":true}', "")
        run.side_effect = [refused, success, success]
        self.assertTrue(self.compare())
        sleep.assert_called_once_with(2)
        self.assertTrue(self.compare())
        self.assertEqual(run.call_count, 2)
        self.case.write_text('{"version":3}')
        self.assertTrue(self.compare())
        self.assertEqual(run.call_count, 3)

    @mock.patch("compare_aster.subprocess.run")
    def test_keeps_a_real_failure_and_retries_on_restart(self, run):
        run.return_value = CompletedProcess([], 6, "", "engine missing")
        self.assertFalse(self.compare())
        self.assertEqual(json.loads(self.result.read_text())["stderr"], "engine missing")
        self.assertFalse(self.compare())
        self.assertEqual(run.call_count, 2)
