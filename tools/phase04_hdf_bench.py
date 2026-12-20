#!/usr/bin/env python3
"""Compare VTKHDF layouts through the production adapter; requires h5py, numpy, VTK."""
import hashlib, json, subprocess, sys, tempfile, time
from pathlib import Path
import h5py
import numpy as np
from vtkmodules.vtkCommonDataModel import vtkImageData
from vtkmodules.vtkIOHDF import vtkHDFWriter
from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader
from vtkmodules.util.numpy_support import numpy_to_vtk, vtk_to_numpy

ROOT = Path(__file__).resolve().parent.parent
worker = ROOT / 'tools/vtk-adapter/worker.py'
with tempfile.TemporaryDirectory(prefix='isogaze-hdf-') as tmp:
    tmp = Path(tmp)
    image = vtkImageData()
    image.SetDimensions(41, 41, 41)
    values = np.arange(40**3, dtype=np.float64) * 0.25
    field = numpy_to_vtk(values, deep=True)
    field.SetName('pressure')
    image.GetCellData().AddArray(field)
    source = tmp / 'source.vtkhdf'
    writer = vtkHDFWriter()
    writer.SetFileName(str(source))
    writer.SetInputDataObject(image)
    if writer.Write() != 1: raise RuntimeError('VTK fixture generation failed')
    variants = [('aligned',40,None), ('pathological',1,None), ('aligned_gzip',40,'gzip'), ('pathological_gzip',1,'gzip')]
    paths = {}
    for name, chunk, compression in variants:
        dest = tmp / (name + '.vtkhdf')
        with h5py.File(source) as src, h5py.File(dest, 'w') as dst:
            def copy_group(old, new):
                for k,v in old.attrs.items(): new.attrs[k] = v
                for k,obj in old.items():
                    if isinstance(obj, h5py.Group): copy_group(obj, new.create_group(k))
                    else:
                        data = obj[()]
                        kwargs = {}
                        if obj.ndim and obj.size > 1:
                            kwargs = dict(chunks=(min(chunk,obj.shape[0]), *obj.shape[1:]), compression=compression)
                        out = new.create_dataset(k, data=data, **kwargs)
                        for key,value in obj.attrs.items(): out.attrs[key] = value
            copy_group(src, dst)
            dataset = dst['VTKHDF/CellData/pressure']
            assert np.array_equal(dataset[:].ravel(), values)
            print(json.dumps(dict(variant=name, bytes=dest.stat().st_size, chunks=dataset.chunks, compression=dataset.compression)),file=sys.stderr)
        paths[name] = dest
    print('variant,trial,elapsed_us,output_bytes,sha256,points,cells',flush=True)
    expected = None
    for trial in range(5):
        order = variants[trial % len(variants):] + variants[:trial % len(variants)]
        if trial % 2: order.reverse()
        for name, _, _ in order:
            output = tmp / 'output.vtu'
            output.unlink(missing_ok=True)
            request = dict(format='vtkhdf', source=str(paths[name]), output=str(output), point_arrays=[], cell_arrays=['pressure'])
            start = time.monotonic_ns()
            run = subprocess.run([sys.executable,str(worker)],input=json.dumps(request),capture_output=True,text=True)
            elapsed = (time.monotonic_ns() - start) // 1000
            if run.returncode: raise RuntimeError(f'{name}: {run.stderr} {run.stdout}')
            result = json.loads(run.stdout)
            reader = vtkXMLUnstructuredGridReader()
            reader.SetFileName(str(output))
            reader.Update()
            mesh = reader.GetOutput()
            pressure = mesh.GetCellData().GetArray('pressure')
            if pressure is None or not np.array_equal(vtk_to_numpy(pressure), values):
                raise RuntimeError(f'{name}: output pressure mismatch')
            if mesh.GetBounds() != (0., 40., 0., 40., 0., 40.):
                raise RuntimeError(f'{name}: output bounds mismatch')
            digest = hashlib.sha256(output.read_bytes()).hexdigest()
            signature = (digest,result['point_count'],result['cell_count'])
            if signature[1:] != (41**3,40**3): raise RuntimeError(f'wrong result {signature}')
            if expected is None: expected = signature
            if signature != expected: raise RuntimeError(f'mismatched output {name}: {signature} vs {expected}')
            print(f'{name},{trial},{elapsed},{output.stat().st_size},{digest},{signature[1]},{signature[2]}',flush=True)
