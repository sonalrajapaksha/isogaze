#!/usr/bin/env python3
import argparse
import subprocess
from pathlib import Path

from generate_phase13_geometry import IMAGE, container_user, packages

PARTS = Path(__file__).resolve().parent / "phase14_assembly_parts.py"


def main():
    parser = argparse.ArgumentParser(description="Make typical assemblies with loads")
    parser.add_argument("destination", type=Path)
    parser.add_argument("--seed", required=True)
    parser.add_argument("--count", type=int, required=True)
    arguments = parser.parse_args()
    arguments.destination.mkdir(parents=True)
    subprocess.run(
        [
            "docker", "run", "--rm", "--pull=never", "--network=none", "--read-only",
            "--cap-drop=ALL", "--security-opt=no-new-privileges", "--memory=2g",
            "--cpus=2", "--user", container_user(),
            "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=16m", "--env=HOME=/tmp",
            "--volume", f"{packages()}:/engine:ro",
            "--volume", f"{PARTS}:/parts.py:ro",
            "--volume", f"{arguments.destination.resolve()}:/work",
            "--entrypoint=python3", IMAGE, "-I", "-B", "/parts.py", arguments.seed, str(arguments.count),
        ],
        check=True,
    )


if __name__ == "__main__":
    main()
