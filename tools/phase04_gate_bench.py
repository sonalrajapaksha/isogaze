#!/usr/bin/env python3
"""macOS Phase 04 probes; stdout is CSV, fixture and machine details go to stderr."""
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
p = argparse.ArgumentParser()
p.add_argument('--payload-bytes', type=int, default=1024**3)
p.add_argument('--logical-bytes', type=int, default=17179869185)
p.add_argument('--selected-bytes', type=int, default=64*1024**2)
p.add_argument('--chunk-bytes', type=int, default=65536)
p.add_argument('--trials', type=int, default=10)
p.add_argument('--only', choices=['catalog','bounds','range','cancel'])
a = p.parse_args()
if a.payload_bytes < 6 or a.logical_bytes < a.selected_bytes or a.selected_bytes <= 10*a.chunk_bytes or a.chunk_bytes < 1 or a.trials < 1:
    p.error('invalid fixture sizes or trial count')
if sys.platform != 'darwin':
    p.error('peak RSS parser currently supports macOS /usr/bin/time -l')
subprocess.run(['cargo','build','--release','-p','isogaze-core','--example','phase04_probe'], cwd=ROOT, check=True, stdout=sys.stderr)
with tempfile.TemporaryDirectory(prefix='isogaze-gates-') as tmp:
    tmp = Path(tmp)
    if shutil.disk_usage(tmp).free < a.payload_bytes + 512 * 1024**2:
        raise SystemExit('insufficient free disk space for the generated fixture')
    vtu = tmp/'large.vtu'
    tuples = a.payload_bytes // 6
    prefix = f'<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="{tuples}" NumberOfCells="0"><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">'.encode()
    suffix = b'</DataArray></Points><Cells><DataArray type="Int64" Name="connectivity" format="ascii"></DataArray><DataArray type="Int64" Name="offsets" format="ascii"></DataArray><DataArray type="UInt8" Name="types" format="ascii"></DataArray></Cells></Piece></UnstructuredGrid></VTKFile>'
    digest = hashlib.sha256()
    def write(f, data): f.write(data); digest.update(data)
    with vtu.open('wb') as f:
        write(f, prefix)
        block = b'0 0 0 ' * 131072
        blocks, rest = divmod(tuples, 131072)
        for _ in range(blocks): write(f, block)
        write(f, b'0 0 0 ' * rest)
        write(f, suffix)
    sparse = tmp/'logical.bin'
    with sparse.open('wb') as f:
        f.truncate(a.logical_bytes)
        f.seek(a.logical_bytes-a.selected_bytes); f.write(bytes([7]))
        f.seek(a.logical_bytes-1); f.write(bytes([17]))
    print(f'fixture_sha256={digest.hexdigest()} fixture_bytes={vtu.stat().st_size} allocated_bytes={vtu.stat().st_blocks * 512} points={tuples} logical_bytes={a.logical_bytes} selected_bytes={a.selected_bytes} chunk_bytes={a.chunk_bytes}',file=sys.stderr)
    writer = csv.writer(sys.stdout); writer.writerow(['kind','trial','elapsed_us','peak_rss_bytes','result_values'])
    for kind in ([a.only] if a.only else ['catalog','bounds','range','cancel']):
        args = [str(BINARY),kind,str(vtu),str(tuples)] if kind in ('catalog','bounds') else [str(BINARY),kind,str(sparse),str(a.logical_bytes-a.selected_bytes),str(a.selected_bytes),str(a.chunk_bytes)]
        for trial in range(a.trials):
            run = subprocess.run(['/usr/bin/time','-l',*args],capture_output=True,text=True)
            match = re.search(r'^\s*(\d+)\s+maximum resident set size',run.stderr,re.M)
            if run.returncode or not match:
                print(run.stderr,file=sys.stderr); raise SystemExit(f'{kind} trial {trial} failed ({run.returncode})')
            writer.writerow([kind,trial,run.stdout.strip().split(',')[0],match.group(1),'|'.join(run.stdout.strip().split(',')[1:])]); sys.stdout.flush()
