#!/usr/bin/env python3
"""B04 synthetic 72-partition OpenFOAM selective vs baseline comparison."""
import argparse
import atexit
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader, vtkXMLUnstructuredGridWriter
from vtkmodules.vtkCommonCore import vtkVersion

try:
    import numpy as np
    from vtkmodules.util.numpy_support import vtk_to_numpy
except Exception:
    np = None
    vtk_to_numpy = None

ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = ROOT / 'fixtures/phase-04/openfoam-decomposed/processor0'
WORKER = ROOT / 'tools/vtk-adapter/worker.py'


def parse_args():
    parser = argparse.ArgumentParser()
    parser.add_argument('--partitions', type=int, default=72)
    parser.add_argument('--times', type=int, default=100)
    parser.add_argument('--trials', type=int, default=5)
    parser.add_argument(
        '--grid',
        default='1,1,1',
        help='hex cells per partition as nx,ny,nz (default 1,1,1; e.g. 20,10,10 for 2000 cells/partition)',
    )
    parser.add_argument(
        '--excluded-fields',
        type=int,
        default=1,
        help='number of excluded cell fields per time (q, q2, ...)',
    )
    parser.add_argument(
        '--excluded-type',
        choices=('scalar', 'tensor'),
        default='scalar',
        help='OpenFOAM field class for excluded arrays (volScalarField or volTensorField)',
    )
    parser.add_argument(
        '--target-gb',
        type=float,
        default=None,
        help='target decimal gigabytes (1e9 bytes) of physically allocated generated case data; clamps safely to leave --headroom-gb free',
    )
    parser.add_argument(
        '--headroom-gb',
        type=float,
        default=12.0,
        help='minimum free decimal gigabytes (1e9 bytes) to preserve on the temp volume when --target-gb is used',
    )
    parser.add_argument(
        '--workers',
        type=int,
        default=4,
        help='writer threads for fixture generation',
    )
    parser.add_argument(
        '--temp-root',
        default=None,
        help='parent directory for the dedicated temporary benchmark directory (defaults to system temp dir)',
    )
    parser.add_argument('--trace', action='store_true', help='run extra macOS dyld diagnostics outside timed trials')
    args = parser.parse_args()
    if args.partitions < 1 or args.times < 3 or args.trials < 1 or args.excluded_fields < 1 or args.workers < 1:
        parser.error('require positive partitions, trials, excluded-fields, workers and at least 3 times')
    if args.target_gb is not None and args.target_gb <= 0:
        parser.error('--target-gb must be positive')
    if args.headroom_gb < 1.0:
        parser.error('--headroom-gb must be at least 1.0 GB')
    parts = [int(v) for v in args.grid.split(',')]
    if len(parts) != 3 or any(v < 1 for v in parts):
        parser.error('--grid must be nx,ny,nz positive integers')
    args.dims = tuple(parts)
    return args


def make_hex_polymesh(nx, ny, nz, x0):
    def pid(i, j, k):
        return i + (nx + 1) * (j + (ny + 1) * k)

    def cid(i, j, k):
        return i + nx * (j + ny * k)

    pts = [f'({x0 + i} {j} {k})' for k in range(nz + 1) for j in range(ny + 1) for i in range(nx + 1)]
    internal_faces, owners, neighbours = [], [], []
    for k in range(nz):
        for j in range(ny):
            for i in range(nx - 1):
                internal_faces.append((pid(i + 1, j, k), pid(i + 1, j + 1, k), pid(i + 1, j + 1, k + 1), pid(i + 1, j, k + 1)))
                owners.append(cid(i, j, k))
                neighbours.append(cid(i + 1, j, k))
    for k in range(nz):
        for j in range(ny - 1):
            for i in range(nx):
                internal_faces.append((pid(i, j + 1, k), pid(i, j + 1, k + 1), pid(i + 1, j + 1, k + 1), pid(i + 1, j + 1, k)))
                owners.append(cid(i, j, k))
                neighbours.append(cid(i, j + 1, k))
    for k in range(nz - 1):
        for j in range(ny):
            for i in range(nx):
                internal_faces.append((pid(i, j, k + 1), pid(i + 1, j, k + 1), pid(i + 1, j + 1, k + 1), pid(i, j + 1, k + 1)))
                owners.append(cid(i, j, k))
                neighbours.append(cid(i, j, k + 1))

    n_internal = len(internal_faces)
    boundary_faces = []
    for k in range(nz):
        for j in range(ny):
            boundary_faces.append(((pid(0, j, k), pid(0, j, k + 1), pid(0, j + 1, k + 1), pid(0, j + 1, k)), cid(0, j, k)))
            boundary_faces.append(((pid(nx, j, k), pid(nx, j + 1, k), pid(nx, j + 1, k + 1), pid(nx, j, k + 1)), cid(nx - 1, j, k)))
    for k in range(nz):
        for i in range(nx):
            boundary_faces.append(((pid(i, 0, k), pid(i + 1, 0, k), pid(i + 1, 0, k + 1), pid(i, 0, k + 1)), cid(i, 0, k)))
            boundary_faces.append(((pid(i, ny, k), pid(i, ny, k + 1), pid(i + 1, ny, k + 1), pid(i + 1, ny, k)), cid(i, ny - 1, k)))
    for j in range(ny):
        for i in range(nx):
            boundary_faces.append(((pid(i, j, 0), pid(i, j + 1, 0), pid(i + 1, j + 1, 0), pid(i + 1, j, 0)), cid(i, j, 0)))
            boundary_faces.append(((pid(i, j, nz), pid(i + 1, j, nz), pid(i + 1, j + 1, nz), pid(i, j + 1, nz)), cid(i, j, nz - 1)))

    faces = internal_faces + [f for f, _ in boundary_faces]
    owners += [o for _, o in boundary_faces]
    hdr = lambda cls, obj: f'FoamFile\n{{\n version 2.0;\n format ascii;\n class {cls};\n object {obj};\n}}\n'
    return (
        hdr('vectorField', 'points') + f'{len(pts)}\n(\n' + '\n'.join(pts) + '\n)\n',
        hdr('faceList', 'faces') + f'{len(faces)}\n(\n' + '\n'.join(f'4({a} {b} {c} {d})' for a, b, c, d in faces) + '\n)\n',
        hdr('labelList', 'owner') + f'{len(owners)}\n(\n' + '\n'.join(map(str, owners)) + '\n)\n',
        hdr('labelList', 'neighbour') + f'{len(neighbours)}\n(\n' + '\n'.join(map(str, neighbours)) + '\n)\n',
        hdr('polyBoundaryMesh', 'boundary') + f'1\n(\nwalls\n{{\n type wall;\n nFaces {len(boundary_faces)};\n startFace {n_internal};\n}}\n)\n',
    )


def field_names(excluded_count):
    return ['q'] + [f'q{i}' for i in range(2, excluded_count + 1)]


def build_excluded_body(fname, ncells, excluded_type):
    if excluded_type == 'tensor':
        vals = '\n'.join(
            f'({9000.0 + i * 0.25:.15e} {9001.0 + i * 0.25:.15e} {9002.0 + i * 0.25:.15e} '
            f'{9003.0 + i * 0.25:.15e} {9004.0 + i * 0.25:.15e} {9005.0 + i * 0.25:.15e} '
            f'{9006.0 + i * 0.25:.15e} {9007.0 + i * 0.25:.15e} {9008.0 + i * 0.25:.15e})'
            for i in range(ncells)
        )
        return (
            f'FoamFile\n{{\n version 2.0;\n format ascii;\n class volTensorField;\n object {fname};\n}}\n'
            f'dimensions [0 0 0 0 0 0 0];\n'
            f'internalField nonuniform List<tensor>\n{ncells}\n(\n{vals}\n)\n;\n'
            f'boundaryField\n{{\n walls {{ type zeroGradient; }}\n}}\n'
        ).encode('ascii')
    vals = '\n'.join(f'{9000.0 + i * 0.25:.6f}' for i in range(ncells))
    return (
        f'FoamFile\n{{\n version 2.0;\n format ascii;\n class volScalarField;\n object {fname};\n}}\n'
        f'dimensions [0 2 -2 0 0 0 0];\n'
        f'internalField nonuniform List<scalar>\n{ncells}\n(\n{vals}\n)\n;\n'
        f'boundaryField\n{{\n walls {{ type zeroGradient; }}\n}}\n'
    ).encode('ascii')


def align_up_4k(size):
    return ((size + 4095) // 4096) * 4096


def plan_target_layout(args, free_before):
    nx, ny, nz = args.dims
    ncells = nx * ny * nz
    headroom_bytes = int(args.headroom_gb * 1e9)
    if args.target_gb is None:
        return args.excluded_fields, None, None

    requested_bytes = int(args.target_gb * 1e9)
    max_safe = max(0, free_before - headroom_bytes)
    if max_safe < 10_000_000:
        raise RuntimeError(
            f'insufficient free disk space ({free_before} B) to keep {headroom_bytes} B headroom'
        )
    effective_target = min(requested_bytes, max_safe)
    sample_q = build_excluded_body('q', ncells, args.excluded_type)
    q_alloc = align_up_4k(len(sample_q))
    sample_p_len = 256 + ncells * 12
    p_alloc = align_up_4k(sample_p_len)
    slots = args.partitions * args.times
    # Estimate constant/polyMesh overhead roughly (~5 files * 4KB..1MB per partition)
    pts, fcs, own, nei, bnd = make_hex_polymesh(nx, ny, nz, 0)
    mesh_alloc = args.partitions * sum(align_up_4k(len(x)) for x in (pts, fcs, own, nei, bnd))
    remaining = max(0, effective_target - mesh_alloc - slots * p_alloc)
    computed_excluded = max(1, remaining // max(1, slots * q_alloc))
    return int(computed_excluded), requested_bytes, effective_target


def make_case(case, args, excluded_count, headroom_guard_bytes):
    case.mkdir()
    (case / 'case.foam').touch()
    nx, ny, nz = args.dims
    ncells = nx * ny * nz
    excluded = field_names(excluded_count)

    if args.dims == (1, 1, 1) and args.excluded_type == 'scalar':
        points = (TEMPLATE / 'constant/polyMesh/points').read_text()
        original = (TEMPLATE / '0/p').read_text()
        for rank in range(args.partitions):
            target = case / f'processor{rank}'
            shutil.copytree(TEMPLATE / 'constant', target / 'constant')
            shifted, n = re.subn(r'(?m)^\((\d+) (\d+) (\d+)\)$', lambda m: f'({int(m[1]) + rank} {m[2]} {m[3]})', points)
            if n != 8:
                raise RuntimeError('point template changed')
            (target / 'constant/polyMesh/points').write_text(shifted)
            for step in range(args.times):
                t = target / str(step)
                t.mkdir()
                (t / 'p').write_text(original.replace('uniform 135;', f'uniform {1000 + rank + 100 * step};'))
                for idx, fname in enumerate(excluded):
                    (t / fname).write_text(
                        original.replace('object p;', f'object {fname};').replace(
                            'uniform 135;', f'uniform {9000 + idx * 1000 + rank + 100 * step};'
                        )
                    )
        files = [p for p in case.rglob('*') if p.is_file()]
        return (
            len(files),
            sum(p.stat().st_size for p in files),
            sum(p.stat().st_blocks * 512 for p in files),
        )

    q_templates = [(fname, build_excluded_body(fname, ncells, args.excluded_type)) for fname in excluded]
    p_header = (
        f'FoamFile\n{{\n version 2.0;\n format ascii;\n class volScalarField;\n object p;\n}}\n'
        f'dimensions [0 2 -2 0 0 0 0];\n'
        f'internalField nonuniform List<scalar>\n{ncells}\n(\n'
    ).encode('ascii')
    p_footer = b'\n)\n;\nboundaryField\n{\n walls { type zeroGradient; }\n}\n'

    # Base mesh templates (faces/owner/neighbour/boundary are identical across partitions; points shifted by rank*nx)
    _, fcs_s, own_s, nei_s, bnd_s = make_hex_polymesh(nx, ny, nz, 0)
    fcs_b = fcs_s.encode('ascii')
    own_b = own_s.encode('ascii')
    nei_b = nei_s.encode('ascii')
    bnd_b = bnd_s.encode('ascii')

    def write_partition(rank):
        if headroom_guard_bytes is not None:
            free_now = shutil.disk_usage(case).free
            if free_now < headroom_guard_bytes:
                raise RuntimeError(
                    f'aborted fixture generation at processor{rank}: free space {free_now} B dropped below safety guard {headroom_guard_bytes} B'
                )
        target = case / f'processor{rank}'
        pm = target / 'constant/polyMesh'
        pm.mkdir(parents=True)
        pts_s, _, _, _, _ = make_hex_polymesh(nx, ny, nz, rank * nx)
        file_count = 0
        logical_bytes = 0
        allocated_bytes = 0

        def write_counted(path, payload):
            nonlocal file_count, logical_bytes, allocated_bytes
            with open(path, 'wb') as out:
                out.write(payload)
            st = os.stat(path)
            file_count += 1
            logical_bytes += st.st_size
            allocated_bytes += st.st_blocks * 512

        write_counted(pm / 'points', pts_s.encode('ascii'))
        write_counted(pm / 'faces', fcs_b)
        write_counted(pm / 'owner', own_b)
        write_counted(pm / 'neighbour', nei_b)
        write_counted(pm / 'boundary', bnd_b)

        for step in range(args.times):
            t = target / str(step)
            t.mkdir()
            base = 1000 + rank + 100 * step
            p_vals = '\n'.join(str(base + i) for i in range(ncells)).encode('ascii')
            write_counted(t / 'p', p_header + p_vals + p_footer)
            for fname, body in q_templates:
                write_counted(t / fname, body)
        return file_count, logical_bytes, allocated_bytes

    total_files = 1  # case.foam
    total_logical = 0
    total_allocated = 0
    with ThreadPoolExecutor(max_workers=min(args.workers, args.partitions)) as pool:
        for fc, lb, ab in pool.map(write_partition, range(args.partitions)):
            total_files += fc
            total_logical += lb
            total_allocated += ab
    return total_files, total_logical, total_allocated


def normalize(source, dest, selected, excluded):
    reader = vtkXMLUnstructuredGridReader()
    reader.SetFileName(str(source))
    reader.Update()
    grid = reader.GetOutput()
    has_excluded = any(grid.GetCellData().GetArray(name) is not None for name in excluded)
    if has_excluded == selected:
        raise RuntimeError('unexpected excluded field presence before normalization')
    for name in excluded:
        grid.GetCellData().RemoveArray(name)
    writer = vtkXMLUnstructuredGridWriter()
    writer.SetFileName(str(dest))
    writer.SetInputData(grid)
    writer.SetDataModeToAscii()
    writer.SetCompressorTypeToNone()
    if writer.Write() != 1:
        raise RuntimeError('normalization failed')


def verify(output, step, args):
    nx, ny, nz = args.dims
    ncells = nx * ny * nz
    npts = (nx + 1) * (ny + 1) * (nz + 1)
    expected_cells = args.partitions * ncells
    expected_points = args.partitions * npts
    reader = vtkXMLUnstructuredGridReader()
    reader.SetFileName(str(output))
    reader.Update()
    grid = reader.GetOutput()
    arr = grid.GetCellData().GetArray('p')
    expected_bounds = (0.0, float(args.partitions * nx), 0.0, float(ny), 0.0, float(nz))
    if (
        grid.GetNumberOfCells() != expected_cells
        or grid.GetNumberOfPoints() != expected_points
        or tuple(grid.GetBounds()) != expected_bounds
        or arr is None
    ):
        raise RuntimeError('mesh or field mismatch')
    if grid.GetCellData().GetNumberOfArrays() != 1 or grid.GetPointData().GetNumberOfArrays() != 0:
        raise RuntimeError('unexpected arrays in normalized output')

    if np is not None and vtk_to_numpy is not None:
        cell_types = vtk_to_numpy(grid.GetCellTypesArray())
        if not np.all(cell_types == 12):
            raise RuntimeError('wrong cell topology')
        offsets = vtk_to_numpy(grid.GetCells().GetOffsetsArray())
        if not np.all(np.diff(offsets) == 8):
            raise RuntimeError('wrong cell arity')
        conn = vtk_to_numpy(grid.GetCells().GetConnectivityArray()).reshape(expected_cells, 8)
        pts = vtk_to_numpy(grid.GetPoints().GetData())
        cell_pts = pts[conn]  # (expected_cells, 8, 3)
        mins = cell_pts.min(axis=1)
        maxs = cell_pts.max(axis=1)
        if not np.all((maxs - mins) == 1.0):
            raise RuntimeError('unexpected cell geometry')
        gx = np.rint(mins[:, 0]).astype(np.int64)
        gy = np.rint(mins[:, 1]).astype(np.int64)
        gz = np.rint(mins[:, 2]).astype(np.int64)
        rank = gx // nx
        lx = gx - rank * nx
        local_cid = lx + nx * (gy + ny * gz)
        expected_p = (1000 + rank + 100 * step + (0 if ncells == 1 else local_cid)).astype(np.float64)
        pressures = vtk_to_numpy(arr).astype(np.float64)
        if np.any(rank < 0) or np.any(rank >= args.partitions) or not np.array_equal(pressures, expected_p):
            raise RuntimeError('cell pressure mismatch')
        linear_key = gx * (ny * nz) + gy * nz + gz
        order = np.argsort(linear_key)
        if not np.array_equal(linear_key[order], np.arange(expected_cells, dtype=np.int64)):
            raise RuntimeError('duplicate or missing cells')
        hasher = hashlib.sha256()
        hasher.update(gx[order].tobytes())
        hasher.update(gy[order].tobytes())
        hasher.update(gz[order].tobytes())
        hasher.update(pressures[order].tobytes())
        return hasher.hexdigest()

    cells = []
    for i in range(expected_cells):
        cell = grid.GetCell(i)
        if cell.GetCellType() != 12 or cell.GetNumberOfPoints() != 8:
            raise RuntimeError('wrong cell topology')
        xs = [grid.GetPoint(cell.GetPointId(j))[0] for j in range(8)]
        ys = [grid.GetPoint(cell.GetPointId(j))[1] for j in range(8)]
        zs = [grid.GetPoint(cell.GetPointId(j))[2] for j in range(8)]
        gx, gy, gz = int(min(xs)), int(min(ys)), int(min(zs))
        if (max(xs) - min(xs), max(ys) - min(ys), max(zs) - min(zs)) != (1.0, 1.0, 1.0):
            raise RuntimeError('unexpected cell geometry')
        rank = gx // nx
        lx = gx - rank * nx
        local_cid = lx + nx * (gy + ny * gz)
        expected_p = 1000 + rank + 100 * step + (0 if ncells == 1 else local_cid)
        pressure = arr.GetTuple1(i)
        if rank < 0 or rank >= args.partitions or pressure != expected_p:
            raise RuntimeError(f'cell pressure mismatch at ({gx},{gy},{gz}): got {pressure}, expected {expected_p}')
        cells.append((gx, gy, gz, pressure))
    cells.sort()
    if len(set((c[0], c[1], c[2]) for c in cells)) != expected_cells:
        raise RuntimeError('duplicate or missing cells')
    return hashlib.sha256(json.dumps(cells, separators=(',', ':')).encode()).hexdigest()


def run_worker(request, env=None):
    result = subprocess.run([sys.executable, str(WORKER)], input=json.dumps(request), text=True, capture_output=True, env=env)
    if result.returncode:
        raise RuntimeError(result.stderr + '\n' + result.stdout)
    return json.loads(result.stdout), result.stderr


def parse_trace(stderr):
    stats = {}
    for line in stderr.splitlines():
        if line.startswith('ISOGAZE_TRACE '):
            stats.update(json.loads(line.split(' ', 1)[1]))
        elif line.startswith('ISOGAZE_TRACE_CHARS '):
            stats.update(json.loads(line.split(' ', 1)[1]))
    return stats


def run_mode(mode, case, temp, steps, trial, args, excluded, env=None):
    nx, ny, nz = args.dims
    expected_cells = args.partitions * nx * ny * nz
    expected_points = args.partitions * (nx + 1) * (ny + 1) * (nz + 1)
    selected = mode == 'selected_batch'
    trace_totals = {}
    signatures = []
    sizes = 0
    total_ns = 0

    if mode in ('selected_batch', 'baseline_batch'):
        outputs = [temp / f'out-{mode}-{trial}-{step}.vtu' for step in steps]
        request = {
            'format': 'openfoam_decomposed',
            'source': str(case / 'case.foam'),
            'times': [float(s) for s in steps],
            'outputs': [str(p) for p in outputs],
            'block': 'internalMesh',
            'point_arrays': [],
            'cell_arrays': ['p'] if selected else None,
            'disable_selective_view': not selected,
        }
        start = time.perf_counter_ns()
        response, stderr = run_worker(request, env=env)
        if response.get('status') != 'ok' or len(response.get('results', [])) != len(steps):
            raise RuntimeError('batch worker error')
        if selected and (not response.get('topology_reused') or not response.get('projection_pushed_down')):
            raise RuntimeError('selective batch did not report topology reuse and pushed-down projection')
        for item in response['results']:
            if item['cell_count'] != expected_cells or item['point_count'] != expected_points:
                raise RuntimeError('incorrect output counts')
        normalized_paths = [temp / f'norm-{mode}-{trial}-{step}.vtu' for step in steps]
        for out_path, norm_path in zip(outputs, normalized_paths):
            normalize(out_path, norm_path, selected, excluded)
        total_ns = time.perf_counter_ns() - start
        if env is not None:
            trace_totals = parse_trace(stderr)
        for step, out_path, norm_path in zip(steps, outputs, normalized_paths):
            sizes += norm_path.stat().st_size
            signatures.append(verify(norm_path, step, args))
            out_path.unlink()
            norm_path.unlink()
    elif mode == 'baseline_per_step':
        for step in steps:
            out_path = temp / f'out-{mode}-{trial}-{step}.vtu'
            norm_path = temp / f'norm-{mode}-{trial}-{step}.vtu'
            request = {
                'format': 'openfoam_decomposed',
                'source': str(case / 'case.foam'),
                'output': str(out_path),
                'time': float(step),
                'block': 'internalMesh',
                'point_arrays': [],
                'cell_arrays': None,
                'disable_selective_view': True,
            }
            start = time.perf_counter_ns()
            response, stderr = run_worker(request, env=env)
            if (
                response.get('status') != 'ok'
                or response['cell_count'] != expected_cells
                or response['point_count'] != expected_points
            ):
                raise RuntimeError('per-step worker error or incorrect output')
            normalize(out_path, norm_path, False, excluded)
            total_ns += time.perf_counter_ns() - start
            if env is not None:
                step_trace = parse_trace(stderr)
                for k, v in step_trace.items():
                    trace_totals[k] = trace_totals.get(k, 0) + v
            sizes += norm_path.stat().st_size
            signatures.append(verify(norm_path, step, args))
            out_path.unlink()
            norm_path.unlink()
    else:
        raise ValueError(mode)

    signature = hashlib.sha256(''.join(signatures).encode()).hexdigest()
    return total_ns // 1000, sizes, signature, trace_totals


def main():
    args = parse_args()
    temp_dir = Path(tempfile.mkdtemp(prefix='isogaze-foam-b04-', dir=args.temp_root)).resolve()

    def cleanup():
        if temp_dir.exists():
            shutil.rmtree(temp_dir, ignore_errors=True)

    atexit.register(cleanup)

    def handle_signal(signum, _frame):
        cleanup()
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, handle_signal)
    signal.signal(signal.SIGTERM, handle_signal)

    try:
        case = temp_dir / 'case'
        free_before = shutil.disk_usage(temp_dir).free
        excluded_count, requested_bytes, effective_target = plan_target_layout(args, free_before)
        excluded = field_names(excluded_count)
        nx, ny, nz = args.dims
        headroom_guard = int(args.headroom_gb * 1e9) if args.target_gb is not None else None
        if args.target_gb is None:
            estimated = args.partitions * (args.times * (1 + excluded_count) + 5) * max(8192, nx * ny * nz * 24)
            if free_before < estimated + 512 * 1024 ** 2:
                raise RuntimeError('insufficient free space for the synthetic fixture')

        gen_start = time.perf_counter()
        file_count, logical, allocated = make_case(case, args, excluded_count, headroom_guard)
        gen_seconds = time.perf_counter() - gen_start
        free_after = shutil.disk_usage(temp_dir).free
        df_delta = max(0, free_before - free_after)

        meta_parts = [
            f'partitions={args.partitions}',
            f'times={args.times}',
            f'grid={nx}x{ny}x{nz}',
            f'excluded_fields={excluded_count}',
            f'excluded_type={args.excluded_type}',
            f'files={file_count}',
            f'logical_bytes={logical}',
            f'allocated_bytes={allocated}',
            f'df_used_delta_bytes={df_delta}',
            f'free_before_bytes={free_before}',
            f'free_after_bytes={free_after}',
            f'gen_seconds={gen_seconds:.2f}',
            f'vtk_version={vtkVersion.GetVTKVersion()}',
            f'worker_sha256={hashlib.sha256(WORKER.read_bytes()).hexdigest()}',
        ]
        if requested_bytes is not None:
            meta_parts.append(f'requested_target_bytes={requested_bytes}')
            meta_parts.append(f'effective_target_bytes={effective_target}')
        print(' '.join(meta_parts), file=sys.stderr, flush=True)

        print('mode,trial,selected_times,elapsed_us,output_bytes,signature', flush=True)
        steps = [0, args.times // 2, args.times - 1]
        modes = ['selected_batch', 'baseline_batch', 'baseline_per_step']
        for trial in range(args.trials):
            order = modes[trial % len(modes):] + modes[:trial % len(modes)]
            sigs = {}
            for mode in order:
                elapsed_us, sizes, sig, _ = run_mode(mode, case, temp_dir, steps, trial, args, excluded)
                sigs[mode] = sig
                print(f'{mode},{trial},{"|".join(map(str, steps))},{elapsed_us},{sizes},{sig}', flush=True)
            if len(set(sigs.values())) != 1:
                raise RuntimeError(f'output signatures differed across modes: {sigs}')

        if args.trace:
            if sys.platform != 'darwin':
                raise RuntimeError('dyld trace requires macOS')
            dylib = temp_dir / 'trace.dylib'
            subprocess.run(['clang', '-dynamiclib', '-O2', '-o', str(dylib), str(ROOT / 'tools/phase04_macos_io_trace.c')], check=True)
            env = os.environ.copy()
            env['DYLD_INSERT_LIBRARIES'] = str(dylib)
            env['ISOGAZE_TRACE_ROOT'] = str(case.resolve())

            single_out = temp_dir / 'trace-single.vtu'
            single_req = {
                'format': 'openfoam_decomposed',
                'source': str(case / 'case.foam'),
                'output': str(single_out),
                'time': float(steps[0]),
                'block': 'internalMesh',
                'point_arrays': [],
                'cell_arrays': ['p'],
            }
            _, single_stderr = run_worker(single_req, env=env)
            single_trace = parse_trace(single_stderr)
            single_out.unlink()
            print('trace ' + json.dumps({'mode': 'selected_single', 'times': [steps[0]], **single_trace}, sort_keys=True), file=sys.stderr, flush=True)

            traced = {}
            for mode in modes:
                _, _, _, stats = run_mode(mode, case, temp_dir, steps, 999, args, excluded, env=env)
                traced[mode] = stats
                print('trace ' + json.dumps({'mode': mode, 'times': steps, **stats}, sort_keys=True), file=sys.stderr, flush=True)

            sel = traced['selected_batch']
            base_batch = traced['baseline_batch']
            base_step = traced['baseline_per_step']
            if not sel.get('p_fopen') or not sel.get('p_fread_bytes'):
                raise RuntimeError('selected trace did not observe expected pressure reads')
            if sel.get('q_fopen', -1) != 0 or sel.get('q_fread_bytes', -1) != 0 or sel.get('q_bytes', -1) != 0:
                raise RuntimeError(f'selected path unexpectedly read an excluded q field: {sel}')
            if not base_batch.get('q_fread_bytes') or not base_step.get('q_fread_bytes'):
                raise RuntimeError('baseline trace did not observe excluded-field positive control')
            if len(excluded) > 1 and not base_batch.get('numbered_q_fopen'):
                raise RuntimeError('baseline trace did not observe numbered excluded fields')
            if sel.get('mesh_fopen') != single_trace.get('mesh_fopen'):
                raise RuntimeError(
                    f"expected topology reuse (mesh_fopen {sel.get('mesh_fopen')} == single-step {single_trace.get('mesh_fopen')})"
                )
            if base_step.get('mesh_fopen') != 3 * sel.get('mesh_fopen'):
                raise RuntimeError(
                    f"expected per-step baseline to reopen mesh 3x (got {base_step.get('mesh_fopen')} vs 3*{sel.get('mesh_fopen')})"
                )
    finally:
        cleanup()


if __name__ == '__main__':
    main()
