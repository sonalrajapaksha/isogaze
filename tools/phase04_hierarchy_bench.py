#!/usr/bin/env python3
"""Generate nested VTM inputs and time discovery, selected leaf and cancellation."""
import argparse
import csv
import hashlib
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
ROOT = Path(__file__).resolve().parent.parent
p = argparse.ArgumentParser()
p.add_argument('--trials', type=int, default=10)
a = p.parse_args()
if a.trials < 1: p.error('trials must be positive')
subprocess.run(['cargo','build','--release','-p','isogaze-core','--example','phase04_hierarchy'], cwd=ROOT, check=True, stdout=sys.stderr)
with tempfile.TemporaryDirectory(prefix='isogaze-hierarchy-') as tmp:
    tmp = Path(tmp)
    shutil.copyfile(ROOT/'fixtures/phase-02/f-cube.vtu', tmp/'selected.vtu')
    csv.writer(sys.stdout).writerow(['kind','entries','trial','elapsed_us','result_count'])
    for count in (900, 30000, 160000):
        manifest = tmp/'mesh.vtm'
        with manifest.open('w') as f:
            f.write('<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet>')
            for i in range(count):
                if i % 1000 == 0: f.write(f'<Block index="{i//1000}">')
                leaf = 'selected.vtu' if i == count-1 else 'absent.vtu'
                f.write(f'<DataSet index="{i%1000}" file="{leaf}"/>')
                if i % 1000 == 999 or i == count-1: f.write('</Block>')
            f.write('</vtkMultiBlockDataSet></VTKFile>')
        with manifest.open('rb') as source:
            digest = hashlib.file_digest(source, 'sha256').hexdigest()
        print(f'entries={count} bytes={manifest.stat().st_size} sha256={digest}',file=sys.stderr)
        run = subprocess.run([ROOT/'target/release/examples/phase04_hierarchy',manifest,str(count),str(a.trials)],capture_output=True,text=True)
        if run.returncode: print(run.stderr,file=sys.stderr); raise SystemExit(f'hierarchy probe failed for {count}: {run.returncode}')
        sys.stdout.write(run.stdout); sys.stdout.flush()
