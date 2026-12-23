import os
import shutil
import subprocess
from pathlib import Path
import tempfile
import unittest

from isogaze import IsogazeError, Session


REPO = Path(__file__).resolve().parent.parent
CLI = os.environ.get("ISOGAZE", REPO / "target/debug/isogaze")
CUBE = REPO / "fixtures/phase-02/f-cube.vtu"


class Scripting(unittest.TestCase):
    def test_pipeline_arrays_and_exports(self):
        with Session(CLI) as session, tempfile.TemporaryDirectory() as temp:
            source = session.open(CUBE)
            self.assertEqual(source.describe()["cells"], 1)
            surface = source.filter("threshold", field="pressure", minimum=0, maximum=1000).filter("surface")
            self.assertEqual(surface.describe()["cells"], 6)
            self.assertEqual(surface.describe()["area"], 6)
            self.assertEqual(len(surface.array("points")), 8)
            self.assertEqual(len(surface.array("pressure", association="point")), 8)
            picture = Path(temp) / "view.png"
            data = Path(temp) / "surface.vtp"
            surface.save_picture(picture, width=128, height=96)
            self.assertEqual(picture.read_bytes()[:8], b"\x89PNG\r\n\x1a\n")
            surface.save_data(data)
            self.assertEqual(session.open(data).describe()["cells"], 6)
            with self.assertRaises(IsogazeError):
                surface.describe()

    def test_saved_project_and_macro(self):
        with Session(CLI) as session, tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            source = root / "cube.vtu"
            project = root / "case.json"
            shutil.copyfile(CUBE, source)
            subprocess.run(
                [CLI, "save-project", source, "--out", project],
                capture_output=True,
                check=True,
            )
            self.assertEqual(session.run_project(project)["frame"], 0)
            from isogaze import replay_macro

            results = replay_macro(session, {
                "version": 1,
                "steps": [{"source": str(source), "filters": [{"id": 7, "input": 1, "kind": "surface"}]}],
            })
            self.assertEqual(results[0][0]["cells"], 6)


if __name__ == "__main__":
    unittest.main()
