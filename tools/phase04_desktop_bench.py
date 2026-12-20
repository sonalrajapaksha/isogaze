#!/usr/bin/env python3
"""Time headless egui indexed multiblock browser page expansion, search, feedback, selection, and cancel."""
import argparse
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent
p = argparse.ArgumentParser()
p.add_argument('--trials', type=int, default=10)
a = p.parse_args()
if a.trials < 1:
    p.error('trials must be positive')

subprocess.run(
    ['cargo', 'build', '--release', '-p', 'isogaze-desktop', '--example', 'phase04_browser_bench'],
    cwd=ROOT,
    check=True,
    stdout=sys.stderr,
)
print('kind,entries,trial,expand_us,search_us,feedback_us,complete_us,aux', flush=True)
with tempfile.TemporaryDirectory(prefix='isogaze-desktop-bench-') as temp:
    temp = Path(temp)
    shutil.copyfile(ROOT / 'fixtures/phase-02/f-cube.vtu', temp / 'selected.vtu')
    for count in (900, 30000, 160000):
        manifest = temp / 'mesh.vtm'
        with manifest.open('w') as f:
            f.write('<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet>')
            for i in range(count):
                if i % 1000 == 0:
                    f.write(f'<Block index="{i // 1000}">')
                name = 'selected.vtu' if i == count - 1 else 'absent.vtu'
                f.write(f'<DataSet index="{i % 1000}" file="{name}"/>')
                if i % 1000 == 999 or i == count - 1:
                    f.write('</Block>')
            f.write('</vtkMultiBlockDataSet></VTKFile>')
        run = subprocess.run(
            [ROOT / 'target/release/examples/phase04_browser_bench', manifest, str(count), str(a.trials)],
            capture_output=True,
            text=True,
        )
        if run.returncode:
            print(run.stderr, file=sys.stderr)
            raise SystemExit(f'probe failed for {count}')
        sys.stdout.write(run.stdout)
        sys.stdout.flush()
