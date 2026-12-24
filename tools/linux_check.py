#!/usr/bin/env python3
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import time
import uuid

ROOT = Path(__file__).resolve().parents[1]
PICTURE_ARGS = ("--processor", "--size", "960x540", "--field", "speed_m_s", "--samples", "4")
PACKAGES = (
    "mesa-vulkan-drivers", "libvulkan1", "xvfb", "xauth", "xdotool", "scrot",
    "libxkbcommon-x11-0", "libxcursor1", "libxrandr2", "libxi6", "libxinerama1",
    "fonts-dejavu-core", "python3-pil",
)


def run(*args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True, **kwargs)


def until(test, problem, timeout=45):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if result := test():
            return result
        time.sleep(0.2)
    raise RuntimeError(problem)


def picture(binary, source, output):
    run(binary, "picture", source, "--out", output, *PICTURE_ARGS, "--overwrite")


def compare(a, b):
    from PIL import Image, ImageChops

    with Image.open(a) as first, Image.open(b) as second:
        if first.size != (960, 540) or second.size != first.size:
            raise RuntimeError("CLI pictures have different dimensions")
        diff = ImageChops.difference(first.convert("RGB"), second.convert("RGB"))
    histogram = diff.histogram()
    components = sum(histogram)
    mean = sum((i % 256) * count for i, count in enumerate(histogram)) / components
    above_eight = sum(count for i, count in enumerate(histogram) if i % 256 > 8) / components
    print(f"CLI cross-platform pixels: mean absolute error {mean:.6f}/255, "
          f"components differing by >8 {100 * above_eight:.6f}%", flush=True)
    if mean > 0.25 or above_eight > 0.002:
        raise RuntimeError("CLI picture difference exceeds MAE 0.25 or 0.2% above 8")


def artifacts(binary, cli, base):
    out = Path("/evidence")
    project = base.with_suffix(".isogaze.json")
    log = out / "desktop-posts.log"
    window_log = out / "desktop-smoke.log"
    env = os.environ | {
        "WGPU_BACKEND": "vulkan", "XDG_SESSION_TYPE": "x11", "ISOGAZE_SOFTWARE_GPU": "1",
        "LP_NUM_THREADS": "2",
    }
    with window_log.open("w") as stream:
        run(binary, "--smoke", stdout=stream, stderr=subprocess.STDOUT,
            env=env | {"ISOGAZE_SMOKE_PICTURE": str(out / "linux-desktop-smoke.png")}, timeout=90)
    report = window_log.read_text()
    if (not re.search(r"wgpu_adapter=.*(?:llvmpipe|lavapipe).*Vulkan, Cpu", report, re.I)
            or "viewport_renderer=wgpu" not in report.splitlines()):
        raise RuntimeError("desktop smoke did not use Mesa software Vulkan for its 3D view")
    with log.open("w") as stream:
        app = subprocess.Popen(
            [str(binary), "--open", str(base), "--audit-events", "--size", "1280x800",
             "--theme", "light"],
            env=env, stdout=stream, stderr=subprocess.STDOUT,
        )
        try:
            def window():
                if app.poll() is not None:
                    raise RuntimeError(f"desktop exited with status {app.returncode}")
                return subprocess.run(
                    ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid),
                     "--name", "^Isogaze$"], capture_output=True, text=True,
                ).stdout.split()

            [wid] = until(window, "Isogaze window did not open")
            run("xdotool", "windowmove", wid, "0", "0", "windowfocus", "--sync", wid)

            def key(chord):
                run("xdotool", "key", "--clearmodifiers", chord)

            def command(query):
                key("ctrl+k")
                time.sleep(0.4)
                run("xdotool", "type", "--clearmodifiers", query)
                key("Return")

            def snap(name):
                run("scrot", "--overwrite", out / f"linux-{name}.png")

            def source_row():
                run("xdotool", "mousemove", "76", "92", "click", "1")

            time.sleep(4)
            snap("posts")
            command("slice plane")
            time.sleep(2)
            snap("slice")
            source_row()
            command("clip plane")
            time.sleep(5)
            snap("clip")
            source_row()
            command("filter: streamlines")
            time.sleep(28)
            snap("streamlines")
            key("ctrl+s")
            until(project.exists, "Ctrl+S did not save the copied dataset")
            saved = json.loads(project.read_text())
            kinds = [entry["kind"] for entry in saved["filters"]["nodes"]]
            if sorted(kinds) != ["clip", "slice", "streamlines"]:
                raise RuntimeError(f"saved filter graph did not contain the three desktop edits: {kinds}")
            command("reopen saved project")
            time.sleep(45)
            snap("reopened")
            if app.poll() is not None:
                raise RuntimeError("desktop exited while reopening its project")
            key("t")
            time.sleep(2)
            snap("reopened-dark")
            proof = out / "linux-posts-execute.json"
            with proof.open("w") as result:
                run(cli, "execute", project, stdout=result, timeout=60)
            executed = json.loads(proof.read_text())
            cells = {item["filter"]: item["cells"] for item in executed["outputs"]["filters"]}
            if executed["status"] != "passed" or sorted(cells) != sorted(kinds) or min(cells.values()) <= 0:
                raise RuntimeError(f"reopened graph did not return all three filter results: {cells}")
        finally:
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=10)


def inside():
    out = Path("/evidence")
    base = Path("/tmp/isogaze-demo/posts.vtu")
    base.parent.mkdir()
    base.write_bytes(Path("/input/posts.vtu").read_bytes())
    cli = Path("/build/debug/isogaze")
    picture(cli, base, out / "linux-cli.png")
    compare(out / "mac-cli.png", out / "linux-cli.png")
    gpu = run(cli, "picture", base, "--out", out / "linux-cli-vulkan.png",
              *PICTURE_ARGS[1:], "--overwrite", capture_output=True, text=True,
              env=os.environ | {"WGPU_BACKEND": "vulkan", "ISOGAZE_SOFTWARE_GPU": "1"})
    report = json.loads(gpu.stdout)
    print(report, flush=True)
    if report["path"] != "drawn through software graphics (Vulkan)":
        raise RuntimeError(f"CLI did not use Mesa software Vulkan: {report['path']}")
    artifacts(Path("/build/debug/isogaze-desktop"), cli, base)


def host(args):
    out = args.output.resolve()
    out.mkdir(parents=True, exist_ok=True)
    (ROOT / "target").mkdir(exist_ok=True)
    mac_picture = out / "mac-cli.png"
    if args.mac_cli:
        picture(args.mac_cli.resolve(), args.demo.resolve(), mac_picture)
    elif args.mac_reference.resolve() != mac_picture:
        shutil.copyfile(args.mac_reference, mac_picture)
    suffix = args.cache_suffix or uuid.uuid4().hex[:10]
    if not re.fullmatch(r"[a-z0-9]+", suffix):
        raise ValueError("cache suffix must use lowercase ASCII letters and digits")
    build, cargo = (f"isogaze-flow-linux-{kind}-{suffix}" for kind in ("build", "cargo"))
    def mount(source, dest):
        return f"type=bind,source={source},target={dest},readonly"

    command = [
        args.heavy.resolve(), "docker", "run", "--rm", "--name", f"isogaze-flow-check-{suffix}",
        "--mount", mount(ROOT, "/src"),
        "--mount", mount(args.demo.resolve(), "/input/posts.vtu"),
        "--mount", f"type=bind,source={out},target=/evidence",
        "--mount", f"type=volume,source={build},target=/build",
        "--mount", f"type=volume,source={build},target=/src/target",
        "--mount", f"type=volume,source={cargo},target=/usr/local/cargo/registry",
        "-w", "/src", "-e", "CARGO_TARGET_DIR=/build", "-e", "CARGO_PROFILE_DEV_DEBUG=0",
        "-e", "CARGO_INCREMENTAL=0", "-e", "DEBIAN_FRONTEND=noninteractive",
        "-e", "ISOGAZE_MEMORY_BUDGET_BYTES=1073741824",
    ]
    packages = " ".join(PACKAGES)
    runner = shlex.quote('target."cfg(unix)".runner=["runuser","-u","nobody","--"]')
    build_scope = "-p isogaze -p isogaze-desktop" if args.graphics_only else "--workspace"
    stages = [
        ("packages", f"apt-get update && apt-get install -y --no-install-recommends {packages}"),
        ("build", f"cargo build --locked {build_scope} -j 2"),
        ("graphics", "install -d -m 700 /tmp/xdg-isogaze && "
                     "XDG_RUNTIME_DIR=/tmp/xdg-isogaze xvfb-run -a -s '-screen 0 1280x800x24' "
                     "python3 -B /src/tools/linux_check.py --inside"),
        ("tests", "chmod 1777 /build && touch /run/docker.sock && "
                  f"cargo --config {runner} "
                  "test --locked -j 2 --no-fail-fast -p isogaze-core -p isogaze-render "
                  "-p isogaze -p isogaze-agent -p isogaze-desktop -- --test-threads=2"),
        ("software GPU tests", "install -d -m 700 /tmp/xdg-isogaze && "
                               "XDG_RUNTIME_DIR=/tmp/xdg-isogaze WGPU_BACKEND=vulkan "
                               "ISOGAZE_SOFTWARE_GPU=1 ISOGAZE_REQUIRE_TEST_TOOLS=1 LP_NUM_THREADS=2 "
                               "cargo test --locked -j 2 -p isogaze-render --lib gpu::tests -- --test-threads=1"),

    ]
    if args.graphics_only:
        stages = stages[:3]
    pending = "; ".join(
        f"printf '\n== {name} ==\n'; "
        f"if {{ {stage}; }}; then code=0; else code=$?; failed=1; fi; "
        f"printf '{name} exit %s\n' \"$code\"" +
        ("; if [ \"$code\" -ne 0 ]; then exit \"$code\"; fi" if name in ("packages", "build") else "")
        for name, stage in stages
    )
    try:
        with (out / "linux-check.log").open("w") as log:
            print(f"Linux check log: {log.name}", flush=True)
            run(*command, "rust:1.96", "sh", "-c", f'failed=0; {pending}; exit "$failed"',
                stdout=log, stderr=subprocess.STDOUT)
    finally:
        if not args.keep_cache:
            for volume in (build, cargo):
                subprocess.run(["docker", "volume", "rm", volume], check=False)


def main():
    if len(sys.argv) == 2 and sys.argv[1] == "--inside":
        inside()
        return
    parser = argparse.ArgumentParser(description="Run Linux acceptance in Docker on the local machine")
    parser.add_argument("--demo", type=Path, required=True, help="Posts-demo VTU source, mounted read-only")
    mac = parser.add_mutually_exclusive_group(required=True)
    mac.add_argument("--mac-cli", type=Path, help="Mac isogaze binary from the same revision")
    mac.add_argument("--mac-reference", type=Path, help="Existing Mac PNG rendered with the same data and settings")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--heavy", type=Path, default=ROOT.parent / "parity-handoff" / "heavy")
    parser.add_argument("--graphics-only", action="store_true", help="Repeat the desktop and image checks")
    parser.add_argument("--cache-suffix", help="Reuse these volumes from this check's previous build")
    parser.add_argument("--keep-cache", action="store_true", help="Keep volumes for an immediately following SSH check")
    host(parser.parse_args())


if __name__ == "__main__":
    main()
