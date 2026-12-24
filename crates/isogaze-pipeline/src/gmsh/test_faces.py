import ast
import math
import unittest
from pathlib import Path
from unittest.mock import Mock


class JoinedFaces(unittest.TestCase):
    def test_covered_disk_does_not_select_equal_annulus(self):
        tree = ast.parse(Path(__file__).with_name("mesh.py").read_text())
        tree.body = [node for node in tree.body if isinstance(node, (ast.Assign, ast.FunctionDef))]
        disk = (math.pi, (0, 0, 0))
        context = dict(math=math, sys=__import__("sys"))
        exec(compile(tree, "mesh.py", "exec"), context)
        context["record"] = Mock(return_value=disk)
        region = {"name": "load", "select": {"by": "cad_face", "area_m2": math.pi, "centre_m": disk[1]}}
        with self.assertRaises(SystemExit) as error:
            context["faces_at"](region, [3], 1e-8, {1: (disk, [2])})
        self.assertEqual(error.exception.code, 65)
