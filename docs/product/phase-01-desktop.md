# Phase 01 native desktop evidence

[Local CPU spike](phase-01-prototype.md) · [Workspace specification](../design/workspace.md) · [Architecture decisions](../architecture/decisions/README.md)

The Gemini Neon worker built an `eframe 0.38.1` scratch window with the `wgpu` and AccessKit features and `egui_dock 0.23.0`. The window reused the Rust VTK reader, workbench and CPU rasterizer and displayed its pixel output as a Metal-backed texture. The worker recorded the initial run in local commit `e2d7f29`. A separate local run of Clippy, the locked offline release build and the desktop smoke command passed on the Apple M2 development machine.

| Check | Reproduced observation |
| --- | --- |
| Render presentation | The native window selected Apple M2 Metal, loaded a generated legacy VTK mesh and changed its framebuffer output on orbit. Picking reported the selected source cell and pressure. |
| Catalog and layout | The last frame rendered 26 visible rows from a synthetic 50,000-row catalog. A right-to-bottom split change preserved the three tabs, dataset and catalog selection. |
| Job lifecycle | The smoke run cancelled an active second load, kept the first committed result, then committed a third load at an extreme coordinate offset. Picking reported the selected cell's source-derived float64 centroid. |
| Internal focus | The smoke harness requested and observed egui focus. OS keyboard delivery and a full keyboard journey remain open. |
| Accessibility nodes | The checkbox and button had names. The filter input and viewport image produced unnamed nodes. Use explicit label associations and image descriptions, then test what assistive technology announces. Dock tab and splitter semantics were inspected in dependency source. |

The rerun exited successfully in 1.79 seconds with about 110 MiB maximum RSS for the entire smoke workload. The worker's earlier timed run exited in 1.43 seconds. These are development smoke results with three test loads and one cancel. B00 requires end-to-end cold startup and idle private memory on reference hardware. B07 requires a native mesh pipeline and its own device and workload matrix.

## Framework decision

The local evidence supports egui as a candidate. GPUI was reviewed through package metadata and remains a candidate without a runtime test in this experiment. Keep the framework decision and ADR 0001 open pending live screen-reader and OS keyboard workflows, virtual-row focus recovery, native window detachment, actual GPU mesh drawing and device recovery, Linux and Windows runs, and an independent compatibility-worker comparison.

## Local reproduction

Both source archives are stored under `isogaze-discovery` in this repository's Git common directory. The desktop archive SHA-256 is `19cce9552bd5ffa29f838ce10e6d3bd75660b11c0bd3cb3fc6bd645888939536`. The original CPU archive checksum is listed in the [CPU report](phase-01-prototype.md). The desktop scratch source expects the original CPU source and generated fixtures at `/tmp/isogaze-phase01-spike`.

From the repository root on the local macOS machine:

```sh
phase01_archives="$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery"
shasum -a 256 "$phase01_archives"/isogaze-phase01-*.tar.gz
tar -xkzf "$phase01_archives/isogaze-phase01-spike.tar.gz" -C /tmp
(cd /tmp/isogaze-phase01-spike && cargo run --offline --locked --release -- verify /tmp/isogaze-phase01-spike/out)
desktop_scratch="$(mktemp -d -t isogaze-desktop)"
tar -xzf "$phase01_archives/isogaze-phase01-desktop.tar.gz" -C "$desktop_scratch"
cd "$desktop_scratch/isogaze-phase01-desktop"
cargo clippy --offline --locked --all-targets -- -D warnings
cargo build --offline --locked --release
/usr/bin/time -l ./target/release/isogaze-phase01-desktop --smoke
```

If the original CPU scratch checkout already exists and matches the archived code, use it and skip its extraction. Offline builds use the dependency cache populated by the original local desktop build. The smoke command opens and closes a real native window.
