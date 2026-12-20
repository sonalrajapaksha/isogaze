#!/usr/bin/env python3
"""Peak-footprint and refusal evidence for the Phase 04 product entry points (macOS).

Runs the release `isogaze` CLI under `/usr/bin/time -l` and keeps every run's raw stdout and
stderr. Inputs come from the existing generators: `tools/vtk-adapter/generate_fixtures.py`
(run in a scratch copy of the tree so committed fixtures are untouched) and the synthetic
decomposed OpenFOAM case builder in `tools/phase04_openfoam_bench.py`. Scaled ASCII VTUs are
generated here to relate measured footprint to the admission estimate.

    python3 tools/phase04_footprint_bench.py --out docs/data/phase-04-evidence/footprint
"""
import argparse
import csv
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
CLI = ROOT / 'target/release/isogaze'

p = argparse.ArgumentParser()
p.add_argument('--out', type=Path, required=True)
p.add_argument('--trials', type=int, default=3)
p.add_argument('--sizes', default='16,48,96,128,160', help='hex cells per axis for scaled VTUs')
p.add_argument('--partitions', type=int, default=72)
p.add_argument('--times', type=int, default=100)
args = p.parse_args()
if sys.platform != 'darwin':
    p.error('/usr/bin/time -l parsing supports macOS only')
if args.trials < 1:
    p.error('--trials must be positive')
python = os.environ.get('ISOGAZE_VTK_PYTHON') or sys.executable

subprocess.run(['cargo', 'build', '--release', '-p', 'isogaze'], cwd=ROOT, check=True, stderr=sys.stderr)
raw_dir = args.out / 'raw'
if raw_dir.exists():
    shutil.rmtree(raw_dir)
raw_dir.mkdir(parents=True)

ENV_KEYS = ['ISOGAZE_MEMORY_BUDGET_BYTES', 'ISOGAZE_STAGING_BUDGET_BYTES',
            'ISOGAZE_SHARED_BUDGET_BYTES', 'ISOGAZE_WORKER_MEMORY_BYTES']
FIELDS = ['scenario', 'trial', 'exit_code', 'wall_ms', 'input_bytes', 'proc_peak_rss',
          'proc_peak_footprint', 'worker_peak_footprint', 'worker_metric', 'held_memory',
          'held_staging', 'held_shared', 'limit_memory', 'limit_staging', 'limit_shared',
          'overrides', 'raw']
rows = []


def run(scenario, trial, argv, input_bytes, overrides=None):
    env = {k: v for k, v in os.environ.items() if k not in ENV_KEYS}
    env['ISOGAZE_VTK_PYTHON'] = python
    env['ISOGAZE_RESOURCE_REPORT'] = '1'
    env.update(overrides or {})
    started = time.perf_counter()
    result = subprocess.run(['/usr/bin/time', '-l', str(CLI), *argv], capture_output=True, text=True, env=env)
    wall_ms = (time.perf_counter() - started) * 1000
    rss = re.search(r'^\s*(\d+)\s+maximum resident set size', result.stderr, re.M)
    foot = re.search(r'^\s*(\d+)\s+peak memory footprint', result.stderr, re.M)
    report = {}
    for line in result.stderr.splitlines():
        if line.startswith('{"resource_report"'):
            report = json.loads(line)['resource_report']
    raw = raw_dir / f'{scenario}-{trial}.txt'
    raw.write_text(
        f'argv: {[str(CLI), *argv]}\noverrides: {overrides or {}}\nexit_code: {result.returncode}\n'
        f'--- stdout (first 4096 bytes) ---\n{result.stdout[:4096]}\n--- stderr ---\n{result.stderr}\n')
    held, limit = report.get('held', {}), report.get('limit', {})
    rows.append({
        'scenario': scenario, 'trial': trial, 'exit_code': result.returncode,
        'wall_ms': f'{wall_ms:.1f}', 'input_bytes': input_bytes,
        'proc_peak_rss': rss.group(1) if rss else '', 'proc_peak_footprint': foot.group(1) if foot else '',
        'worker_peak_footprint': report.get('worker_peak_footprint') or '',
        'worker_metric': report.get('worker_metric', ''),
        'held_memory': held.get('memory', ''), 'held_staging': held.get('staging', ''),
        'held_shared': held.get('shared', ''), 'limit_memory': limit.get('memory', ''),
        'limit_staging': limit.get('staging', ''), 'limit_shared': limit.get('shared', ''),
        'overrides': ';'.join(f'{k}={v}' for k, v in (overrides or {}).items()), 'raw': raw.name,
    })
    return result


def tree_bytes(path):
    path = Path(path)
    if path.is_file():
        return path.stat().st_size
    return sum(f.stat().st_size for f in path.rglob('*') if f.is_file())


def write_hex_vtu(path, n):
    """Structured hexahedral grid as ASCII UnstructuredGrid with one point and one cell scalar."""
    side = n + 1
    with path.open('w') as f:
        f.write('<?xml version="1.0"?>\n<VTKFile type="UnstructuredGrid" version="1.0" byte_order="LittleEndian">\n')
        f.write(f'<UnstructuredGrid>\n<Piece NumberOfPoints="{side**3}" NumberOfCells="{n**3}">\n')
        f.write('<PointData Scalars="temperature">\n<DataArray type="Float64" Name="temperature" format="ascii">\n')
        for k in range(side):
            for j in range(side):
                f.write(' '.join(f'{(i + j + k) * 0.25:.6f}' for i in range(side)) + '\n')
        f.write('</DataArray>\n</PointData>\n<CellData Scalars="pressure">\n<DataArray type="Float64" Name="pressure" format="ascii">\n')
        for k in range(n):
            for j in range(n):
                f.write(' '.join(f'{1000 + i + j + k:.6f}' for i in range(n)) + '\n')
        f.write('</DataArray>\n</CellData>\n<Points>\n<DataArray type="Float64" NumberOfComponents="3" format="ascii">\n')
        for k in range(side):
            for j in range(side):
                f.write(' '.join(f'{i} {j} {k}' for i in range(side)) + '\n')
        f.write('</DataArray>\n</Points>\n<Cells>\n<DataArray type="Int64" Name="connectivity" format="ascii">\n')
        for k in range(n):
            for j in range(n):
                for i in range(n):
                    b = i + side * (j + side * k)
                    corners = [b, b + 1, b + 1 + side, b + side]
                    top = [c + side * side for c in corners]
                    f.write(' '.join(map(str, corners + top)) + '\n')
        f.write('</DataArray>\n<DataArray type="Int64" Name="offsets" format="ascii">\n')
        f.write(' '.join(str(8 * (c + 1)) for c in range(n**3)) + '\n')
        f.write('</DataArray>\n<DataArray type="UInt8" Name="types" format="ascii">\n')
        f.write(' '.join(['12'] * n**3) + '\n')
        f.write('</DataArray>\n</Cells>\n</Piece>\n</UnstructuredGrid>\n</VTKFile>\n')


with tempfile.TemporaryDirectory(prefix='isogaze-footprint-') as tmp:
    tmp = Path(tmp)

    # 1. Existing fixture generator, run against a scratch copy of the tree.
    scratch = tmp / 'tree'
    (scratch / 'tools/vtk-adapter').mkdir(parents=True)
    shutil.copy(ROOT / 'tools/vtk-adapter/generate_fixtures.py', scratch / 'tools/vtk-adapter/')
    shutil.copytree(ROOT / 'fixtures/phase-02', scratch / 'fixtures/phase-02')
    shutil.copytree(ROOT / 'fixtures/phase-04/openfoam-cube', scratch / 'fixtures/phase-04/openfoam-cube')
    gen = subprocess.run([python, str(scratch / 'tools/vtk-adapter/generate_fixtures.py')], capture_output=True, text=True)
    (raw_dir / 'fixture-generator.txt').write_text(f'exit_code: {gen.returncode}\n{gen.stdout}\n{gen.stderr}\n')
    if gen.returncode:
        raise SystemExit(f'fixture generator failed:\n{gen.stderr}')
    generated = scratch / 'fixtures/phase-04'
    for name, extra in [('cube.vtkhdf', ['--cell-arrays', 'pressure']),
                        ('cube.e', []), ('cube-time.e', ['--time', '1', '--cell-arrays', 'p'])]:
        for trial in range(args.trials):
            run(f'generated-{name}', trial, ['validate', str(generated / name), *extra], tree_bytes(generated / name))

    # 2. Committed OpenFOAM fixtures through the adapter, default budgets.
    for rel, extra in [('openfoam-cube/case.foam', ['--time', '1', '--cell-arrays', 'p']),
                       ('openfoam-binary/case.foam', ['--time', '1', '--cell-arrays', 'p'])]:
        for trial in range(args.trials):
            run(f'adapter-{rel.split("/")[0]}', trial, ['validate', str(ROOT / 'fixtures/phase-04' / rel), *extra],
                tree_bytes(ROOT / 'fixtures/phase-04' / rel.split('/')[0]))

    # 3. Synthetic decomposed OpenFOAM archive from the existing B04 generator.
    spec = importlib.util.spec_from_file_location('foam_bench', ROOT / 'tools/phase04_openfoam_bench.py')
    foam = importlib.util.module_from_spec(spec)
    sys.argv = ['phase04_openfoam_bench.py']
    spec.loader.exec_module(foam)
    ns = argparse.Namespace(partitions=args.partitions, times=args.times, dims=(1, 1, 1),
                            excluded_type='scalar', target_gb=None, headroom_gb=12.0)
    case = tmp / 'foam-case'
    foam.make_case(case, ns, 1, None)
    foam_bytes = tree_bytes(case)
    foam_argv = ['validate', str(case / 'case.foam'), '--time', '50', '--cell-arrays', 'p']
    for trial in range(args.trials):
        run('adapter-decomposed-default-limit', trial, foam_argv, foam_bytes)
    for trial in range(args.trials):
        run('adapter-decomposed-worker-limit-64MiB', trial, foam_argv, foam_bytes,
            {'ISOGAZE_WORKER_MEMORY_BYTES': str(64 * 1024**2)})
    for trial in range(args.trials):
        run('adapter-decomposed-worker-limit-8MiB', trial, foam_argv, foam_bytes,
            {'ISOGAZE_WORKER_MEMORY_BYTES': str(8 * 1024**2)})
    for trial in range(args.trials):
        run('adapter-decomposed-staging-refused', trial, foam_argv, foam_bytes,
            {'ISOGAZE_STAGING_BUDGET_BYTES': '1024'})

    # 4. Scaled ASCII VTUs: admitted decode footprint versus the estimate, then refusal.
    for n in [int(v) for v in args.sizes.split(',')]:
        vtu = tmp / f'hex{n}.vtu'
        write_hex_vtu(vtu, n)
        size = vtu.stat().st_size
        for trial in range(args.trials):
            run(f'vtu-hex{n}-admitted', trial, ['validate', str(vtu)], size)
        for trial in range(args.trials):
            run(f'vtu-hex{n}-refused-memory', trial, ['validate', str(vtu)], size,
                {'ISOGAZE_MEMORY_BUDGET_BYTES': str(max(size // 4, 1024))})
        for trial in range(args.trials):
            run(f'vtu-hex{n}-refused-shared', trial, ['validate', str(vtu)], size,
                {'ISOGAZE_SHARED_BUDGET_BYTES': '1048576'})
        vtu.unlink()

with (args.out / 'footprint.csv').open('w', newline='') as f:
    writer = csv.DictWriter(f, fieldnames=FIELDS)
    writer.writeheader()
    writer.writerows(rows)
print(f'wrote {len(rows)} rows to {args.out / "footprint.csv"}', file=sys.stderr)
