#!/usr/bin/env python3
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LOGS = ROOT / "target/local-ci"
WORKFLOW = ROOT / ".github/workflows/ci.yml"
WINDOWS = "x86_64-pc-windows-msvc"
ACTIONLINT = "github.com/rhysd/actionlint/cmd/actionlint@v1.7.12"
DEFAULT_VTK_PYTHON = Path.home() / ".cache/isogaze-ci/vtk/bin/python"


def output(*command):
    try:
        result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    except FileNotFoundError:
        return None
    return result.stdout.strip() if result.returncode == 0 else None


def missing_tools(vtk_python):
    problems = [
        f"{tool} is not installed" for tool in ("cargo", "go", "docker") if not shutil.which(tool)
    ]
    if WINDOWS not in (output("rustup", "target", "list", "--installed") or "").split():
        problems.append(f"the Windows target is missing. Run: rustup target add {WINDOWS}")
    if output("docker", "info", "--format", "{{.ID}}") is None:
        problems.append("Docker is not running")
    else:
        images = sorted(set(re.findall(r"\S+@sha256:[0-9a-f]{64}", WORKFLOW.read_text())))
        problems += [
            f"a solver image is missing. Run: docker pull {image}"
            for image in images
            if output("docker", "image", "inspect", "--format", "{{.Id}}", image) is None
        ]
    if output(vtk_python, "-c", "import vtk") is None:
        problems.append(
            f"{vtk_python} has no VTK. Set ISOGAZE_VTK_PYTHON to a Python that can import vtk"
        )
    return problems


def run(name, command, environment):
    log = LOGS / f"{name}.log"
    started = time.monotonic()
    with log.open("w") as file:
        code = subprocess.run(
            command, cwd=ROOT, env=environment, stdout=file, stderr=subprocess.STDOUT
        ).returncode
    text = log.read_text(errors="replace")
    counts = re.findall(r"^test result: .*? (\d+) passed; (\d+) failed; (\d+) ignored", text, re.M)
    passed, failed, ignored = (sum(map(int, column)) for column in zip(*counts)) if counts else (0, 0, 0)
    detail = f"  {passed} passed, {failed} failed, {ignored} ignored" if counts else ""
    print(
        f"{'pass' if code == 0 else 'FAIL'}  {name:<16}{time.monotonic() - started:6.0f} s{detail}",
        flush=True,
    )
    if code:
        print("\n".join(text.splitlines()[-30:]), f"\nFull log: {log}", sep="", flush=True)
    return code == 0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--held-out", action="store_true")
    options = parser.parse_args()
    vtk_python = os.environ.get("ISOGAZE_VTK_PYTHON") or str(DEFAULT_VTK_PYTHON)
    problems = missing_tools(vtk_python)
    if problems:
        sys.exit("Local CI cannot start:\n" + "\n".join(f"- {problem}" for problem in problems))
    LOGS.mkdir(parents=True, exist_ok=True)
    environment = dict(
        os.environ,
        ISOGAZE_REQUIRE_TEST_TOOLS="1",
        ISOGAZE_VTK_PYTHON=vtk_python,
        CARGO_INCREMENTAL="0",
    )
    environment.setdefault("CARGO_BUILD_JOBS", "3")
    before = (output("git", "rev-parse", "HEAD"), output("git", "status", "--porcelain"))
    clippy = ["cargo", "clippy", "--workspace", "--all-targets", "--locked"]
    quick = {
        "specifications": [sys.executable, "tools/check_specs.py"],
        "assembly-tests": [sys.executable, "-m", "unittest", "discover", "-s", "tools"],
        "agent-exam": [sys.executable, "fixtures/agent-exam/test_runner.py"],
        "workflows": ["go", "run", ACTIONLINT],
        "whitespace": ["git", "diff", "--check", "origin/main"],
        "format": ["cargo", "fmt", "--all", "--", "--check"],
    }
    slow = {
        "clippy": [*clippy, "--", "-D", "warnings"],
        "clippy-windows": [*clippy, "--target", WINDOWS, "--", "-D", "warnings"],
        "tests": ["cargo", "test", "--workspace", "--locked", "--no-fail-fast"],
        "build": ["cargo", "build", "--workspace", "--locked"],
    }
    if options.held_out:
        slow["held-out"] = [
            *["cargo", "test", "-p", "isogaze-pipeline", "--locked", "--no-fail-fast"],
            *["--test", "held_out", "--", "--ignored", "--test-threads=2"],
        ]
    with ThreadPoolExecutor() as pool:
        results = list(pool.map(lambda check: run(*check, environment), quick.items()))
    results += [run(name, command, environment) for name, command in slow.items()]
    after = (output("git", "rev-parse", "HEAD"), output("git", "status", "--porcelain"))
    if not all(results):
        sys.exit("Local CI failed")
    if before != after:
        sys.exit("The checkout changed during the run, so the result covers no single version")
    state = "with uncommitted changes" if after[1] else "clean"
    print(f"Local CI passed for {after[0][:12]} ({state})")


if __name__ == "__main__":
    main()
