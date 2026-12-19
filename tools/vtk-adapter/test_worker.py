import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader

ROOT = Path(__file__).resolve().parents[2]
WORKER = ROOT / 'tools/vtk-adapter/worker.py'
FIXTURES = ROOT / 'fixtures/phase-04'

class AdapterTests(unittest.TestCase):
    def test_supported_cube_cases_and_projection(self):
        cases = [
            ('openfoam', FIXTURES / 'openfoam-cube/case.foam', 'internalMesh', 'p'),
            ('openfoam_decomposed', FIXTURES / 'openfoam-decomposed/case.foam', 'internalMesh', 'p'),
            ('vtkhdf', FIXTURES / 'cube.vtkhdf', None, 'pressure'),
            ('exodus', FIXTURES / 'cube.e', 'Unnamed block ID: 12', 'pressure'),
        ]
        with tempfile.TemporaryDirectory() as tmp:
            for kind, source, block, field in cases:
                with self.subTest(kind=kind):
                    output = Path(tmp) / (kind + '.vtu')
                    request = {'format': kind, 'source': str(source), 'output': str(output), 'block': block, 'point_arrays': [], 'cell_arrays': [field]}
                    process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                    self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
                    result = json.loads(process.stdout)
                    expected = (16, 2) if kind == 'openfoam_decomposed' else (8, 1)
                    self.assertEqual((result['point_count'], result['cell_count']), expected)
                    reader = vtkXMLUnstructuredGridReader()
                    reader.SetFileName(str(output))
                    reader.Update()
                    mesh = reader.GetOutput()
                    self.assertEqual(mesh.GetBounds(), (0., 2. if kind == 'openfoam_decomposed' else 1., 0., 1., 0., 1.))
                    self.assertEqual(mesh.GetCellType(0), 12)
                    self.assertEqual(mesh.GetPointData().GetNumberOfArrays(), 0)
                    self.assertEqual(mesh.GetCellData().GetNumberOfArrays(), 1)
                    self.assertEqual([mesh.GetCellData().GetArray(field).GetTuple1(i) for i in range(expected[1])], [135.] * expected[1])

    def test_unsupported_selection_and_output_overwrite(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'out.vtu'
            request = {'format': 'vtkhdf', 'source': str(FIXTURES / 'cube.vtkhdf'), 'output': str(output), 'cell_arrays': ['missing']}
            result = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(json.loads(result.stdout)['status'], 'unsupported')
            self.assertFalse(output.exists())
            output.write_text('preserve')
            result = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(json.loads(result.stdout)['status'], 'unsupported')
            self.assertEqual(output.read_text(), 'preserve')

if __name__ == '__main__':
    unittest.main()
