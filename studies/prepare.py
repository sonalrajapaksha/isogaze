#!/usr/bin/env python3
import argparse
import json
import shutil
import subprocess
from pathlib import Path

STUDIES = Path(__file__).resolve().parent
PLACEHOLDER = STUDIES.parent / "fixtures/phase-02/f-cube.vtu"
WALL_TIME_S = 600
SCOPE = {
    "readable_roots": ["."],
    "writable_roots": [],
    "allowed_tools": ["proposal_submit", "proposal_status", "verify_report"],
    "budget": {
        "memory_bytes": 536870912,
        "disk_bytes": 16777216,
        "wall_time_ms": 30000,
        "concurrent_processes": 1,
    },
    "approval": {"starts_process_requires_approval": True},
}


def main():
    parser = argparse.ArgumentParser(description="Create a working copy of a design study")
    parser.add_argument("study", choices=["cantilever", "pipe"])
    parser.add_argument("directory", type=Path, help="a new directory outside the repository")
    parser.add_argument("--isogaze", default="isogaze")
    args = parser.parse_args()

    design = args.directory / "design"
    design.mkdir(parents=True)
    for source in (STUDIES / args.study).iterdir():
        if source.name != "plan.json":
            shutil.copy(source, design)
    placeholder = shutil.copy(PLACEHOLDER, args.directory / "placeholder.vtu")
    project = args.directory / "project.json"
    subprocess.run(
        [args.isogaze, "save-project", placeholder, "--out", project],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    manifest = json.loads(project.read_text())
    manifest["pipeline"] = {
        "version": 1,
        "mesh": "design/mesh.json",
        "case": "design/case.json",
        "wall_time_s": WALL_TIME_S,
    }
    manifest["agent_scope"] = SCOPE
    project.write_text(json.dumps(manifest, indent=2) + "\n")
    print(project)


if __name__ == "__main__":
    main()
