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

The [later macOS run](phase-01-closeout.md) fixed those two names and verified OS keyboard delivery. The table above describes the first desktop run.

The [closeout reproduction steps](phase-01-closeout.md#reproduction-on-the-original-mac) verify the archive checksums and build fresh copies of the original and updated desktop proofs. Scratch artifacts remain on the original development machine.
