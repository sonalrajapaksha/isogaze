#!/usr/bin/env python3
"""Native viewport responsiveness and cancellation of the real multiblock browser window, idle or loaded.

Builds a 160,000-leaf manifest whose Block [0] holds a large ASCII leaf (active read) and the small cube,
launches the release phase04_native_instrument window, optionally starts CPU burners, and drives it with the
Swift OS-event harness. macOS only; needs Accessibility and Screen Recording for the terminal.
"""
import argparse, os, shutil, signal, subprocess, sys, tempfile, time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
p = argparse.ArgumentParser()
p.add_argument('--mode', choices=['viewport', 'cancel', 'verify'], required=True)
p.add_argument('--trials', type=int, default=10)
p.add_argument('--burners', type=int, default=0, help='number of busy-loop processes to run during the test')
p.add_argument('--big-mb', type=int, default=300)
a = p.parse_args()

harness = ROOT / 'tools/phase04_native/native_interaction.swift'
with tempfile.TemporaryDirectory(prefix='isogaze-native-load-') as tmp:
    tmp = Path(tmp)
    exe = tmp / 'native_interaction'
    subprocess.run(['swiftc', '-O', str(harness), '-o', str(exe)], check=True, stdout=sys.stderr)
    subprocess.run(['cargo', 'build', '--release', '-p', 'isogaze-desktop', '--example', 'phase04_native_instrument'], cwd=ROOT, check=True, stdout=sys.stderr)
    shutil.copyfile(ROOT / 'fixtures/phase-02/f-cube.vtu', tmp / 'cube.vtu')
    unit = b'-125.75 -42.125 -0.5 10.25 12.5 3.125 250.5 88.25 19.875 0.0 -1.25 7.5\n'
    reps = a.big_mb * 1024**2 // len(unit)
    with (tmp / 'big.vtu').open('wb') as f:
        f.write(f'<VTKFile type="UnstructuredGrid"><UnstructuredGrid><Piece NumberOfPoints="{reps * 4}" NumberOfCells="0"><Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">'.encode())
        chunk = unit * 16384
        for _ in range(reps // 16384): f.write(chunk)
        f.write(unit * (reps % 16384))
        f.write(b'</DataArray></Points><Cells><DataArray type="Int64" Name="connectivity" format="ascii"></DataArray><DataArray type="Int64" Name="offsets" format="ascii"></DataArray><DataArray type="UInt8" Name="types" format="ascii"></DataArray></Cells></Piece></UnstructuredGrid></VTKFile>')
    count = 160000
    with (tmp / 'mesh.vtm').open('w') as f:
        f.write('<VTKFile type="vtkMultiBlockDataSet"><vtkMultiBlockDataSet>')
        for i in range(count):
            if i % 1000 == 0: f.write(f'<Block index="{i // 1000}">')
            name = 'big.vtu' if i == 0 else 'cube.vtu' if i == 1 else 'absent.vtu'
            f.write(f'<DataSet index="{i % 1000}" file="{name}"/>')
            if i % 1000 == 999: f.write('</Block>')
        f.write('</vtkMultiBlockDataSet></VTKFile>')
    print(f'big_bytes={(tmp / "big.vtu").stat().st_size} burners={a.burners} load_before={os.getloadavg()}', file=sys.stderr)
    app = subprocess.Popen([str(ROOT / 'target/release/examples/phase04_native_instrument'), str(tmp / 'mesh.vtm')], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    burners = []
    try:
        time.sleep(6)
        burners = [subprocess.Popen(['/usr/bin/yes'], stdout=subprocess.DEVNULL) for _ in range(a.burners)]
        time.sleep(1)
        def rss():
            return subprocess.run(['ps', '-o', 'rss=,vsz=', '-p', str(app.pid)], text=True, capture_output=True).stdout.split()
        print(f'app_rss_vsz_kib_before={rss()}', file=sys.stderr)
        run = subprocess.run([str(exe), str(app.pid), a.mode, str(a.trials)], text=True, stdout=subprocess.PIPE)
        print(f'app_rss_vsz_kib_after={rss()}', file=sys.stderr)
        for b in burners: b.kill()
        burners = []
        time.sleep(5)
        print(f'app_rss_vsz_kib_5s_after_load_stopped={rss()}', file=sys.stderr)
        sys.stdout.write(run.stdout)
        print(f'load_after={os.getloadavg()} rc={run.returncode}', file=sys.stderr)
    finally:
        for b in burners: b.kill()
        app.send_signal(signal.SIGTERM)
        app.wait(timeout=10)
