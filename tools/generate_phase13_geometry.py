#!/usr/bin/env python3

import argparse
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from engine_store import store_path

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / "fixtures/phase13/geometry"
SERVICE = ROOT / "crates/isogaze-pipeline/src/cad/service"
PARTS = Path(__file__).resolve().parent / "phase13_geometry_parts.py"
IMAGE = "dolfinx/dev-env@sha256:26cba2e85b7899e2938ff67fcc725a61a1c08ecb7d64455a223ea002f8de4436"


def container_user():
    if os.name == "nt":
        return "1000:1000"
    return f"{os.getuid()}:{os.getgid()}"


def packages():
    for receipt in sorted((store_path() / "entries").glob("*/receipt.json")):
        if json.loads(receipt.read_bytes())["solver"] == "geometry":
            return receipt.parent / "lib"
    raise SystemExit("Install the geometry packages first. See docs/pipeline/geometry.md")


def main():
    argparse.ArgumentParser(description="Make the STEP files of Phase 13").parse_args()
    with tempfile.TemporaryDirectory(dir=Path.home()) as work:
        subprocess.run(
            [
                "docker", "run", "--rm", "--pull=never", "--network=none", "--read-only",
                "--cap-drop=ALL", "--security-opt=no-new-privileges", "--memory=1g",
                "--cpus=1", "--user", container_user(),
                "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m", "--env=HOME=/tmp",
                "--volume", f"{packages()}:/engine:ro",
                "--volume", f"{SERVICE}:/service:ro",
                "--volume", f"{PARTS}:/parts.py:ro",
                "--volume", f"{work}:/work",
                "--entrypoint=python3", IMAGE, "-I", "-B", "/parts.py",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        for made in sorted(path for path in Path(work).rglob("*") if path.is_file()):
            target = FIXTURES / made.relative_to(work)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(made.read_bytes())
            print(target.relative_to(ROOT))


if __name__ == "__main__":
    main()
