#!/usr/bin/env python3
import argparse
import hashlib
import json
import math
import sys
from pathlib import Path

COORDINATES = 1e-9
FIELDS = 2e-5
QUANTITIES = 5e-3
SHOWN_ONLY = {"root_stress_pa"}
NOT_REPRODUCED = 1
QUANTITIES_ONLY = 3


def flat(values):
    for value in values:
        if isinstance(value, list):
            yield from flat(value)
        else:
            yield math.nan if value is None else float(value)


def difference(reference, other):
    reference, other = list(flat(reference)), list(flat(other))
    if len(reference) != len(other):
        return math.inf
    largest = max(map(abs, reference), default=0.0)
    widest = 0.0
    for a, b in zip(reference, other):
        gap = abs(a - b)
        if math.isnan(gap):
            return math.inf
        widest = max(widest, gap)
    if widest == 0.0:
        return 0.0
    return widest / largest if largest else math.inf


def fields(dataset):
    found = {
        (field["name"], field["association"], field["components"]): field["values"]
        for field in dataset.get("fields", [])
    }
    cells = dataset.get("solved_cells")
    if cells:
        found |= {("p", "cell", 1): cells["p"], ("U", "cell", 3): cells["U"]}
    return found


def topology(dataset):
    cells = dataset.get("solved_cells")
    if cells:
        return {name: cells[name] for name in ("faces", "owner", "neighbour")}
    return dataset["cells"]


def cell_count(dataset):
    cells = dataset.get("solved_cells")
    return max(cells["owner"]) + 1 if cells else len(dataset["cells"]["types"])


def identity(result):
    provenance, report = result["provenance"], result["verification_report"]
    return {
        "schema version": result["schema_version"],
        "case": provenance["case"],
        "solver": [provenance[name] for name in ("solver", "version", "image")],
        "fields": sorted(fields(result["dataset"])),
        "units": {
            check["id"]: [[item["quantity"], item["unit"]] for item in check["evidence"]]
            for check in report["checks"]
        },
        "verdicts": {check["id"]: check["verdict"] for check in report["checks"]},
    }


def compare(reference, other):
    checks = []

    def check(name, gap, limit):
        checks.append((name, gap, limit, limit is None or gap <= limit))

    first, second = identity(reference), identity(other)
    for name in first:
        check(name, 0.0 if first[name] == second[name] else math.inf, 0.0)
    a, b = reference["dataset"], other["dataset"]
    same_mesh = len(a["points"]) == len(b["points"]) and topology(a) == topology(b)
    if same_mesh:
        check("coordinates", difference(a["points"], b["points"]), COORDINATES)
        theirs = fields(b)
        for key, values in fields(a).items():
            check(f"field {key[0]}", difference(values, theirs.get(key, [])), FIELDS)
    limit = None if same_mesh else QUANTITIES
    for name, value in reference["evidence"].items():
        if name in ("problem", "patches"):
            continue
        gap = difference([value], [other["evidence"].get(name)])
        check(name, gap, None if name in SHOWN_ONLY else limit)
    return same_mesh, checks


def main():
    parser = argparse.ArgumentParser(description="Compare two solver results under B14")
    parser.add_argument("reference", type=Path)
    parser.add_argument("other", type=Path)
    args = parser.parse_args()

    results = []
    for path in (args.reference, args.other):
        content = path.read_bytes()
        result = json.loads(content)
        provenance = result["provenance"]
        print(f"{path}\n  sha256 {hashlib.sha256(content).hexdigest()}")
        print(f"  solver on {provenance['platform']}, host {provenance['host_os']}")
        print(f"  {len(result['dataset']['points'])} points, {cell_count(result['dataset'])} cells")
        results.append(result)
    same_mesh, checks = compare(*results)
    for name, gap, limit, passed in checks:
        allowed = "shown only" if limit is None else f"limit {limit:g}"
        print(f"{'ok  ' if passed else 'FAIL'} {name}: difference {gap:.3g}, {allowed}")
    if not all(passed for *_, passed in checks):
        print("Not reproduced")
        return NOT_REPRODUCED
    if same_mesh:
        print("Reproduced at the array level, the level that B14 needs")
        return 0
    print("The meshes differ. Only the quantities are reproduced, so B14 stays open")
    return QUANTITIES_ONLY


if __name__ == "__main__":
    sys.exit(main())
