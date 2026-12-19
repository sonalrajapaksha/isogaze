# Phase 01 engineering closeout

[Phase plan](../../plans/01-discovery.md) · [Evidence log](phase-01-evidence.md) · [Desktop proof](phase-01-desktop.md)

## Verified local follow-up

- **macOS accessibility and keyboard.** The revised desktop proof associates the Catalog filter and VTK viewport with explicit names. The worker found those names in the live macOS accessibility tree and drove pick, orbit, dock toggle and quit through OS key events. Dock splitters still lacked names. VoiceOver speech, focus recovery when recycling virtual rows and detached native windows remain untested.
- **Compatibility worker.** An isolated ParaView 6.2.1 subprocess returned matching per-cell values, bounds and centroids on three legacy VTK fixtures, including the NaN count. It refused an oversized transfer before allocating the Rust buffer. Controlled crash and hang preserved the committed workbench state and framebuffer. A new process could read data afterward. An independent local rerun passed all of these checks. The spawn timing varied between runs, so the evidence favors reusing a worker rather than promising a startup budget.
- **Platform.** The [headless CPU spike](phase-01-prototype.md) passed in a local emulated Linux x86-64 container. Native Windows and Linux desktop, GPU and assistive-technology checks remain open.

Use egui/eframe with wgpu and AccessKit as the next candidate for native desktop testing. Continue evaluating an isolated compatibility process, with a persistent worker as a candidate for interactive latency. Both are provisional recommendations from the local evidence. [ADR 0001](../architecture/decisions/0001-rust-core-and-isolated-adapters.md) remains proposed.

The desktop and compatibility source archives and the full worker report are under `isogaze-discovery` in the repository's Git common directory. The report preserves the exact commands and observed cases from local worker commit `8640e22`.
