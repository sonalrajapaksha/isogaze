"""Run the checked-in two-engine cases, resuming successful comparisons."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
CASES = ROOT / "fixtures" / "capabilities"


def fingerprint(folder, binary, digest):
    checksum = hashlib.sha256(digest.encode())
    for path in [binary, *sorted(folder.rglob("*"))]:
        if path.is_file():
            checksum.update((path.name if path == binary else str(path.relative_to(folder))).encode())
            with path.open("rb") as source:
                for block in iter(lambda: source.read(1024 * 1024), b""):
                    checksum.update(block)
    return checksum.hexdigest()


def compare(binary, folder, digest, destination, retry):
    identity = fingerprint(folder, binary, digest)
    if destination.is_file():
        saved = json.loads(destination.read_text())
        if saved.get("inputs") == identity and saved.get("exit_code") == 0 and saved.get("comparison", {}).get("passed") is True:
            print(f"resume {folder.name}", flush=True)
            return True
    command = [str(binary), "capability", "compare", folder.parent.name, folder.name, digest]
    while True:
        result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
        if result.returncode == 6 and "refused: solver comparison needs " in result.stderr and "available (" in result.stderr:
            print(result.stderr.strip(), flush=True)
            time.sleep(retry)
            continue
        try:
            report = json.loads(result.stdout)
        except json.JSONDecodeError:
            report = {"stdout": result.stdout}
        passed = result.returncode == 0 and report.get("passed") is True
        if fingerprint(folder, binary, digest) != identity:
            raise RuntimeError(f"Inputs changed during {folder.name}. Restart the batch.")
        record = dict(inputs=identity, receipt=digest, comparison=report,
                      exit_code=result.returncode, stderr=result.stderr)
        temporary = destination.with_suffix(".tmp")
        temporary.write_text(json.dumps(record, indent=2, allow_nan=False) + "\n")
        temporary.replace(destination)
        print(f"{'pass' if passed else 'fail'} {destination}", flush=True)
        return passed


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("receipt")
    parser.add_argument("results", type=Path)
    parser.add_argument("--binary", type=Path, default=ROOT / "target/release/isogaze")
    parser.add_argument("--retry-seconds", type=int, default=60)
    args = parser.parse_args()
    if not re.fullmatch("[0-9a-f]{64}", args.receipt) or args.retry_seconds < 1:
        parser.error("Supply a lowercase SHA-256 receipt and a positive wait in seconds.")
    args.results.mkdir(parents=True, exist_ok=True)
    failures = []
    cases = sorted(CASES.glob("*/*-aster/case.json"))
    if not cases:
        parser.error("The checkout has no Code_Aster comparison cases.")
    for case in cases:
        folder = case.parent
        destination = args.results / f"{folder.parent.name}--{folder.name}.json"
        if not compare(args.binary.resolve(), folder, args.receipt, destination, args.retry_seconds):
            failures.append(folder.name)
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
