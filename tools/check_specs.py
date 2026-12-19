#!/usr/bin/env python3
"""Check the Isogaze specification's local navigation and source coverage."""

from collections import Counter, deque
from pathlib import Path
import re
import sys
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]
MASTER = ROOT / "ParaView-Alternative-Master-Spec.md"
TRACE = ROOT / "docs/quality/traceability.md"
BENCHMARKS = ROOT / "docs/quality/benchmarks.md"
LINK = re.compile(r"(?<!!)\[[^\]\n]+\]\(<?([^\s)>]+)>?\)")
REQUIREMENT = re.compile(r"\b(?:UX|DAT|SCI|VIS|RUN|HPC|LIVE|PROJ|MIG|API|AI|EXP|SEC|REL|OPS|DOC)-\d{2}\b")
COMPLAINT = re.compile(r"\bC\d{2}\b")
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
        ("Complaints", COMPLAINT),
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


def main():
    paths = [ROOT / "README.md", MASTER]
    for folder in ("docs", "plans"):
        paths.extend(sorted((ROOT / folder).rglob("*.md")))
    try:
        documents = {file: file.read_text(encoding="utf-8") for file in paths}
        errors = []
        verify_sources(documents, errors)
        verify_links(documents, errors)
    except (KeyError, OSError, IndexError) as error:
        print(f"Cannot read specification structure: {error}", file=sys.stderr)
        return 1
    if errors:
        print("\n".join(errors), file=sys.stderr)
        return 1
    print(f"Specification checks passed for {len(paths)} Markdown files.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
