#!/usr/bin/env python3
"""Selective-ROI VTKHDF chunk-layout comparison; requires h5py, numpy, VTK (PYTHONPATH for h5py/numpy).

Compares one 3D cell-data ROI read from layouts of the same 256^3 float64 field. Two paths are timed:
h5py hyperslab and the stock vtkHDFReader with an update extent. This does NOT go through the
production adapter, which has no ROI request. Stored-chunk counters come from the HDF5 chunk index.
"""
import argparse, itertools, json, os, platform, statistics, subprocess, sys, tempfile, time
from pathlib import Path
import h5py
import numpy as np
from vtkmodules.vtkCommonDataModel import vtkImageData
from vtkmodules.vtkCommonExecutionModel import vtkStreamingDemandDrivenPipeline as S
from vtkmodules.vtkIOHDF import vtkHDFReader, vtkHDFWriter
from vtkmodules.util.numpy_support import numpy_to_vtk, vtk_to_numpy

p = argparse.ArgumentParser()
p.add_argument('--cells', type=int, default=256)
p.add_argument('--roi-cells', type=int, default=32)
p.add_argument('--trials', type=int, default=9)
p.add_argument('--adapter', action='store_true', help='also time the production Rust adapter (release probe phase04_hdf_adapter)')
a = p.parse_args()
N, R = a.cells, a.roi_cells
lo = N // 2 - R // 2 + 3  # ROI is offset 3 cells from 32-cell chunk edges, so it straddles 2 chunks per axis (8 chunks)
roi = tuple(slice(lo, lo + R) for _ in range(3))
point_extent = [lo, lo + R] * 3

variants = [
    ('contiguous', None, None),
    ('chunk32_cube', (32, 32, 32), None),
    ('chunk32_cube_gzip', (32, 32, 32), 'gzip'),
    ('slab_1xNxN', (1, N, N), None),
    ('slab_1xNxN_gzip', (1, N, N), 'gzip'),
    ('tiny_1x1x16', (1, 1, 16), None),
    ('tiny_1x1x16_gzip', (1, 1, 16), 'gzip'),
]

def touched(ds, box):
    """Chunks intersecting the ROI and their stored bytes, from the HDF5 chunk index."""
    if ds.chunks is None:
        return 1, ds.id.get_storage_size()
    count = size = 0
    ranges = [range((s.start // c) * c, s.stop, c) for s, c in zip(box, ds.chunks)]
    for corner in itertools.product(*ranges):
        info = ds.id.get_chunk_info_by_coord(corner)
        count += 1
        size += info.size
    return count, size

with tempfile.TemporaryDirectory(prefix='isogaze-hdf-roi-') as tmp:
    tmp = Path(tmp)
    image = vtkImageData(); image.SetDimensions(N + 1, N + 1, N + 1)
    values = np.arange(N**3, dtype=np.float64)
    field = numpy_to_vtk(values, deep=True); field.SetName('pressure')
    image.GetCellData().AddArray(field)
    src = tmp / 'source.vtkhdf'
    w = vtkHDFWriter(); w.SetFileName(str(src)); w.SetInputDataObject(image)
    if w.Write() != 1: raise SystemExit('fixture write failed')
    del image, field
    expected = values.reshape(N, N, N)[roi]
    paths, meta = {}, {}
    for name, chunks, comp in variants:
        dst = tmp / f'{name}.vtkhdf'
        with h5py.File(src) as s, h5py.File(dst, 'w') as d:
            def copy(old, new):
                for k, v in old.attrs.items(): new.attrs[k] = v
                for k, obj in old.items():
                    if isinstance(obj, h5py.Group): copy(obj, new.create_group(k))
                    else:
                        kw = dict(chunks=chunks, compression=comp) if (chunks or comp) and obj.ndim == 3 else {}
                        o = new.create_dataset(k, data=obj[()], **kw)
                        for kk, vv in obj.attrs.items(): o.attrs[kk] = vv
            copy(s, d)
        with h5py.File(dst) as f:
            ds = f['VTKHDF/CellData/pressure']
            if not np.array_equal(ds[roi], expected): raise SystemExit(f'{name}: roi mismatch')
            n, size = touched(ds, roi)
            meta[name] = dict(file_bytes=dst.stat().st_size, chunks=ds.chunks, compression=ds.compression,
                              stored_bytes=ds.id.get_storage_size(), roi_chunks=n, roi_stored_bytes=size,
                              total_chunks=(ds.id.get_num_chunks() if ds.chunks else 1))
        paths[name] = dst
    print(json.dumps(dict(cells=N, roi=R, roi_logical_bytes=R**3 * 8, field_logical_bytes=N**3 * 8,
                          python=platform.python_version(), h5py=h5py.__version__, hdf5=h5py.version.hdf5_version,
                          numpy=np.__version__, layouts=meta)), file=sys.stderr)

    def read_h5py(path):
        with h5py.File(path) as f:
            return f['VTKHDF/CellData/pressure'][roi]

    def read_vtk(path):
        r = vtkHDFReader(); r.SetFileName(str(path)); r.UpdateInformation()
        r.GetOutputInformation(0).Set(S.UPDATE_EXTENT(), point_extent, 6)
        r.Update()
        out = r.GetOutput()
        arr = vtk_to_numpy(out.GetCellData().GetArray('pressure'))
        if out.GetNumberOfCells() != R**3: raise SystemExit('vtk roi cell count')
        return arr.reshape(R, R, R)

    root = Path(__file__).resolve().parent.parent
    probe = root / 'target/release/examples/phase04_hdf_adapter'
    expected_sum = float(expected.sum())

    def read_adapter(path):
        # Production path: Rust read_adapter -> supervised worker.py -> VTU -> core decode; the probe
        # verifies cell count and the exact pressure sum, and reports its own elapsed time.
        env = dict(os.environ, ISOGAZE_VTK_PYTHON=sys.executable)
        run = subprocess.run([str(probe), str(path), *map(str, point_extent), str(R**3), repr(expected_sum)],
                             capture_output=True, text=True, env=env)
        if run.returncode: raise SystemExit(f'adapter failed: {run.stderr}')
        return int(run.stdout.split(',')[0])

    print('variant,method,trial,elapsed_us,roi_chunks,roi_stored_bytes')
    names = [v[0] for v in variants]
    for trial in range(a.trials):
        k = trial % len(names)
        order = names[k:] + names[:k]
        if trial % 2: order.reverse()
        for name in order:
            methods = [('h5py', read_h5py), ('vtk', read_vtk)] + ([('adapter', read_adapter)] if a.adapter else [])
            for method, fn in methods:
                t = time.monotonic_ns()
                got = fn(paths[name])
                us = (time.monotonic_ns() - t) // 1000
                if method == 'adapter': us = got
                elif not np.array_equal(got, expected): raise SystemExit(f'{name}/{method}: wrong ROI data')
                m = meta[name]
                print(f'{name},{method},{trial},{us},{m["roi_chunks"]},{m["roi_stored_bytes"]}', flush=True)
