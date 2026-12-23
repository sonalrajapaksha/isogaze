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

    def test_shared_picture_and_movie_defaults(self):
        with Session(CLI) as session, tempfile.TemporaryDirectory() as temp:
            source = session.open(CUBE)
            picture = Path(temp) / "view.png"
            source.save_picture(picture, width=128, height=96, background="transparent")
            self.assertEqual(picture.read_bytes()[25], 6)
            folder = Path(temp) / "orbit"
            result = source.save_movie(folder, width=128, height=96, frames=3)
            self.assertEqual(result["frames_per_second"], 30)
            self.assertEqual(result["size"], [128, 96])
            self.assertEqual(len(list(folder.glob("frame_*.png"))), 3)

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

    def test_schema_and_calculix_frame(self):
        with Session(CLI) as session:
            schema = str(session.filter_schema())
            for kind in ("clip", "calculator", "derivative", "convert", "integrate", "warp", "streamlines"):
                self.assertIn(kind, schema)
            result = session.open(REPO / "fixtures/frd/tetra-binary.frd", frame=1)
            self.assertEqual(list(result.array("NDTEMP", association="point")), [32, 33, 34, 35])

    def test_all_analysis_operations_and_macro_serialization(self):
        for exponent in (-6, 3):
            with self.subTest(exponent=exponent), Session(CLI) as session:
                source = session.open(CUBE)
                clip = {
                    "shape": {"type": "plane", "normal": [1.0, 0.0, 0.0], "offset": 0.5},
                    "side": "inside",
                }
                clipped = source.filter("clip", **clip)
                bounds = clipped.describe()["bounds"][0]
                self.assertAlmostEqual(bounds[1] - bounds[0], 0.5)
                calculated = source.filter(
                    "calculator", name="double_pressure", association="point", formula="pressure * 2",
                )
                self.assertEqual(list(calculated.array("double_pressure", association="point"))[0], 200)
                gradient = source.filter("derivative", field="pressure", association="point", quantity="gradient")
                for actual, expected in zip(gradient.array("pressure_gradient", association="point")[0], (10, 20, 40)):
                    self.assertAlmostEqual(actual, expected)
                converted = source.filter("convert", to="point")
                self.assertEqual(list(converted.array("cell_id", association="point")), [1] * 8)
                integral = source.filter("integrate").describe()["measures"]
                self.assertAlmostEqual(integral["volume"][0], 1)
                self.assertAlmostEqual(integral["integral of point pressure"][0], 135)
                scale = 10.0 ** exponent
                warped = source.filter("warp", by={"type": "vector", "field": "grad_pressure"}, scale=scale)
                for actual, expected in zip(warped.array("points")[0], (10 * scale, 20 * scale, 40 * scale)):
                    self.assertAlmostEqual(actual, expected)
                streamline = source.filter("streamlines", field="grad_pressure", association="point", seeds={"point": [0.5, 0.5, 0.5]})
                self.assertGreater(streamline.describe()["cells"], 0)
                slice_node = source.filter("slice", field="pressure", normal=[0, 0, 1], offset=0.5)
                self.assertAlmostEqual(slice_node.describe()["area"], 1)
                self.assertGreater(slice_node.filter("contour", field="pressure", value=135).describe()["cells"], 0)
                self.assertTrue(source.filter("probe", point=[0.5, 0.5, 0.5]).describe()["samples"])
                threshold = source.filter("threshold", field="pressure", minimum=0, maximum=1000)
                self.assertEqual(threshold.describe()["cells"], 1)
                self.assertEqual(threshold.filter("surface").describe()["cells"], 6)
                from isogaze import replay_macro

                filters = [
                    {"id": 7, "input": 1, "kind": "clip", **clip},
                    {"id": 8, "input": 1, "kind": "calculator", "name": "double_pressure", "association": "point", "formula": "pressure * 2"},
                    {"id": 9, "input": 8, "kind": "derivative", "field": "double_pressure", "association": "point", "quantity": "gradient"},
                    {"id": 10, "input": 1, "kind": "convert", "to": "point"},
                    {"id": 11, "input": 1, "kind": "integrate"},
                    {"id": 12, "input": 1, "kind": "warp", "by": {"type": "vector", "field": "grad_pressure"}, "scale": scale},
                    {"id": 13, "input": 1, "kind": "streamlines", "field": "grad_pressure", "association": "point", "seeds": {"point": [0.5, 0.5, 0.5]}},
                ]
                results = replay_macro(session, {"version": 1, "steps": [{"source": str(CUBE), "filters": filters}]})
                self.assertEqual([node["node"] for node in results[0]], [7, 8, 9, 10, 11, 12, 13])
                self.assertAlmostEqual(results[0][4]["measures"]["integral of point pressure"][0], 135)


if __name__ == "__main__":
    unittest.main()
