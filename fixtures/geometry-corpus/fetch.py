#!/usr/bin/env python3
import concurrent.futures
import hashlib
import json
import shutil
import sys
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent
MANIFEST = ROOT / "manifest.json"
DEFAULT_OUT = ROOT / "downloaded"


def sha256_file(path):
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def fetch_one(entry, destination_dir):
    target = destination_dir / entry["filename"]
    if target.is_file():
        actual = sha256_file(target)
        if actual == entry["sha256"]:
            return ("ok", entry["filename"], "cached")
    sample = entry.get("sample_path")
    if sample:
        sample_file = ROOT / sample
        if sample_file.is_file() and sha256_file(sample_file) == entry["sha256"]:
            shutil.copy2(sample_file, target)
            return ("ok", entry["filename"], "copied_sample")
    request = urllib.request.Request(
        entry["url"],
        headers={"User-Agent": "isogaze-corpus-fetch/1.0"},
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            data = response.read()
    except Exception as error:
        return ("error", entry["filename"], str(error))
    actual = hashlib.sha256(data).hexdigest()
    if actual != entry["sha256"]:
        return (
            "error",
            entry["filename"],
            f"checksum mismatch: expected {entry['sha256']}, got {actual}",
        )
    target.write_bytes(data)
    return ("ok", entry["filename"], "downloaded")


def main():
    args = sys.argv[1:]
    verify_only = "--verify-only" in args
    args = [arg for arg in args if arg != "--verify-only"]
    destination = Path(args[0]).resolve() if args else DEFAULT_OUT
    manifest = json.loads(MANIFEST.read_text(encoding="utf-8"))
    files = manifest["files"]

    if verify_only:
        checked = 0
        failed = []
        for entry in files:
            sample = entry.get("sample_path")
            if not sample:
                continue
            path = ROOT / sample
            checked += 1
            if not path.is_file():
                failed.append(f"{sample}: missing")
                continue
            actual = sha256_file(path)
            if actual != entry["sha256"]:
                failed.append(f"{sample}: expected {entry['sha256']}, got {actual}")
        if failed:
            for line in failed:
                print(line, file=sys.stderr)
            return 1
        print(f"Verified {checked} checked-in sample STEP files.")
        return 0

    destination.mkdir(parents=True, exist_ok=True)
    ok_count = 0
    errors = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=8) as pool:
        futures = [pool.submit(fetch_one, entry, destination) for entry in files]
        for future in concurrent.futures.as_completed(futures):
            status, name, detail = future.result()
            if status == "ok":
                ok_count += 1
            else:
                errors.append(f"{name}: {detail}")
    print(f"Fetched {ok_count}/{len(files)} visible STEP files into {destination}")
    if errors:
        for line in sorted(errors):
            print(line, file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
