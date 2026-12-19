import json
import gzip
import shutil
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader
from vtkmodules.vtkIOGeometry import vtkOpenFOAMReader
from vtkmodules.vtkIOHDF import vtkHDFWriter
from vtkmodules.vtkCommonDataModel import vtkImageData
from vtkmodules.vtkCommonCore import vtkDoubleArray
from vtkmodules.vtkFiltersGeometry import vtkDataSetSurfaceFilter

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

    def test_static_image_and_polygonal_vtkhdf(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = vtkImageData()
            image.SetDimensions(2, 2, 2)
            pressure = vtkDoubleArray()
            pressure.SetName('pressure')
            pressure.InsertNextValue(135.)
            image.GetCellData().AddArray(pressure)
            reader = vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(ROOT / 'fixtures/phase-02/f-cube.vtu'))
            surface = vtkDataSetSurfaceFilter()
            surface.SetInputConnection(reader.GetOutputPort())
            surface.Update()
            for name, data, cells in [('image', image, 1), ('surface', surface.GetOutput(), 6)]:
                source = Path(tmp) / (name + '.vtkhdf')
                output = Path(tmp) / (name + '.vtu')
                writer = vtkHDFWriter()
                writer.SetFileName(str(source))
                writer.SetInputDataObject(data)
                self.assertEqual(writer.Write(), 1)
                request = {'format': 'vtkhdf', 'source': str(source), 'output': str(output), 'point_arrays': [], 'cell_arrays': ['pressure']}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
                self.assertEqual(json.loads(process.stdout)['original_type'], data.GetClassName())
                result = vtkXMLUnstructuredGridReader()
                result.SetFileName(str(output))
                result.Update()
                mesh = result.GetOutput()
                self.assertEqual(mesh.GetNumberOfCells(), cells)
                self.assertEqual([mesh.GetCellData().GetArray('pressure').GetTuple1(i) for i in range(cells)], [135.] * cells)

    def test_temporal_vtkhdf_selects_requested_step(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / 'time.vtkhdf'
            foam = vtkOpenFOAMReader()
            foam.SetFileName(str(FIXTURES / 'openfoam-cube/case.foam'))
            foam.CreateCellToPointOff()
            foam.UpdateInformation()
            writer = vtkHDFWriter()
            writer.SetFileName(str(source))
            writer.SetInputConnection(foam.GetOutputPort())
            writer.SetWriteAllTimeSteps(True)
            self.assertEqual(writer.Write(), 1)
            for time, expected in ((0., 135.), (1., 150.)):
                output = Path(tmp) / f'{time}.vtu'
                request = {'format': 'vtkhdf', 'source': str(source), 'output': str(output), 'time': time}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
                self.assertEqual(json.loads(process.stdout)['times'], [0., 1.])
                result = vtkXMLUnstructuredGridReader()
                result.SetFileName(str(output))
                result.Update()
                self.assertEqual(result.GetOutput().GetCellData().GetArray('p').GetTuple1(0), expected)

    def test_exodus_node_and_side_sets(self):
        with tempfile.TemporaryDirectory() as tmp:
            cases = [('node_set', 'Unnamed set ID: 7', 4, ['1', '2', '3', '4']), ('side_set', 'Unnamed set ID: 8', 1, ['1', '2', '6', '5'])]
            for kind, name, cells, nodes in cases:
                output = Path(tmp) / (kind + '.vtu')
                request = {'format': 'exodus', 'source': str(FIXTURES / 'cube-sets.e'), 'output': str(output), 'object_kind': kind, 'block': name, 'point_arrays': [], 'cell_arrays': []}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
                metadata = json.loads(process.stdout)['metadata']
                self.assertEqual(metadata['ImplicitNodeId'], nodes)
                if kind == 'side_set':
                    self.assertEqual(metadata['ImplicitElementId'], ['1'])
                reader = vtkXMLUnstructuredGridReader()
                reader.SetFileName(str(output))
                reader.Update()
                self.assertEqual(reader.GetOutput().GetNumberOfCells(), cells)

    def test_exodus_physical_time(self):
        with tempfile.TemporaryDirectory() as tmp:
            for time, expected in ((0., 135.), (1., 150.)):
                output = Path(tmp) / f'{time}.vtu'
                request = {'format': 'exodus', 'source': str(FIXTURES / 'cube-time.e'), 'output': str(output), 'block': 'internalMesh', 'time': time, 'point_arrays': [], 'cell_arrays': ['p']}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
                self.assertEqual(json.loads(process.stdout)['times'], [0., 1.])
                reader = vtkXMLUnstructuredGridReader()
                reader.SetFileName(str(output))
                reader.Update()
                self.assertEqual(reader.GetOutput().GetCellData().GetArray('p').GetTuple1(0), expected)

    def test_openfoam_boundary_patch(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'patch.vtu'
            request = {'format': 'openfoam', 'source': str(FIXTURES / 'openfoam-cube/case.foam'), 'output': str(output), 'block': 'patch/walls', 'point_arrays': [], 'cell_arrays': ['p']}
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            reader = vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(output))
            reader.Update()
            mesh = reader.GetOutput()
            self.assertEqual(mesh.GetNumberOfCells(), 6)
            self.assertEqual([mesh.GetCellType(i) for i in range(6)], [9] * 6)
            self.assertEqual([mesh.GetCellData().GetArray('p').GetTuple1(i) for i in range(6)], [135.] * 6)

    def test_openfoam_binary_mesh_and_field(self):
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp) / 'binary.vtu'
            request = {'format': 'openfoam', 'source': str(FIXTURES / 'openfoam-binary/case.foam'), 'output': str(output), 'block': 'internalMesh', 'time': 1., 'point_arrays': [], 'cell_arrays': ['p']}
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            reader = vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(output))
            reader.Update()
            mesh = reader.GetOutput()
            self.assertEqual(mesh.GetBounds(), (0., 1., 0., 1., 0., 1.))
            self.assertEqual(mesh.GetCellType(0), 12)
            self.assertEqual(mesh.GetCellData().GetArray('p').GetTuple1(0), 150.)

    def test_openfoam_time_and_gzip(self):
        with tempfile.TemporaryDirectory() as tmp:
            case = Path(tmp) / 'case'
            shutil.copytree(FIXTURES / 'openfoam-cube', case)
            for relative in ('constant/polyMesh/points', '1/p'):
                path = case / relative
                path.with_suffix(path.suffix + '.gz').write_bytes(gzip.compress(path.read_bytes(), mtime=0))
                path.unlink()
            output = Path(tmp) / 'out.vtu'
            request = {'format': 'openfoam', 'source': str(case / 'case.foam'), 'output': str(output), 'block': 'internalMesh', 'time': 1.0, 'point_arrays': [], 'cell_arrays': ['p']}
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            self.assertEqual(json.loads(process.stdout)['times'], [0.0, 1.0])
            reader = vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(output))
            reader.Update()
            self.assertEqual(reader.GetOutput().GetCellData().GetArray('p').GetTuple1(0), 150.)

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
