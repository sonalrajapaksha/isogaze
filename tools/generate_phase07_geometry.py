#!/usr/bin/env python3

import argparse
import hashlib
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

IMAGE = "dolfinx/dev-env@sha256:26cba2e85b7899e2938ff67fcc725a61a1c08ecb7d64455a223ea002f8de4436"
FIXTURES = Path(__file__).resolve().parents[1] / "fixtures/phase07/mesh"
TIMESTAMP = "2026-12-22T00:00:00"
BUILD = """
import sys
sys.path.insert(0, "/usr/local/lib")
import gmsh
gmsh.initialize(["gmsh", "-nopopup"], readConfigFiles=False)
gmsh.option.setString("Geometry.OCCTargetUnit", "M")
shapes = {
    "pipe": lambda: gmsh.model.occ.addCylinder(0, 0, 0, 0.1, 0, 0, 0.005),
    "cantilever": lambda: gmsh.model.occ.addBox(0, -0.02, -0.02, 1, 0.04, 0.04),
}
for name, build in shapes.items():
    gmsh.model.add(name)
    build()
    gmsh.model.occ.synchronize()
    gmsh.write(f"/work/{name}.step")
gmsh.finalize()
"""


def build():
    with tempfile.TemporaryDirectory(dir=Path.home()) as work:
        subprocess.run(
            [
                "docker", "run", "--rm", "--pull=never", "--network=none",
                "--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges",
                "--memory=256m", "--memory-swap=256m", "--cpus=1", "--pids-limit=64",
                "--user", f"{os.getuid()}:{os.getgid()}",
                "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m", "--env=HOME=/tmp",
                "--mount", f"type=bind,source={work},target=/work",
                "--workdir=/work", "--entrypoint=python3", IMAGE, "-I", "-c", BUILD,
            ],
            check=True,
            stdout=subprocess.DEVNULL,
        )
        files = {}
        for name in ("cantilever.step", "pipe.step"):
            text = (Path(work) / name).read_text(encoding="ascii")
            text, count = re.subn(r"'\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d'", f"'{TIMESTAMP}'", text)
            if count != 1:
                raise SystemExit(f"{name}: expected one timestamp, found {count}")
            files[name] = re.sub(r"[ \t]+$", "", text, flags=re.MULTILINE)
    files["SHA256SUMS"] = "".join(
        f"{hashlib.sha256(text.encode()).hexdigest()}  {name}\n"
        for name, text in files.items()
    )
    return files


def main():
    parser = argparse.ArgumentParser(description="Generate the Phase 07 STEP fixtures with the pinned gmsh image.")
    parser.add_argument("--check", action="store_true", help="compare without writing")
    check = parser.parse_args().check
    changed = []
    for name, text in build().items():
        path = FIXTURES / name
        if check:
            if not path.is_file() or path.read_text(encoding="ascii") != text:
                changed.append(name)
        else:
            path.write_text(text, encoding="ascii", newline="\n")
    if changed:
        print("Generated geometry differs: " + ", ".join(changed), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
