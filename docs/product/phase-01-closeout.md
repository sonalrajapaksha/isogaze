# Phase 01 engineering closeout

[Phase plan](../../plans/01-discovery.md) · [Evidence log](phase-01-evidence.md) · [Desktop proof](phase-01-desktop.md)

## Verified local follow-up

- **macOS accessibility and keyboard.** The revised desktop proof associates the Catalog filter and VTK viewport with explicit names. The worker found those names in the live macOS accessibility tree and drove pick, orbit, dock toggle and quit through OS key events. Dock splitters still lacked names. VoiceOver speech, focus recovery when recycling virtual rows and detached native windows remain untested.
- **Compatibility worker.** An isolated ParaView 6.2.1 subprocess returned matching per-cell values, bounds and centroids on three legacy VTK fixtures, including the NaN count. It refused an oversized transfer before allocating the Rust buffer. Controlled crash and hang preserved the committed workbench state and framebuffer. A new process could read data afterward. An independent local rerun passed all of these checks. The spawn timing varied between runs, so the evidence favors reusing a worker rather than promising a startup budget.
- **Platform.** The [headless CPU spike](phase-01-prototype.md) passed in a local emulated Linux x86-64 container. Native Windows and Linux desktop, GPU and assistive-technology checks remain open.

Use egui/eframe with wgpu and AccessKit as the next candidate for native desktop testing. Continue evaluating an isolated compatibility process, with a persistent worker as a candidate for interactive latency. Both are provisional recommendations from the local evidence. [ADR 0001](../architecture/decisions/0001-rust-core-and-isolated-adapters.md) remains proposed.

The desktop and compatibility source archives and the full worker report are under `isogaze-discovery` in the repository's Git common directory. The report preserves the exact commands and observed cases from local worker commit `8640e22`.

## Matched selective reading

The second Neon worker ran five alternating warm-cache trials per reader at each of 1, 900 and 9,000 synthetic VTK blocks, with 36,000 cells across the collection. On the 9,000-block case, both readers returned the same selected block with 18 points, four cells, matching bounds and the same pressure range. Median headless times were **926.4 ms for ParaView 6.2.1** (819–1,718 ms) and **4.62 ms for the narrow Rust reader** (4.33–5.00 ms). The Rust reader scanned a flat manifest and opened one raw, uncompressed VTU payload. ParaView retained its composite pipeline and wider reader semantics. These results support a selective-reader design for this workload. An application-level performance claim needs the production reader and an equivalent full workflow.

For a separate analytic legacy VTK cube, the Rust reader and ParaView agreed within 1e-9 on volume 8.0 and integrals 80.0 and 108.0. The worker report and results are saved as `matched-fblocks-worker.md` and `matched-fblocks-results.json` in the local evidence directory. The same harness is `paraview_matched.py`, with `--suite matched --runs 5 --profile` for the original trial design. The worker's source and report are available in local commit `80c4363`. A separate one-trial rerun passed all three selected-block comparisons and the cube check. Its raw output is saved as `matched-fblocks-recheck.json`.

A [separate expanded local benchmark](phase-01-scaled-benchmark.md) reran the earlier fixtures and extended coverage to 36,000 blocks, with zero output mismatches. At 9,000 blocks, its ParaView median was 1,546.5 ms (range 1,499–1,616 ms), about 67% higher than the initial run. The Rust reader median was 5.4 ms (4.9–5.9 ms). The 900-block ParaView median moved from 155.3 ms to 102.5 ms. Both runs were on the shared Mac under background load. The initial and expanded runs started with 1-minute load averages of 3.57 and 3.82 respectively, and ended at 2.73 and 2.92. The cause of the run-to-run variation was not isolated. Pilot discovery is deferred at the user's direction. Native Linux and Windows desktop testing is deferred until those systems are available.

## Reproduction on the original Mac

The evidence archives, harnesses, raw results and worker commits are local to the development machine. This PR contains the reports. A fresh clone does not contain these artifacts.

Set `PVPYTHON` to the cached ParaView 6.2.1 `pvpython` path before running the compatibility proof. The desktop checks use a macOS GUI session, Xcode command-line tools and the dependency cache from the original build. The keyboard audit requires existing Accessibility permission. These commands use fresh copies and rewrite the original scratch paths in the desktop and compatibility source.

```sh
set -e
phase01_archives="$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery"
phase01_scratch="$(mktemp -d -t isogaze-phase01-repro)"
(
  cd "$phase01_archives"
  shasum -a 256 -c <<'HASHES'
374791e5ba16c789280f32c1ce0d1706a2933b0adfab87fc93843c2b336d63fb  isogaze-phase01-spike.tar.gz
19cce9552bd5ffa29f838ce10e6d3bd75660b11c0bd3cb3fc6bd645888939536  isogaze-phase01-desktop.tar.gz
c31a47df9de745fd2ac7a5289f9c5919da567df707efd8cd3a32efe0f5a8e609  isogaze-phase01-desktop-v2.tar.gz
b4ab325761ca5a1e48ff6242e1ff245617733a7b983e2b4ca139427ce5a7cfaa  isogaze-phase01-compat.tar.gz
HASHES
  for archive in spike desktop desktop-v2 compat; do
    tar -xzf "isogaze-phase01-$archive.tar.gz" -C "$phase01_scratch"
  done
)
PVPYTHON="${PVPYTHON:-$HOME/.cache/isogaze-baseline/ParaView-6.2.1.app/Contents/bin/pvpython}"
python3 - "$phase01_scratch" "$PVPYTHON" <<'PYTHON'
import json
from pathlib import Path
import re
import sys

root = Path(sys.argv[1])
for project, filename in (
    ("desktop", "src/main.rs"),
    ("desktop-v2", "src/main.rs"),
    ("desktop-v2", "verify_ax_keys.swift"),
    ("compat", "src/main.rs"),
):
    path = root / f"isogaze-phase01-{project}" / filename
    source = path.read_text().replace("/tmp/isogaze-phase01-", f"{root}/isogaze-phase01-")
    if project == "compat":
        source, count = re.subn(
            r'(const PVPYTHON_BIN: &str =\s*)"[^"]+"',
            lambda match: match[1] + json.dumps(sys.argv[2], ensure_ascii=False),
            source,
        )
        assert count == 1
    path.write_text(source)
PYTHON
(cd "$phase01_scratch/isogaze-phase01-spike" &&
  cargo run --offline --locked --release -- verify out)
(cd "$phase01_scratch/isogaze-phase01-desktop" &&
  cargo run --offline --locked --release -- --smoke)
(cd "$phase01_scratch/isogaze-phase01-desktop-v2" &&
  cargo run --offline --locked --release -- --smoke &&
  swiftc -O verify_ax_keys.swift -o verify_ax_keys &&
  ./verify_ax_keys)
(cd "$phase01_scratch/isogaze-phase01-compat" &&
  cargo run --offline --locked --release)
```

## Phase exit

| Exit criterion | Evidence and state |
| --- | --- |
| Validated parse/render and independent numerical reference | Exercised on synthetic legacy VTK fixtures on macOS; the CPU path also passed in an emulated Linux x86-64 container. |
| Measured improvement on a real user workflow | The matched synthetic workload supports the selective-read hypothesis. A representative consented workflow and reference hardware are still needed. |
| Consenting pilots and usable fixtures | [Local intake and comparison protocol](phase-01-pilot.md) prepared. Interviews and permissioned pilot data are pending. |
| Architecture decisions | Provisional egui/eframe and isolated adapter recommendations recorded. Native Linux and Windows desktop/GPU tests, live assistive-technology use, and distribution constraints are still open. |

Phase 01 remains open under its existing exit criteria. Both Neon assignments finished and all evidence remains local.
