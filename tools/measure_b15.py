#!/usr/bin/env python3
import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MESHES = ROOT / "fixtures/phase07/mesh"
CUBE = ROOT / "fixtures/phase-02/f-cube.vtu"


def adjust_pipe(case):
    case["reference"]["length_m"] = 0.1
    case["solver"]["iterations"] = 200


def change_pipe(case, trial):
    case["boundaries"][0]["mean_velocity_m_s"] *= 1 - 0.01 * (trial + 1)


def change_cantilever(case, trial):
    case["materials"][0]["young_modulus_pa"] *= 1 - 0.01 * (trial + 1)


PROBLEMS = {
    "laminar-pipe": ("pipe", adjust_pipe, change_pipe),
    "linear-cantilever": ("cantilever", lambda case: None, change_cantilever),
}


VERIFICATION_FAILED = 7


def isogaze(binary, *arguments):
    environment = dict(os.environ, ISOGAZE_MEMORY_BUDGET_BYTES="1073741824")
    result = subprocess.run(
        [binary, *map(str, arguments)], capture_output=True, text=True, env=environment
    )
    if result.returncode not in (0, VERIFICATION_FAILED):
        sys.exit(f"{' '.join(map(str, arguments))}: {result.stderr.strip()}")
    return result.stdout


def measure(binary, project, problem, scenario):
    started = time.perf_counter()
    summary = json.loads(isogaze(binary, "run", project))
    wall = round((time.perf_counter() - started) * 1000)
    tools = summary["mesher_wall_ms"] + summary["solver_wall_ms"]
    limit = max(2000, summary["solver_wall_ms"] / 10)
    row = {
        "problem": problem,
        "scenario": scenario,
        "reran": [stage["stage"] for stage in summary["stages"] if not stage["reused"]],
        "mesher_ms": summary["mesher_wall_ms"],
        "solver_ms": summary["solver_wall_ms"],
        "overhead_ms": wall - tools,
        "limit_ms": round(limit),
        "met": wall - tools <= limit,
        "stage_ms": {stage["stage"]: stage["wall_ms"] for stage in summary["stages"]},
        "verdict": summary["result"]["verification_verdict"],
    }
    print(json.dumps(row), flush=True)
    return row


def measure_problem(binary, problem, trials, directory):
    name, adjust, change = PROBLEMS[problem]
    shutil.copy(MESHES / f"{name}.step", directory)
    shutil.copy(MESHES / f"{name}.json", directory / "mesh.json")
    shutil.copy(CUBE, directory)
    project = directory / "project.json"
    isogaze(binary, "save-project", directory / CUBE.name, "--out", project)
    manifest = json.loads(project.read_text())
    manifest["pipeline"] = {
        "version": 1,
        "mesh": "mesh.json",
        "case": "case.json",
        "wall_time_s": 600,
    }
    project.write_text(json.dumps(manifest))
    original = json.loads(isogaze(binary, "case", "template", problem))
    adjust(original)
    case_path = directory / "case.json"
    rows = []
    for trial in range(trials):
        shutil.rmtree(directory / "project.json.stages", ignore_errors=True)
        case_path.write_text(json.dumps(original))
        rows.append(measure(binary, project, problem, "full"))
        changed = json.loads(json.dumps(original))
        change(changed, trial)
        case_path.write_text(json.dumps(changed))
        rows.append(measure(binary, project, problem, "parameter change"))
        rows.append(measure(binary, project, problem, "unchanged"))
    return rows


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", type=Path)
    parser.add_argument("--trials", type=int, default=3)
    parser.add_argument("--problem", choices=PROBLEMS, action="append")
    options = parser.parse_args()
    binary = options.binary.resolve()
    print(json.dumps({"machine": platform.platform(), "trials": options.trials}))
    rows = []
    for problem in options.problem or PROBLEMS:
        with tempfile.TemporaryDirectory(prefix="isogaze-b15-") as directory:
            rows += measure_problem(binary, problem, options.trials, Path(directory).resolve())
    for problem in options.problem or PROBLEMS:
        for scenario in ("full", "parameter change", "unchanged"):
            group = [
                row for row in rows if (row["problem"], row["scenario"]) == (problem, scenario)
            ]
            median = {
                key: statistics.median(row[key] for row in group)
                for key in ("mesher_ms", "solver_ms", "overhead_ms")
            }
            print(
                json.dumps(
                    {
                        "summary": problem,
                        "scenario": scenario,
                        "median": median,
                        "largest_overhead_ms": max(row["overhead_ms"] for row in group),
                        "runs_within_target": sum(row["met"] for row in group),
                        "runs": len(group),
                    }
                )
            )
    if not all(row["met"] for row in rows):
        sys.exit("B15 overhead target missed")


if __name__ == "__main__":
    main()
