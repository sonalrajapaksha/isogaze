import json
import os
import re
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

    def test_inspect_only_metadata_for_all_supported_formats(self):
        cases = [
            ('openfoam', FIXTURES / 'openfoam-cube/case.foam', [0.0, 1.0], 'internalMesh', ['p']),
            ('openfoam_decomposed', FIXTURES / 'openfoam-decomposed/case.foam', [0.0], 'internalMesh', ['p']),
            ('vtkhdf', FIXTURES / 'cube.vtkhdf', [], None, ['cell_id', 'pressure', 'zone_id']),
            ('exodus', FIXTURES / 'cube-time.e', [0.0, 1.0], 'internalMesh', ['p']),
        ]
        for kind, source, times, default_block, cell_arrays in cases:
            with self.subTest(kind=kind):
                request = {'format': kind, 'source': str(source), 'inspect_only': True}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
                result = json.loads(process.stdout)
                self.assertEqual(result['status'], 'ok')
                self.assertEqual(result['times'], times)
                self.assertEqual(result['default_block'], default_block)
                self.assertEqual(result['available_arrays']['cell'], cell_arrays)

    def test_openfoam_inspect_survives_missing_boundary_and_truncated_field(self):
        with tempfile.TemporaryDirectory() as tmp:
            case = Path(tmp) / 'case'
            shutil.copytree(FIXTURES / 'openfoam-cube', case)
            (case / 'constant/polyMesh/boundary').unlink()
            (case / '0/q.gz').write_bytes(gzip.compress((case / '0/p').read_bytes(), mtime=0)[:12])
            request = {'format': 'openfoam', 'source': str(case / 'case.foam'), 'inspect_only': True}
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            result = json.loads(process.stdout)
            self.assertEqual(result['blocks'], ['internalMesh'])
            self.assertEqual(result['available_arrays']['cell'], ['p', 'q'])

    @unittest.skipIf(not hasattr(os, 'geteuid') or os.geteuid() == 0, 'needs enforced file permissions')
    def test_openfoam_inspect_fails_closed_on_denied_reads(self):
        for relative in ('constant/polyMesh/boundary', '0/p'):
            with self.subTest(relative=relative), tempfile.TemporaryDirectory() as tmp:
                case = Path(tmp) / 'case'
                shutil.copytree(FIXTURES / 'openfoam-cube', case)
                (case / relative).chmod(0)
                request = {'format': 'openfoam', 'source': str(case / 'case.foam'), 'inspect_only': True}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                self.assertEqual(json.loads(process.stdout)['status'], 'failed', process.stdout)

    def test_confined_openfoam_read_returns_harmless_warnings(self):
        with tempfile.TemporaryDirectory() as tmp:
            case = Path(tmp) / 'case'
            shutil.copytree(FIXTURES / 'openfoam-cube', case)
            field = case / '1/p'
            field.write_text(field.read_text().replace('walls', 'renamed'))
            request = {'format': 'openfoam', 'source': str(case / 'case.foam'), 'output': str(Path(tmp) / 'out.vtu'),
                       'block': 'internalMesh', 'time': 1.0, 'point_arrays': [], 'cell_arrays': ['p'], 'confined': True}
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            warnings = json.loads(process.stdout)['warnings']
            self.assertTrue(any('boundaryField walls not found' in warning for warning in warnings), warnings)

    def test_confined_openfoam_read_fails_on_unreadable_mesh_files(self):
        for name, remove in (('points', True), ('owner', True), ('points', False)):
            if not remove and (not hasattr(os, 'geteuid') or os.geteuid() == 0):
                continue
            with self.subTest(name=name, remove=remove), tempfile.TemporaryDirectory() as tmp:
                case = Path(tmp) / 'case'
                shutil.copytree(FIXTURES / 'openfoam-cube', case)
                path = case / 'constant/polyMesh' / name
                path.unlink() if remove else path.chmod(0)
                output = Path(tmp) / 'out.vtu'
                request = {'format': 'openfoam', 'source': str(case / 'case.foam'), 'output': str(output),
                           'block': 'internalMesh', 'time': 1.0, 'point_arrays': [], 'cell_arrays': ['p'], 'confined': True}
                process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
                result = json.loads(process.stdout)
                self.assertEqual(result['status'], 'failed', result)
                self.assertIn('could not read a case file', result['error'])

    def test_openfoam_batch_selective_view_and_excluded_field_isolation(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            case = tmp_path / 'case'
            shutil.copytree(FIXTURES / 'openfoam-decomposed', case)
            original_p = (case / 'processor0/0/p').read_text()
            for rank in (0, 1):
                for step, pval in ((0, 135 + rank), (1, 235 + rank), (2, 335 + rank)):
                    tdir = case / f'processor{rank}' / str(step)
                    tdir.mkdir(exist_ok=True)
                    (tdir / 'p').write_text(original_p.replace('uniform 135;', f'uniform {pval};'))
                    q_path = tdir / 'q'
                    q_path.write_text(original_p.replace('object p;', 'object q;').replace('uniform 135;', 'nonuniform List<scalar>\n1\n(CORRUPT_SHOULD_NOT_BE_READ)\n;'))
            outputs = [tmp_path / f'batch-{step}.vtu' for step in (0, 2)]
            request = {
                'format': 'openfoam_decomposed',
                'source': str(case / 'case.foam'),
                'times': [0.0, 2.0],
                'outputs': [str(p) for p in outputs],
                'block': 'internalMesh',
                'point_arrays': [],
                'cell_arrays': ['p'],
            }
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            result = json.loads(process.stdout)
            self.assertEqual(result['times'], [0.0, 1.0, 2.0])
            self.assertEqual(result['selected_times'], [0.0, 2.0])
            self.assertTrue(result['topology_reused'])
            self.assertTrue(result['projection_pushed_down'])
            self.assertEqual(result['selective_path'], 'openfoam_staged_view')
            for out_path, expected_base in zip(outputs, (135.0, 335.0)):
                reader = vtkXMLUnstructuredGridReader()
                reader.SetFileName(str(out_path))
                reader.Update()
                mesh = reader.GetOutput()
                self.assertEqual(mesh.GetCellData().GetNumberOfArrays(), 1)
                self.assertIsNone(mesh.GetCellData().GetArray('q'))
                vals = sorted(mesh.GetCellData().GetArray('p').GetTuple1(i) for i in range(2))
                self.assertEqual(vals, [expected_base, expected_base + 1.0])

    def test_openfoam_unselected_mesh_change_keeps_full_timeline(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            case = tmp_path / 'case'
            shutil.copytree(FIXTURES / 'openfoam-cube', case)
            shutil.copytree(case / '1', case / '2')
            shutil.copytree(case / 'constant/polyMesh', case / '1/polyMesh')
            points = case / '1/polyMesh/points'
            points.write_text(re.sub(r'(?m)^\((\d+) (\d+) (\d+)\)$',
                                     lambda m: f'({int(m[1]) + 2} {m[2]} {m[3]})', points.read_text()))
            output = tmp_path / 'selected.vtu'
            request = {
                'format': 'openfoam', 'source': str(case / 'case.foam'),
                'output': str(output), 'time': 2.0, 'block': 'internalMesh',
                'point_arrays': [], 'cell_arrays': ['p'],
            }
            process = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True)
            self.assertEqual(process.returncode, 0, process.stderr + process.stdout)
            result = json.loads(process.stdout)
            self.assertEqual(result['selective_path'], 'vtk_direct')
            self.assertFalse(result['projection_pushed_down'])
            reader = vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(output))
            reader.Update()
            self.assertEqual(reader.GetOutput().GetBounds(), (2.0, 3.0, 0.0, 1.0, 0.0, 1.0))

if __name__ == '__main__':
    unittest.main()
