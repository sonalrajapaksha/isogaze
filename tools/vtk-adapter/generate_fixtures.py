"""Generate the VTKHDF and Exodus fixtures from the committed Phase 02 cube."""
from pathlib import Path
from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader
from vtkmodules.vtkIOHDF import vtkHDFWriter
from vtkmodules.vtkIOExodus import vtkExodusIIWriter

root = Path(__file__).resolve().parents[2]
source = vtkXMLUnstructuredGridReader()
source.SetFileName(str(root / 'fixtures/phase-02/f-cube.vtu'))
source.Update()
for writer_class, filename in ((vtkHDFWriter, 'cube.vtkhdf'), (vtkExodusIIWriter, 'cube.e')):
    writer = writer_class()
    writer.SetFileName(str(root / 'fixtures/phase-04' / filename))
    writer.SetInputDataObject(source.GetOutput())
    if writer.Write() != 1:
        raise RuntimeError(f'could not write {filename}')

# The OpenFOAM fixture supplies two distinct physical times for the Exodus series.
from vtkmodules.vtkIOGeometry import vtkOpenFOAMReader
foam = vtkOpenFOAMReader()
foam.SetFileName(str(root / 'fixtures/phase-04/openfoam-cube/case.foam'))
foam.CreateCellToPointOff()
foam.UpdateInformation()
series = vtkExodusIIWriter()
series.SetFileName(str(root / 'fixtures/phase-04/cube-time.e'))
series.SetInputConnection(foam.GetOutputPort())
series.WriteAllTimeStepsOn()
if series.Write() != 1:
    raise RuntimeError('could not write cube-time.e')

# Add a node set and a side set to a copy of the static Exodus fixture.
import shutil
from scipy.io import netcdf_file
sets_path = root / 'fixtures/phase-04/cube-sets.e'
shutil.copy(root / 'fixtures/phase-04/cube.e', sets_path)
with netcdf_file(sets_path, 'a', mmap=False) as f:
    for name, size in [('num_node_sets', 1), ('num_nod_ns1', 4), ('num_side_sets', 1), ('num_side_ss1', 1)]:
        f.createDimension(name, size)
    for name, dimension, values in [
        ('ns_status', 'num_node_sets', [1]), ('ns_prop1', 'num_node_sets', [7]),
        ('node_ns1', 'num_nod_ns1', [1, 2, 3, 4]), ('ss_status', 'num_side_sets', [1]),
        ('ss_prop1', 'num_side_sets', [8]), ('elem_ss1', 'num_side_ss1', [1]),
        ('side_ss1', 'num_side_ss1', [1]),
    ]:
        variable = f.createVariable(name, 'i', (dimension,))
        variable[:] = values
        if name.endswith('prop1'):
            variable.name = b'ID'
