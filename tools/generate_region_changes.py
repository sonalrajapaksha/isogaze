#!/usr/bin/env python3

import argparse
import os
from pathlib import Path
import random
import shutil
import subprocess
import tempfile

from generate_phase13_geometry import IMAGE, packages

PARTS = Path(__file__).resolve().parent / "phase13_region_parts.py"
FEWEST_FACES = 40
MOST_FACES = 110


def sources(corpus, seed):
    fitting = [
        path
        for path in sorted(corpus.glob("vis-part-*.step"))
        if FEWEST_FACES <= path.read_bytes().count(b"ADVANCED_FACE") <= MOST_FACES
        and path.read_bytes().count(b"MANIFOLD_SOLID_BREP") == 1
    ]
    return random.Random(seed).sample(fitting, 2)


def main():
    parser = argparse.ArgumentParser(description="Make the wide set of region changes")
    parser.add_argument("corpus", type=Path)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--seed", type=int, default=1305)
    arguments = parser.parse_args()
    arguments.destination.mkdir(parents=True)
    with tempfile.TemporaryDirectory(dir=Path.home()) as chosen:
        for path in sources(arguments.corpus, arguments.seed):
            print(path.name)
            shutil.copy(path, chosen)
        subprocess.run(
            [
                "docker", "run", "--rm", "--pull=never", "--network=none", "--read-only",
                "--cap-drop=ALL", "--security-opt=no-new-privileges", "--memory=2g",
                "--cpus=2", "--user", f"{os.getuid()}:{os.getgid()}",
                "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m", "--env=HOME=/tmp",
                "--volume", f"{packages()}:/engine:ro",
                "--volume", f"{PARTS}:/parts.py:ro",
                "--volume", f"{chosen}:/sources:ro",
                "--volume", f"{arguments.destination.resolve()}:/work",
                "--entrypoint=python3", IMAGE, "-I", "-B", "/parts.py", str(arguments.seed),
            ],
            check=True,
        )


if __name__ == "__main__":
    main()
