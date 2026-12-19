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
