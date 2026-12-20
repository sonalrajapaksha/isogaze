#!/usr/bin/env python3
"""macOS Phase 04 probes for B01, B03, and B09; stdout is CSV, fixture and machine details go to stderr."""
import argparse
import csv
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent
BINARY = ROOT / 'target/release/examples/phase04_probe'
MIN_FREE_HEADROOM = 10 * 1024**3  # Preserve >= 10 GiB headroom during large physical writes

ALL_MODES = [
    'catalog',
    'bounds',
    'bounds_varied',
    'b03_scientific',
    'bounds_cancel',
    'exact_vs_bounds',
    'composite',
    'composite_full',
    'composite_assemble',
    'read_cancel_active',
    'range',
    'physical_stream',
    'b03_resilience',
    'b09_unresponsive',
    'b09_tree_cleanup',
    'cancel',
]

p = argparse.ArgumentParser()
p.add_argument('--payload-bytes', type=int, default=1024**3)
p.add_argument('--logical-bytes', type=int, default=17179869185)
p.add_argument('--physical-bytes', type=int, default=17448304640)  # 16.25 GiB (> 2x 8 GiB RAM)
p.add_argument('--selected-bytes', type=int, default=64 * 1024**2)
p.add_argument('--physical-selected-bytes', type=int, default=512 * 1024**2)
p.add_argument('--chunk-bytes', type=int, default=65536)
p.add_argument('--physical-chunk-bytes', type=int, default=1024 * 1024)
p.add_argument('--trials', type=int, default=10)
p.add_argument('--composite-nested', action='store_true', help='write the composite as 6 groups of 5 leaves instead of a flat list')
p.add_argument('--only', choices=ALL_MODES)
p.add_argument('--burners', type=int, default=0, help='run this many busy-loop processes while probes run')
a = p.parse_args()

if a.payload_bytes < 6 or a.logical_bytes < a.selected_bytes or a.selected_bytes <= 10 * a.chunk_bytes or a.chunk_bytes < 1 or a.trials < 1:
    p.error('invalid fixture sizes or trial count')
if sys.platform != 'darwin':
    p.error('peak RSS parser currently supports macOS /usr/bin/time -l')

subprocess.run(
    ['cargo', 'build', '--release', '-p', 'isogaze-core', '--example', 'phase04_probe'],
    cwd=ROOT,
    check=True,
    stdout=sys.stderr,
)

import atexit
_burners = [subprocess.Popen(['/usr/bin/yes'], stdout=subprocess.DEVNULL) for _ in range(a.burners)]
atexit.register(lambda: [b.kill() for b in _burners])
if a.burners:
    print(f'burners={a.burners} load_before={os.getloadavg()}', file=sys.stderr)

def run_timed(cmd_args, writer, kind, trial):
    run = subprocess.run(['/usr/bin/time', '-l', *cmd_args], capture_output=True, text=True)
    match = re.search(r'^\s*(\d+)\s+maximum resident set size', run.stderr, re.M)
    if run.returncode or not match:
        print(run.stderr, file=sys.stderr)
        raise SystemExit(f'{kind} trial {trial} failed ({run.returncode})')
    parts = run.stdout.strip().split(',')
    writer.writerow([kind, trial, parts[0], match.group(1), '|'.join(parts[1:])])
    sys.stdout.flush()

def write_zero_vtu(vtu: Path, payload_bytes: int):
    tuples = payload_bytes // 6
    prefix = f'<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="{tuples}" NumberOfCells="0"><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">'.encode()
    suffix = b'</DataArray></Points><Cells><DataArray type="Int64" Name="connectivity" format="ascii"></DataArray><DataArray type="Int64" Name="offsets" format="ascii"></DataArray><DataArray type="UInt8" Name="types" format="ascii"></DataArray></Cells></Piece></UnstructuredGrid></VTKFile>'
    digest = hashlib.sha256()
    def write(f, data):
        f.write(data)
        digest.update(data)
    with vtu.open('wb') as f:
        write(f, prefix)
        block = b'0 0 0 ' * 131072
        blocks, rest = divmod(tuples, 131072)
        for _ in range(blocks):
            write(f, block)
        write(f, b'0 0 0 ' * rest)
        write(f, suffix)
    return tuples, digest.hexdigest()

def write_varied_vtu(vtu: Path, target_bytes: int):
    # Repeating realistic varied decimal coordinate lines (negative, positive, fractional).
    # 4 points per 104-byte block; exact bounds: x in [-125.75, 250.5], y in [-42.125, 88.25], z in [-0.5, 19.875].
    unit = b'-125.75 -42.125 -0.5 10.25 12.5 3.125 250.5 88.25 19.875 0.0 -1.25 7.5\n'
    reps = max(1, target_bytes // len(unit))
    tuples = reps * 4
    prefix = f'<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="{tuples}" NumberOfCells="0"><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">'.encode()
    suffix = b'</DataArray></Points><Cells><DataArray type="Int64" Name="connectivity" format="ascii"></DataArray><DataArray type="Int64" Name="offsets" format="ascii"></DataArray><DataArray type="UInt8" Name="types" format="ascii"></DataArray></Cells></Piece></UnstructuredGrid></VTKFile>'
    digest = hashlib.sha256()
    def write(f, data):
        f.write(data)
        digest.update(data)
    with vtu.open('wb') as f:
        write(f, prefix)
        big = unit * 16384
        blocks, rest = divmod(reps, 16384)
        for index in range(blocks):
            if index % 512 == 0 and shutil.disk_usage(vtu.parent).free < MIN_FREE_HEADROOM:
                raise RuntimeError('disk headroom exhausted during VTU generation')
            write(f, big)
        write(f, unit * rest)
        write(f, suffix)
        f.flush()
        os.fsync(f.fileno())
    return tuples, digest.hexdigest(), (-125.75, 250.5, -42.125, 88.25, -0.5, 19.875)

modes = [a.only] if a.only else ['catalog', 'bounds', 'range', 'cancel']

with tempfile.TemporaryDirectory(prefix='isogaze-gates-') as tmp:
    tmp = Path(tmp)
    writer = csv.writer(sys.stdout)
    writer.writerow(['kind', 'trial', 'elapsed_us', 'peak_rss_bytes', 'result_values'])

    if any(m in modes for m in ('catalog', 'bounds', 'bounds_cancel')):
        if shutil.disk_usage(tmp).free < a.payload_bytes + 512 * 1024**2:
            raise SystemExit('insufficient free disk space for 1 GiB VTU fixture')
        vtu = tmp / 'large.vtu'
        tuples, sha = write_zero_vtu(vtu, a.payload_bytes)
        st = vtu.stat()
        print(
            f'zero_vtu_sha256={sha} bytes={st.st_size} allocated_bytes={st.st_blocks * 512} points={tuples}',
            file=sys.stderr,
        )
        for kind in [m for m in modes if m in ('catalog', 'bounds', 'bounds_cancel')]:
            for trial in range(a.trials):
                if kind == 'bounds_cancel':
                    cmd = [str(BINARY), 'bounds_cancel', str(vtu), '25']
                else:
                    cmd = [str(BINARY), kind, str(vtu), str(tuples)]
                run_timed(cmd, writer, kind, trial)
        vtu.unlink()

    if 'bounds_varied' in modes or 'b03_scientific' in modes:
        if shutil.disk_usage(tmp).free < a.payload_bytes + MIN_FREE_HEADROOM:
            raise SystemExit('insufficient free disk space for 1 GiB varied VTU fixture')
        vtu = tmp / 'varied.vtu'
        tuples, sha, b = write_varied_vtu(vtu, a.payload_bytes)
        st = vtu.stat()
        print(
            f'varied_vtu_sha256={sha} bytes={st.st_size} allocated_bytes={st.st_blocks * 512} points={tuples}',
            file=sys.stderr,
        )
        for trial in range(a.trials):
            if 'b03_scientific' in modes:
                cmd = [str(BINARY), 'b03_scientific', str(vtu), str(tuples)]
                run_timed(cmd, writer, 'b03_scientific', trial)
            else:
                cmd = [str(BINARY), 'bounds_varied', str(vtu), str(tuples), *[str(x) for x in b]]
                run_timed(cmd, writer, 'bounds_varied', trial)
        vtu.unlink()

    if 'exact_vs_bounds' in modes:
        # 64 MiB varied VTU so both exact full decode and bounds fit cleanly in RAM and compare apples-to-apples.
        vtu = tmp / 'medium.vtu'
        tuples, sha, _ = write_varied_vtu(vtu, 64 * 1024**2)
        st = vtu.stat()
        print(
            f'medium_vtu_sha256={sha} bytes={st.st_size} allocated_bytes={st.st_blocks * 512} points={tuples}',
            file=sys.stderr,
        )
        for trial in range(a.trials):
            cmd = [str(BINARY), 'exact_vs_bounds', str(vtu), str(tuples)]
            run_timed(cmd, writer, 'exact_vs_bounds', trial)
        vtu.unlink()

    if any(m in modes for m in ('composite', 'composite_full', 'composite_assemble')):
        # 1.5 GiB composite: 30 physically allocated ~52 MiB VTU blocks (~1.56 GiB total).
        block_bytes = 52 * 1024**2
        block_count = 30
        if shutil.disk_usage(tmp).free < block_bytes * block_count + 1024**3:
            raise SystemExit('insufficient free disk space for 1.5 GiB composite fixture')
        comp_dir = tmp / 'composite'
        comp_dir.mkdir()
        first_vtu = comp_dir / 'block_00.vtu'
        tuples, block_sha, _ = write_varied_vtu(first_vtu, block_bytes)
        total_logical = first_vtu.stat().st_size
        total_alloc = first_vtu.stat().st_blocks * 512
        # Write independent physical copies (not clones) by streaming bytes so APFS allocates real blocks.
        raw_chunk = first_vtu.read_bytes()
        for i in range(1, block_count):
            dst = comp_dir / f'block_{i:02d}.vtu'
            with dst.open('wb') as f:
                f.write(raw_chunk)
            st = dst.stat()
            total_logical += st.st_size
            total_alloc += st.st_blocks * 512
        del raw_chunk
        manifest = comp_dir / 'composite.vtm'
        with manifest.open('w') as f:
            f.write('<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet>')
            for i in range(block_count):
                if a.composite_nested and i % 5 == 0:
                    f.write(f'<Block index="{i // 5}">')
                leaf = i % 5 if a.composite_nested else i
                f.write(f'<DataSet index="{leaf}" name="b{i:02d}" file="block_{i:02d}.vtu"/>')
                if a.composite_nested and i % 5 == 4:
                    f.write('</Block>')
            f.write('</vtkMultiBlockDataSet></VTKFile>')
        print(
            f'composite_blocks={block_count} block_sha256={block_sha} total_bytes={total_logical} total_allocated_bytes={total_alloc} points_per_block={tuples}',
            file=sys.stderr,
        )
        for trial in range(a.trials):
            mode = modes[0]
            arg = block_count if mode != 'composite' else block_count - 1
            cmd = [str(BINARY), mode, str(manifest), str(arg), str(tuples)]
            if mode == 'composite_assemble':
                # Alternate which of preview/assembly runs first to spread cache-warmth bias.
                cmd += [str(tuples * 24), 'preview_first' if trial % 2 == 0 else 'assemble_first']
            run_timed(cmd, writer, mode, trial)
        shutil.rmtree(comp_dir)

    if 'read_cancel_active' in modes:
        # One ~192 MiB leaf; cancellation fires once the decoder has consumed >= 25% (verified by
        # the reader's own byte counter), while a prior revision is published and must survive.
        cdir = tmp / 'cancel_active'
        cdir.mkdir()
        tuples, block_sha, _ = write_varied_vtu(cdir / 'big.vtu', 192 * 1024**2)
        (cdir / 'big.vtm').write_text('<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet><DataSet index="0" name="big" file="big.vtu"/></vtkMultiBlockDataSet></VTKFile>')
        prior = ROOT / 'fixtures/phase-02/f-cube.vtu'
        print(f'cancel_active_bytes={(cdir / "big.vtu").stat().st_size} sha256={block_sha} points={tuples}', file=sys.stderr)
        for trial in range(a.trials):
            run_timed([str(BINARY), 'read_cancel_active', str(cdir / 'big.vtm'), '25', str(prior)], writer, 'read_cancel_active', trial)
        shutil.rmtree(cdir)

    if any(m in modes for m in ('range', 'cancel')):
        sparse = tmp / 'logical.bin'
        with sparse.open('wb') as f:
            f.truncate(a.logical_bytes)
            f.seek(a.logical_bytes - a.selected_bytes)
            f.write(bytes([7]))
            f.seek(a.logical_bytes - 1)
            f.write(bytes([17]))
        for kind in [m for m in modes if m in ('range', 'cancel')]:
            for trial in range(a.trials):
                cmd = [
                    str(BINARY),
                    kind,
                    str(sparse),
                    str(a.logical_bytes - a.selected_bytes),
                    str(a.selected_bytes),
                    str(a.chunk_bytes),
                ]
                run_timed(cmd, writer, kind, trial)
        sparse.unlink()

    if 'physical_stream' in modes:
        free_before = shutil.disk_usage(tmp).free
        if free_before < a.physical_bytes + MIN_FREE_HEADROOM:
            raise SystemExit(
                f'insufficient free disk headroom: free={free_before}, need={a.physical_bytes + MIN_FREE_HEADROOM}'
            )
        phys = tmp / 'physical_2x_ram.bin'
        # Write repeating 8-byte pattern [1..8] (sum=36 per 8 bytes) in 8 MiB writes.
        pattern_8 = bytes([1, 2, 3, 4, 5, 6, 7, 8])
        buf_8m = pattern_8 * (1024 * 1024)
        full_chunks, rem = divmod(a.physical_bytes, len(buf_8m))
        if rem != 0:
            raise SystemExit('physical-bytes must be a multiple of 8 MiB')
        with phys.open('wb') as f:
            for _ in range(full_chunks):
                f.write(buf_8m)
            f.flush()
            os.fsync(f.fileno())
        st = phys.stat()
        free_during = shutil.disk_usage(tmp).free
        print(
            f'physical_bytes={st.st_size} allocated_bytes={st.st_blocks * 512} free_before={free_before} free_during={free_during}',
            file=sys.stderr,
        )
        if st.st_blocks * 512 < st.st_size:
            raise SystemExit('physical file appears sparse; expected full physical allocation')
        # 1. Selected 512 MiB ROI at end of >2x RAM physically stored file (a.trials runs).
        roi_len = a.physical_selected_bytes
        roi_off = st.st_size - roi_len
        expected_roi_sum = (roi_len // 8) * 36
        for trial in range(a.trials):
            cmd = [
                str(BINARY),
                'physical_stream',
                str(phys),
                str(roi_off),
                str(roi_len),
                str(a.physical_chunk_bytes),
                str(expected_roi_sum),
            ]
            run_timed(cmd, writer, 'physical_stream_roi', trial)
        # 2. Full sequential streaming pass over ALL 16.25 GiB (1 expensive pass verifying bounded RSS).
        expected_full_sum = (st.st_size // 8) * 36
        cmd = [
            str(BINARY),
            'physical_stream',
            str(phys),
            '0',
            str(st.st_size),
            str(a.physical_chunk_bytes),
            str(expected_full_sum),
        ]
        run_timed(cmd, writer, 'physical_stream_full', 0)
        phys.unlink()
        print(f'free_after={shutil.disk_usage(tmp).free}', file=sys.stderr)

    if 'b03_resilience' in modes:
        sample = tmp / 'sample.bin'
        sample.write_bytes(b'A' * 65536)
        for trial in range(a.trials):
            cmd = [str(BINARY), 'b03_resilience', str(tmp), str(sample)]
            run_timed(cmd, writer, 'b03_resilience', trial)
        sample.unlink()

    if 'b09_unresponsive' in modes:
        for trial in range(a.trials):
            cmd = [str(BINARY), 'b09_unresponsive', '300']
            run_timed(cmd, writer, 'b09_unresponsive', trial)

    if 'b09_tree_cleanup' in modes:
        for trial in range(a.trials):
            cmd = [str(BINARY), 'b09_tree_cleanup', '300']
            run_timed(cmd, writer, 'b09_tree_cleanup', trial)
