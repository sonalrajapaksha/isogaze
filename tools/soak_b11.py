#!/usr/bin/env python3

import argparse
import hashlib
import json
import os
from pathlib import Path
import resource
import shutil
import subprocess
import sys
import tempfile
import time


def run_cli(binary, args):
    result = subprocess.run(
        [binary, *args],
        capture_output=True,
        text=True,
        check=False,
    )
    if result.returncode != 0:
        raise RuntimeError(
            f"command {args} exited {result.returncode}: {result.stderr.strip()}"
        )
    return json.loads(result.stdout) if result.stdout.strip() else {}


def count_open_fds():
    for candidate in ("/dev/fd", "/proc/self/fd"):
        if os.path.isdir(candidate):
            try:
                return len(os.listdir(candidate))
            except OSError:
                return None
    return None


def leftover_temps(root):
    found = []
    for path in root.rglob("*"):
        name = path.name
        if ".isogaze.tmp." in name or name.startswith(".isogaze-relink-"):
            found.append(str(path))
    return found


def sha256_hex(data):
    return hashlib.sha256(data).hexdigest()


def write_autosave_sidecar(manifest, draft_doc):
    saved_bytes = manifest.read_bytes()
    draft_json = json.dumps(draft_doc, indent=2) + "\n"
    payload = {
        "version": 1,
        "saved_at_ms": int(time.time() * 1000),
        "base_manifest_sha256": sha256_hex(saved_bytes),
        "manifest_json": draft_json,
        "manifest_sha256": sha256_hex(draft_json.encode("utf-8")),
    }
    Path(f"{manifest}.autosave.json").write_text(
        json.dumps(payload), encoding="utf-8"
    )


def create_project(binary, root, fixtures):
    shutil.copy(fixtures / "phase-02/f-cube.vtu", root / "cube.vtu")
    shutil.copy(fixtures / "phase07/mesh/cantilever.step", root / "cantilever.step")
    shutil.copy(fixtures / "phase07/mesh/cantilever.json", root / "mesh.json")
    case_path = root / "case.json"
    case_out = subprocess.run(
        [binary, "case", "template", "linear-cantilever"],
        capture_output=True,
        text=True,
        check=True,
    )
    case_path.write_text(case_out.stdout, encoding="utf-8")
    manifest = root / "project.json"
    subprocess.run(
        [binary, "save-project", str(root / "cube.vtu"), "--out", str(manifest)],
        capture_output=True,
        text=True,
        check=True,
    )
    doc = json.loads(manifest.read_text(encoding="utf-8"))
    doc["pipeline"] = {
        "version": 1,
        "mesh": "mesh.json",
        "case": "case.json",
        "wall_time_s": 120,
    }
    manifest.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")
    return manifest


def current_rss_bytes():
    child_rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    self_rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    if sys.platform != "darwin":
        child_rss *= 1024
        self_rss *= 1024
    return self_rss, child_rss


def run_soak(binary, duration_s, fixtures):
    started = time.monotonic()
    deadline = started + duration_s
    cycles = 0
    checkpoints = 0
    journal_recoveries = 0
    autosave_checks = 0
    relinks = 0
    safe_opens = 0
    max_fds = 0
    samples = []
    last_sample = started
    steady_journal_bytes = None
    steady_dir_bytes = None
    failures = []

    with tempfile.TemporaryDirectory(prefix="isogaze-b11-soak-") as tmp:
        workspace = Path(tmp)
        project_dir = workspace / "project"
        project_dir.mkdir()
        moved_dir = project_dir / "moved"
        moved_dir.mkdir()
        manifest = create_project(binary, project_dir, fixtures)
        journal_path = Path(f"{manifest}.journal.jsonl")

        while time.monotonic() < deadline:
            cycles += 1
            try:
                doc = json.loads(manifest.read_text(encoding="utf-8"))
                draft = dict(doc)
                draft["name"] = f"draft-cycle-{cycles}"
                saved_before = manifest.read_bytes()
                write_autosave_sidecar(manifest, draft)
                auto_status = run_cli(
                    binary, ["project", "autosave", str(manifest), "--status"]
                )
                if not auto_status.get("present") or not auto_status.get(
                    "differs_from_saved"
                ):
                    raise RuntimeError(f"unexpected autosave status: {auto_status}")
                if manifest.read_bytes() != saved_before:
                    raise RuntimeError("autosave modified saved manifest")
                run_cli(binary, ["project", "autosave", str(manifest), "--discard"])
                autosave_checks += 1

                doc["name"] = f"soak-cycle-{cycles}"
                manifest.write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")

                cp = run_cli(binary, ["project", "checkpoint", str(manifest)])
                if cp.get("status") != "checkpointed":
                    raise RuntimeError(f"unexpected checkpoint output: {cp}")
                checkpoints += 1

                with journal_path.open("ab") as handle:
                    handle.write(b'{"sequence":999999,"truncated')

                safe = run_cli(binary, ["project", "safe-open", str(manifest)])
                safe_opens += 1
                if safe.get("journal", {}).get("discarded_tail") is None:
                    raise RuntimeError("safe-open did not report partial journal tail")

                rec = run_cli(binary, ["project", "recover", str(manifest)])
                if not rec.get("journal_truncated"):
                    raise RuntimeError(f"recover did not truncate partial tail: {rec}")
                journal_recoveries += 1

                current_vtu = project_dir / doc["source_path"]
                alt_vtu = (
                    moved_dir / "cube.vtu"
                    if current_vtu.parent == project_dir
                    else project_dir / "cube.vtu"
                )
                shutil.move(str(current_vtu), str(alt_vtu))

                safe_missing = run_cli(
                    binary,
                    [
                        "project",
                        "safe-open",
                        str(manifest),
                        "--search-root",
                        str(moved_dir),
                    ],
                )
                safe_opens += 1
                if safe_missing.get("source", {}).get("status") != "missing":
                    raise RuntimeError("safe-open did not report missing moved source")

                relink = run_cli(
                    binary,
                    [
                        "project",
                        "relink",
                        str(manifest),
                        "--input",
                        "source",
                        "--target",
                        str(alt_vtu),
                    ],
                )
                if relink.get("content_changed") is not False:
                    raise RuntimeError(f"unexpected relink change: {relink}")
                relinks += 1

                temps = leftover_temps(workspace)
                if temps:
                    raise RuntimeError(f"leftover temp files: {temps}")

                fds = count_open_fds()
                if fds is not None:
                    max_fds = max(max_fds, fds)
                dir_bytes = sum(
                    p.stat().st_size for p in project_dir.rglob("*") if p.is_file()
                )
                j_bytes = journal_path.stat().st_size if journal_path.exists() else 0

                if cycles == 40:
                    steady_journal_bytes = j_bytes
                    steady_dir_bytes = dir_bytes
                elif cycles > 40 and steady_journal_bytes is not None:
                    if j_bytes > steady_journal_bytes + 8192:
                        raise RuntimeError(
                            f"unbounded journal growth: {j_bytes} > {steady_journal_bytes} + 8192"
                        )
                    if dir_bytes > steady_dir_bytes + 8192:
                        raise RuntimeError(
                            f"unbounded project dir growth: {dir_bytes} > {steady_dir_bytes} + 8192"
                        )

                now = time.monotonic()
                if now - last_sample >= 30.0 or cycles == 40:
                    self_rss, child_rss = current_rss_bytes()
                    samples.append(
                        {
                            "elapsed_s": round(now - started, 1),
                            "cycles": cycles,
                            "project_dir_bytes": dir_bytes,
                            "journal_bytes": j_bytes,
                            "open_fds": fds,
                            "self_max_rss_bytes": self_rss,
                            "child_max_rss_bytes": child_rss,
                        }
                    )
                    last_sample = now
            except Exception as exc:
                failures.append({"cycle": cycles, "error": str(exc)})
                break

    elapsed_s = round(time.monotonic() - started, 3)
    self_rss, child_rss = current_rss_bytes()
    return {
        "requested_duration_s": duration_s,
        "elapsed_s": elapsed_s,
        "single_project": True,
        "cycles": cycles,
        "checkpoints": checkpoints,
        "journal_recoveries": journal_recoveries,
        "autosave_checks": autosave_checks,
        "relinks": relinks,
        "safe_opens": safe_opens,
        "max_open_fds": max_fds,
        "steady_journal_bytes": steady_journal_bytes,
        "steady_project_dir_bytes": steady_dir_bytes,
        "self_max_rss_bytes": self_rss,
        "child_max_rss_bytes": child_rss,
        "samples": samples,
        "not_covered": [
            "8-hour full duration (unless --duration 28800 is passed)",
            "live Docker mesh/solve runs inside the soak loop",
            "desktop GUI interactive autosave loop",
        ],
        "failures": failures,
    }


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--duration", type=float, default=28800.0)
    parser.add_argument("--report", default=None)
    args = parser.parse_args()

    repo_root = Path(__file__).resolve().parents[1]
    summary = run_soak(args.binary, args.duration, repo_root / "fixtures")
    text = json.dumps(summary, indent=2)
    print(text)
    if args.report:
        Path(args.report).write_text(text + "\n", encoding="utf-8")
    return 1 if summary["failures"] else 0


if __name__ == "__main__":
    sys.exit(main())
