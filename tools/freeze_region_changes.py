#!/usr/bin/env python3

import argparse
import hashlib
from pathlib import Path
import random
import shutil

FILES = ("before.json", "after.json", "change.json")


def main():
    parser = argparse.ArgumentParser(
        description="Freeze region changes and set a random third aside without running it"
    )
    parser.add_argument("made", type=Path)
    parser.add_argument("visible", type=Path)
    parser.add_argument("held_out", type=Path)
    parser.add_argument("sums", type=Path)
    parser.add_argument("--seed", type=int, default=1305)
    arguments = parser.parse_args()
    cases = sorted(path.parent for path in arguments.made.glob("*/change.json"))
    if len(cases) != len(list(arguments.made.glob("*/plan.json"))):
        raise SystemExit("Some planned changes have no truth")
    hidden = set(random.Random(arguments.seed).sample([case.name for case in cases], len(cases) // 3))
    lines = []
    for case in cases:
        target = (arguments.held_out if case.name in hidden else arguments.visible) / case.name
        target.mkdir(parents=True)
        for name in FILES:
            shutil.copy(case / name, target / name)
            digest = hashlib.sha256((case / name).read_bytes()).hexdigest()
            lines.append(f"{digest}  {case.name}/{name}")
    arguments.sums.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"{len(cases) - len(hidden)} visible, {len(hidden)} held out")


if __name__ == "__main__":
    main()
