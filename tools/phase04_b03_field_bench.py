#!/usr/bin/env python3
"""B03 product field streaming over a physically stored file larger than twice RAM (macOS).

Generates an ASCII VTU whose size exceeds 2x installed RAM (valid Points array followed by one
Float64 point field with an analytic distribution), verifies it is physically allocated, runs
the release `isogaze field-stats` entry point under `/usr/bin/time -l`, checks the statistics
against the analytic values, and records refusal and recovery runs. The fixture is removed on
exit. Raw stdout/stderr of every run is kept.

    python3 tools/phase04_b03_field_bench.py --out docs/data/phase-04-evidence/b03-field
"""
import argparse
import csv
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
BLOCK_VALUES = 1_000_000  # field values per repeated block; N must be a multiple of this

p = argparse.ArgumentParser()
p.add_argument('--out', type=Path, required=True)
p.add_argument('--ram-multiple', type=float, default=2.05)
p.add_argument('--trials', type=int, default=3)
p.add_argument('--headroom-gb', type=float, default=10.0)
p.add_argument('--components', type=int, default=1, help='field components per point')
p.add_argument('--size-by', choices=['file', 'field'], default='file',
               help='make the whole file or the selected field text exceed ram-multiple x RAM')
p.add_argument('--allow-small', action='store_true', help='dry run: skip the >2x RAM requirement')
p.add_argument('--temp-root', type=Path, default=None)
args = p.parse_args()
if sys.platform != 'darwin':
    p.error('macOS only (/usr/bin/time -l)')

ram = int(subprocess.check_output(['sysctl', '-n', 'hw.memsize']))
target = int(ram * args.ram_multiple)
# Points text is 6 B/point ("0 0 0 "); the field block is measured so N is exact.
field_block = b''.join(
    b'%d%s' % (i, b'\n' if i % 10 == 9 else b' ') for i in range(1000)) * (BLOCK_VALUES * args.components // 1000)
points_block = b'0 0 0 ' * BLOCK_VALUES
per_block = len(field_block) + len(points_block)
blocks = -(-target // (len(field_block) if args.size_by == 'field' else per_block))
n = blocks * BLOCK_VALUES
expected_values = blocks * BLOCK_VALUES * args.components
expected_sum = blocks * (BLOCK_VALUES * args.components // 1000) * 499500
subprocess.run(['cargo', 'build', '--release', '-p', 'isogaze'], cwd=ROOT, check=True, stderr=sys.stderr)
raw = args.out / 'raw'
if raw.exists():
    shutil.rmtree(raw)
raw.mkdir(parents=True)
tmp_root = args.temp_root or Path(tempfile.gettempdir())
free = shutil.disk_usage(tmp_root).free
need = blocks * per_block + int(args.headroom_gb * 1e9)
if free < need:
    raise SystemExit(f'need {need} B free for fixture plus headroom, have {free}')

rows = []
ENV_KEYS = ['ISOGAZE_MEMORY_BUDGET_BYTES', 'ISOGAZE_STAGING_BUDGET_BYTES', 'ISOGAZE_SHARED_BUDGET_BYTES']


def run(scenario, trial, argv, overrides=None):
    env = {k: v for k, v in os.environ.items() if k not in ENV_KEYS}
    env['ISOGAZE_RESOURCE_REPORT'] = '1'
    env.update(overrides or {})
    started = time.perf_counter()
    r = subprocess.run(['/usr/bin/time', '-l', str(CLI), *argv], capture_output=True, text=True, env=env)
    wall_us = int((time.perf_counter() - started) * 1e6)
    rss = re.search(r'^\s*(\d+)\s+maximum resident set size', r.stderr, re.M)
    foot = re.search(r'^\s*(\d+)\s+peak memory footprint', r.stderr, re.M)
    report = {}
    for line in r.stderr.splitlines():
        if line.startswith('{"resource_report"'):
            report = json.loads(line)['resource_report']
    result = json.loads(r.stdout) if r.stdout.strip().startswith('{') else {}
    (raw / f'{scenario}-{trial}.txt').write_text(
        f'argv: {[str(CLI), *argv]}\noverrides: {overrides or {}}\nexit_code: {r.returncode}\n'
        f'--- stdout ---\n{r.stdout}\n--- stderr ---\n{r.stderr}\n')
    rows.append({
        'scenario': scenario, 'trial': trial, 'exit_code': r.returncode, 'wall_us': wall_us,
        'peak_rss': rss.group(1) if rss else '', 'peak_footprint': foot.group(1) if foot else '',
        'host_total': (report.get('host') or {}).get('total', ''),
        'host_available': (report.get('host') or {}).get('available', ''),
        'limit_memory': (report.get('limit') or {}).get('memory', ''),
        'limit_shared': (report.get('limit') or {}).get('shared', ''),
        'reserved_memory': (result.get('reserved') or {}).get('memory', ''),
        'reserved_shared': (result.get('reserved') or {}).get('shared', ''),
        'tile_kind': result.get('tile_kind', ''),
        'gpu_alloc_before': (result.get('gpu_before') or {}).get('current_allocated', ''),
        'gpu_alloc_during': (result.get('gpu_during') or {}).get('current_allocated', ''),
        'gpu_recommended_max': (result.get('gpu_before') or {}).get('recommended_max_working_set', ''),
        'count': result.get('count', ''), 'min': result.get('min', ''), 'max': result.get('max', ''),
        'sum': result.get('sum', ''), 'bytes_read': result.get('bytes_read', ''),
        'overrides': ';'.join(f'{k}={v}' for k, v in (overrides or {}).items()),
    })
    return r, result


with tempfile.TemporaryDirectory(prefix='isogaze-b03-', dir=tmp_root) as d:
    fixture = Path(d) / 'field.vtu'
    started = time.perf_counter()
    head = (f'<?xml version="1.0"?>\n<VTKFile type="UnstructuredGrid" version="1.0" byte_order="LittleEndian">\n'
            f'<UnstructuredGrid>\n<Piece NumberOfPoints="{n}" NumberOfCells="0">\n'
            f'<Points>\n<DataArray type="Float64" NumberOfComponents="3" format="ascii">\n').encode()
    mid = (b'</DataArray>\n</Points>\n<Cells>\n<DataArray type="Int64" Name="connectivity" format="ascii">\n</DataArray>\n'
           b'<DataArray type="Int64" Name="offsets" format="ascii">\n</DataArray>\n'
           b'<DataArray type="UInt8" Name="types" format="ascii">\n</DataArray>\n</Cells>\n') + (
           f'<PointData>\n<DataArray type="Float64" Name="temperature" NumberOfComponents="{args.components}" format="ascii">\n'.encode())
    tail = b'</DataArray>\n</PointData>\n</Piece>\n</UnstructuredGrid>\n</VTKFile>\n'
    with fixture.open('wb') as f:
        f.write(head)
        for _ in range(blocks):
            f.write(points_block)
        f.write(mid)
        for _ in range(blocks):
            f.write(field_block)
        f.write(tail)
        f.flush()
        os.fsync(f.fileno())
    st = fixture.stat()
    allocated = st.st_blocks * 512
    meta = {
        'ram_bytes': ram, 'file_bytes': st.st_size, 'allocated_bytes': allocated,
        'ratio_to_ram': round(st.st_size / ram, 4), 'points': n,
        'field_text_bytes': blocks * len(field_block), 'gen_seconds': round(time.perf_counter() - started, 1),
        'free_before': free, 'free_during': shutil.disk_usage(tmp_root).free,
        'expected_count': expected_values, 'components': args.components, 'size_by': args.size_by, 'expected_sum': expected_sum,
        'load_before': os.getloadavg(),
    }
    if (args.size_by == 'field' and meta['field_text_bytes'] <= 2 * ram and not args.allow_small) \
            or (st.st_size <= 2 * ram and not args.allow_small) or allocated < st.st_size * 0.98:
        raise SystemExit(f'fixture not physically >2x RAM: {meta}')
    (args.out / 'fixture-meta.json').write_text(json.dumps(meta, indent=1) + '\n')
    print(json.dumps(meta), file=sys.stderr)

    base = ['field-stats', str(fixture), '--field', 'temperature', '--association', 'point']
    for trial in range(args.trials):
        r, res = run('stream-admitted', trial, base)
        if r.returncode or res.get('count') != expected_values or res.get('sum') != expected_sum \
                or res.get('min') != 0 or res.get('max') != 999:
            raise SystemExit(f'stream trial {trial} failed or mismatched: exit {r.returncode} {res} {r.stderr[-400:]}')
    run('refused-shared-1MiB', 0, base, {'ISOGAZE_SHARED_BUDGET_BYTES': '1048576'})
    run('refused-memory-1MiB', 0, base, {'ISOGAZE_MEMORY_BUDGET_BYTES': '1048576'})
    r, res = run('recovery-after-refusal', 0, base)
    if r.returncode or res.get('count') != expected_values:
        raise SystemExit('recovery run failed')
    # A non-streamable request (full decode) must refuse rather than exhaust memory.
    run('nonstreamable-validate', 0, ['validate', str(fixture)])
    meta['load_after'] = os.getloadavg()
    meta['free_after_runs'] = shutil.disk_usage(tmp_root).free
    (args.out / 'fixture-meta.json').write_text(json.dumps(meta, indent=1) + '\n')

with (args.out / 'b03-field.csv').open('w', newline='') as f:
    w = csv.DictWriter(f, fieldnames=list(rows[0].keys()))
    w.writeheader()
    w.writerows(rows)
print(f'fixture removed; free {shutil.disk_usage(tmp_root).free}', file=sys.stderr)
