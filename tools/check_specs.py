#!/usr/bin/env python3
"""Check the Isogaze specification's local navigation and source coverage."""

import argparse
from collections import Counter, deque
import json
from pathlib import Path
import re
import subprocess
import sys
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
MASTER = ROOT / "Master-Spec.md"
TRACE = ROOT / "docs/quality/traceability.md"
BENCHMARKS = ROOT / "docs/quality/benchmarks.md"
LINK = re.compile(r"(?<!!)\[[^\]\n]+\]\(<?([^\s)>]+)>?\)")
REQUIREMENT = re.compile(r"\b(?:UX|DAT|SCI|VIS|RUN|HPC|PROJ|API|EXP|SEC|REL|OPS|DOC|AGT|VER|SOL|MESH|CASE|GEO|MAT|OPT)-\d{2}\b")
BENCHMARK = re.compile(r"\bB\d{2}\b")


def markdown_body(source):
    """Skip fenced code when extracting Markdown links and headings."""
    fence = None
    for line in source.splitlines():
        marker = re.match(r"^\s{0,3}(`{3,}|~{3,})(.*)$", line)
        if marker and fence is None:
            fence = marker[1]
        elif marker and marker[1].startswith(fence) and not marker[2].strip():
            fence = None
        elif fence is None:
            yield line


def anchors(source):
    seen = Counter()
    for line in markdown_body(source):
        heading = re.match(r"^#{1,6}\s+(.+?)\s*#*\s*$", line)
        if heading:
            anchor = re.sub(r"[^\w -]", "", heading[1].lower()).replace(" ", "-")
            index = seen[anchor]
            seen[anchor] += 1
            yield f"{anchor}-{index}" if index else anchor


def rows(source):
    for line in markdown_body(source):
        if line.startswith("|"):
            yield [cell.strip() for cell in line.strip("|").split("|")]


def compare_ids(expected, observed, label, errors):
    counts = Counter(observed)
    for missing in sorted(expected - counts.keys()):
        errors.append(f"{label} is missing {missing}")
    for extra in sorted(counts.keys() - expected):
        errors.append(f"{label} has undefined ID {extra}")
    for duplicated in sorted(item for item, count in counts.items() if count > 1):
        errors.append(f"{label} lists {duplicated} more than once")


def verify_sources(documents, errors):
    master = documents[MASTER]
    trace = list(rows(documents[TRACE]))
    for label, pattern in (
        ("Requirements", REQUIREMENT),
        ("Benchmarks", BENCHMARK),
    ):
        expected = set(pattern.findall(master))
        observed = [item for row in trace for item in pattern.findall(row[0])]
        compare_ids(expected, observed, label, errors)
    compare_ids(
        set(BENCHMARK.findall(master)),
        [item for row in rows(documents[BENCHMARKS]) for item in BENCHMARK.findall(row[0])],
        "Benchmark acceptance criteria",
        errors,
    )
    phase_files = sorted((ROOT / "plans").glob("[0-9][0-9]-*.md"))
    phases = [file.name[:2] for file in phase_files]
    plans_index = documents[ROOT / "plans/README.md"]
    indexed = re.findall(r"\[(\d{2})\]\(\d{2}-[^)]+\.md\)", plans_index)
    if indexed != phases or len(set(phases)) != len(phases):
        errors.append("Phase plan index must list each numbered plan file once in order")
    for row in trace:
        if REQUIREMENT.match(row[0]):
            for phase in re.findall(r"\d{2}", row[2]):
                if phase not in phases:
                    errors.append(f"{row[0]} references unknown phase {phase}")


def verify_links(documents, errors):
    headings = {file: set(anchors(source)) for file, source in documents.items()}
    links = {file: set() for file in documents}
    for file, source in documents.items():
        for line in markdown_body(source):
            for destination in LINK.findall(line):
                try:
                    url = urlsplit(destination)
                except ValueError:
                    errors.append(f"{file.relative_to(ROOT)} has invalid URL {destination}")
                    continue
                if url.scheme or url.netloc:
                    continue
                target = (file.parent / unquote(url.path)).resolve() if url.path else file
                if not target.is_relative_to(ROOT) or not target.exists():
                    errors.append(f"{file.relative_to(ROOT)} has broken link {destination}")
                    continue
                if url.fragment and target in headings and unquote(url.fragment) not in headings[target]:
                    errors.append(f"{file.relative_to(ROOT)} has missing anchor {destination}")
                if target in documents:
                    links[file].add(target)
    visit = deque([ROOT / "README.md"])
    seen = set(visit)
    while visit:
        for target in links[visit.popleft()] - seen:
            seen.add(target)
            visit.append(target)
    for file in sorted(documents.keys() - seen):
        errors.append(f"{file.relative_to(ROOT)} is unreachable from README.md")


def check_structure_levels(source, registry, errors):
    tables = source.split("## Structures: analysis types", 1)[1]
    claims, coverage = tables.split("### Structure and durability evidence limits", 1)
    levels = {entry["id"]: entry["level"] for entry in registry["capabilities"]}
    mapped = {}
    for cells in rows(coverage.split("\n## ", 1)[0]):
        if len(cells) != 3 or cells[0] in ("Matrix row", "---"):
            continue
        keys = re.findall(r"`([a-z0-9-]+)`", cells[1])
        if not keys or not cells[2] or cells[0] in mapped:
            errors.append(f"Missing or duplicate registry mapping for {cells[0]}")
        mapped[cells[0]] = keys
    seen = set()
    for cells in rows(claims):
        if len(cells) != 6 or cells[-1] not in {"12", "14"}:
            continue
        name, grade = cells[0], cells[2]
        if name in seen:
            errors.append(f"Duplicate structure claim for {name}")
        seen.add(name)
        if not grade.isdigit():
            errors.append(f"{name} needs a numerical structure grade")
            continue
        for key in mapped.get(name, []) or [None]:
            if key is None and grade == "0":
                continue
            if key not in levels or int(grade) > levels[key]:
                errors.append(f"{name} claims {grade} but {key} has {levels.get(key, 'no registry entry')}")
    for name in mapped.keys() - seen:
        errors.append(f"Unmatched structure evidence row: {name}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--registry-cli", type=Path, help="Compare structure and durability levels to this built Isogaze CLI")
    args = parser.parse_args()
    paths = [ROOT / "README.md", MASTER]
    for folder in ("docs", "plans"):
        paths.extend(sorted((ROOT / folder).rglob("*.md")))
    try:
        documents = {file: file.read_text(encoding="utf-8") for file in paths}
        errors = []
        verify_sources(documents, errors)
        verify_links(documents, errors)
        if args.registry_cli:
            result = subprocess.run(
                [str(args.registry_cli.resolve()), "capability", "list", "--cases", "fixtures/capabilities"],
                cwd=ROOT, capture_output=True, text=True, check=True,
            )
            matrix = ROOT / "docs/product/full-platform/capability-matrix.md"
            check_structure_levels(documents[matrix], json.loads(result.stdout), errors)
    except (KeyError, OSError, IndexError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Cannot read specification structure: {error}", file=sys.stderr)
        return 1
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(f"Specification checks passed for {len(paths)} Markdown files.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
