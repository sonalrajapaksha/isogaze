# Phase 03 implementation status

[Phase 03 plan](../../plans/03-preview.md) · [Developer preview packaging](../delivery/developer-preview.md) · [OpenFOAM-derived VTK fixture](../data/phase-03-openfoam-vtk.md) · [Traceability](../quality/traceability.md) · [Phase 02 status](phase-02-status.md)

## Current state

Phase 03 has a runnable Rust desktop preview (`crates/isogaze-desktop`), shared-core workflow/export/project persistence (`crates/isogaze-core`, `crates/isogaze-cli`), and portable cross-OS CI artifact packaging on branch `preview/phase-03`. This records verified implementation evidence and remaining open limits; it does not claim deferred pilot feedback, live macOS VoiceOver speech, or native Linux/Windows desktop GUI verification.

## Delivered in Phase 03

- **Desktop workbench (`crates/isogaze-desktop`):** `eframe`/`egui`/`wgpu` + `egui_dock` dockable workspace presets, native OS file picker and workspace fixture browser (`Phase 02 & 03`), virtualized catalog (`23` rows rendered out of `50,006` logical entries), typed pipeline outline with undo/redo, parameter/metadata inspector, bounded async `JobManager` drawer with observable cancellation and stale/exact/preview badges, pressure/velocity 3D rendering with glyphs and exact `f64` cell pick, and physical time controls.
- **Keyboard & command surfaces:** `Ctrl/Cmd+O` open dialog, `Ctrl/Cmd+K` command palette (including Open, Filter additions, Run Pipeline Exact/Preview, Run Workflow Exact, Cancel, Export Exact, Save Project, and Reopen Project), single-letter and arrow viewport shortcuts that stay active when app buttons hold focus while yielding typing to editable text inputs. The exact shared workflow has its own palette action so a keyboard-only run can execute analysis before exact export.
- **Shared-core analysis, plotting, export, and project persistence:** `Analysis (03C)` and `Plot (03C)` tabs, top-toolbar and command-palette `Export` routed through the asynchronous `JobManager` with exact-only enforcement (`QualityMode::Exact`, `ExportError::PreviewSubstitutionForbidden`) and SHA-256 `ExportArtifact` provenance, atomic `.isogaze.json` save and safe reopen (`PreviewProject`), and exact CLI/desktop parity on `fixtures/phase-03/openfoam-channel/channel.pvd`.
- **Portable developer preview packaging:** Unsigned CI archives via [Developer Preview Artifacts](../../.github/workflows/preview-artifacts.yml) (`macos-15`, `ubuntu-24.04`, `windows-2025`) and `tools/package_preview.py` with checksums and bundled CLI parity checks.

## Measured preview-subset benchmarks (`B02`, `B09`, `B12`)

Measured locally on **Apple M2, macOS 26.2 (`25C56`), `rustc 1.96.0 (ac68faa20 2026-05-25)`, `dev` profile locked build**:

```sh
cargo run --locked -p isogaze -- benchmark fixtures/phase-03/openfoam-channel/channel.pvd --trials 10
```

| Gate subset | Measured result (`channel.pvd`, 10 trials) | Gate check |
| --- | --- | --- |
| `B02` catalog subset | 4 frames, 5 fields; median `0.8230 ms`, p95 `3.5200 ms` | `p95 <= 100 ms` pass |
| `B09` cancel subset | p95 `0.0000 ms`, `prior_output_preserved=true` | `p95 <= 100 ms` pass |
| `B12` exact subset | `surface_faces=40`, `surface_area=18`, `slice_polygons=8`, `slice_area=4`, `slice_area_mean=128`, `contour_area=1`, `threshold_selected=16`, `history_samples=4`, `history_sample_mean=119.75`, `history_time_weighted_mean=121.75` | Exact analytic match |

The benchmark uses the default project threshold, which spans the fixture's full cell-field range and selects all 16 cells. The explicit `120–140` threshold recipe in the [fixture validation](../data/phase-03-openfoam-vtk.md) selects 8 cells.

## Deterministic smoke and accessibility evidence

### macOS Metal smoke (`--smoke`)

Command on Apple M2, macOS 26.2 (`25C56`), `rustc 1.96.0`:

```sh
cargo run --locked -p isogaze-desktop -- --smoke
```

- **Renderer & timing:** `Apple M2 (Metal, IntegratedGpu)`, `startup_to_first_frame_ms=32.40`, `frames_observed=14`, `frame_dt_p50_ms=82.08`, `frame_dt_p95_ms=298.22`.
- **Same-volume scratch isolation:** Step 5 writes its unique scratch project and export bundle on the same volume as the opened source (e.g., `target/debug/.isogaze-phase03-desktop-smoke-<pid>`) and removes only that exact directory on completion or failure, avoiding Windows cross-drive `portable_relative_source_path` rejections.
- **Verified 8-step sequence (`exit 0`):**
  - Open & pressure render (`channel.pvd`, `rev=1`, `hash=0x8dccbdf463cde8f9`, `pixels=48702`, `23/50006` virtual rows, `pick=Some((14, Some(112.0)))`).
  - Velocity switch, 45 vector glyphs, orbit diff, and keyboard focus (`vel_hash=0xaf00cae87a1a7b56`, `focus_verified=true`).
  - Dock layout cycle (`Default 3-Column` → `Bottom Inspector`, `6->6` tabs) and virtual catalog filter/selection.
  - Shared-core exact workflow at `t=0.75` (`rev=1`, `sig=0x90ff3c2bcf91cf47`, `surface_area=18.000`, `slice_area=4.000`, `slice_mean=128.0`, `contour_area=1.000`, `threshold_cells=8`, `history_time_mean=121.75`).
  - Preview job cancel preserves exact `rev=1` (`stale_while_running=true`, `cancel_acked=true`, `preserved=Some((1, "exact"))`).
  - Atomic save and safe reopen (`saved=true`, `fingerprint_matches=true`).
  - Reopened parity (`rev=3`, `sig_parity=true`, `slice_mean=128.0`) and preview-export guard (`preview_export_refused=true`).
  - Four verified exact exports (`csv-history` 203 B, `csv-slice` 1194 B, `svg-figure` 3712 B, `png-figure` 1152849 B) and cancelled-export preservation (`export_cancel_preserved=true`).
- **AccessKit labels observed:** `Catalog filter`, `Physical time`, `fluid_core_rank_00000`, `Layout: Bottom Inspector [D]`, `VTK 3D viewport`, `Color field`, `Color map`, and `Representation`.

### macOS OS accessibility tree and keyboard audit

- **Environment & AT state:** macOS 26.2 (`25C56`), Apple M2 arm64, `rustc 1.96.0`, `dev` profile (`isogaze-desktop --audit-events`), `AXIsProcessTrusted=true`, host VoiceOver **OFF** (`voiceOverOnOffKey=0`, `VoiceOver_running=false`; host settings left unmodified).
- **Verified AX semantics & shortcut policy:** macOS AX tree exposes the named time entry (`Physical time`), catalog filter (`Catalog filter`), viewport image (`VTK 3D viewport`), Open modal path input (`Dataset file path`), command palette search (`Command palette search`), and viewport combo boxes (`Color field`, `Color map`, `Representation`). Real keyboard `Tab` navigation onto toolbar buttons keeps single-letter (`P`, `D`, `F`, `M`, etc.) and arrow orbit shortcuts active while editable text fields retain text input focus.
- **Live keyboard-only journey via macOS `CGEvent` + `AXUIElement` (zero mouse input) on `fixtures/phase-03/openfoam-channel/channel.pvd`:**
  1. **Open (`Cmd+O` → type `fixtures/phase-03/openfoam-channel/channel.pvd` → `Return`):** Initial focus landed immediately on `AXTextField` `"Dataset file path"` (after fixing modal initial/return focus and removing a `Context` `RwLock` deadlock in `handle_keyboard` on `Cmd+K`); committed `rev 1`, `Synchronized`, `Legend: p (Point)`.
  2. **Select field (`F`):** Routed `[OS_KEY] command=CycleActiveField`; AX legend updated `Legend: p (Point)` → `Legend: U (Point)`.
  3. **Add slice (`Cmd+K` → `"slice"` → `Return`):** Focused `AXTextField` `"Command palette search"` and added `#2 Slice 'p' n=[1.00,0.00,0.00] d=2.00` (`STALE: showing committed rev 1 (pending Exact (Full Resolution) / draft)`).
  4. **Add point probe (`Cmd+K` → `"probe"` → `Return`) + center probe (`P`):** Added `#3 Probe [2.00, 0.50, 0.50]` and routed `[OS_KEY] command=PickCenterCell`.
  5. **Run exact outline (`Cmd+Return`):** Routed `[OS_KEY] command=RunExactGraph`; committed `rev 2 (Exact (Full Resolution))`, `Synchronized`, retaining `#3 Probe [2.00, 0.50, 0.50]`.
  6. **Export (`Cmd+K` → `"export"` → `Return`):** Directly after `Cmd+Return`, the app reported `Run the shared workflow before exporting` because `Cmd+Return` executes the outline graph (`committed_outputs`) rather than the shared-core `PreviewProject` workflow (`committed_workflow`). Continuing via keyboard-only `Shift+Tab` (×13) → `Analysis (03C)` (`AXRadioButton`) → `Space`/`Return` → `Tab` (×18) → `Run Workflow (Exact)` (`AXButton`) → `Space` committed shared workflow `rev 1 (Exact)` (`Surface: 40 faces, area=18.000000`, `Slice 'p': 8 polys, area=4.000000, mean=Some(116.0)`, `Contour 'p'=128.000: 4 polys, area=1.000000`, `History 'p': 4 samples, sample_mean=Some(119.75), time_mean=Some(121.75)`). Re-running `Cmd+K` → `"export"` → `Return` restored focus to `Run Workflow (Exact)`, displayed `Exported 4 verified exact artifact(s)`, and wrote four verified files under `target/isogaze-desktop-exports/`:
     - `phase03-history.csv` (203 B, SHA-256 `876d7a86dc29…`, exact point probe values at `[2, 0.5, 0.5]`: `p=116, 121, 128, 114` at `t=0, 0.25, 0.75, 1.5`)
     - `phase03-slice.csv` (1194 B, SHA-256 `078c1a4a7d44…`)
     - `phase03-history.svg` (3667 B, SHA-256 `1fc125b73925…`)
     - `phase03-history.png` (1152849 B, SHA-256 `3ca1380f4486…`)
- **Follow-up from the live keyboard run:** The command palette now exposes `Run Workflow (Exact)` separately from `Run Pipeline (Exact)`, so the shared-core execution needed by export is directly keyboard-accessible. `Cmd+Return` continues to execute only the pipeline graph; export still requires a committed exact shared workflow.
- **Known limitation:** Two upstream `egui_dock` `AXSplitter` handles remain unnamed.
- **Not claimed:** Live macOS VoiceOver speech has not been recorded or verified.

### Containerized Linux x86-64 check (emulated Docker/Xvfb — not native Linux desktop evidence)

- **Environment:** Ephemeral `rust:1.96-bookworm` (`linux/amd64` container on Apple Silicon Docker), `Xvfb :99`, `openbox`, Mesa Lavapipe Vulkan (`llvmpipe LLVM 15.0.6`), `libxkbcommon-x11-0`, and container-local AT-SPI2 D-Bus session (`IsEnabled=true`, `ScreenReaderEnabled=true` inside container only).
- **Lavapipe smoke (`68f3a4b`):** All 8 `--smoke` steps passed (`smoke_exit=0`, `startup_to_first_frame_ms=1091.00`, `step4_cancel_preserves_exact: stale_while_running=true cancel_acked=true preserved=Some((1, "exact"))`).
- **Containerized GNOME Orca `43.1` speech check (`68f3a4b`):** With `speech-dispatcher 0.11.4` + `sd_espeak-ng` (`espeak-ng 1.51`) writing to an ALSA file WAV sink, `pyatspi` enumerated 189 AT-SPI2 nodes including all six named controls (`Physical time`, `Catalog filter`, `Color field`, `Color map`, `Representation`, `VTK 3D viewport`). Twenty-eight `xdotool Tab` steps triggered 28 live Orca `SPEECH OUTPUT:` utterances (`Open... [Ctrl+O] push button.`, `Save push button.`, `Reopen push button.`, `Export push button.`, `Commands [Ctrl+K] push button.`, `Layout: Default 3-Column [D] push button.`, `Physical time entry.`, `Quality: Exact (Full Resolution) [M] push button.`, etc.), sending 486 audio chunks through `sd_espeak-ng` and producing a `2,609,370`-byte WAV file in the container; post-Tab `p`, `Right`, `d`, and `q` events confirmed X11 button-focus shortcut survival.
- **Scope boundary:** This is containerized/emulated Xvfb + Lavapipe evidence only and does **not** substitute for native Linux desktop hardware/GPU or native desktop screen-reader testing.

## Unresolved and deferred limits

| Limit | Status |
| --- | --- |
| Live macOS VoiceOver speech verification | Open — host VoiceOver remained off and unmodified; no spoken VoiceOver output is claimed. |
| Native Linux and Windows desktop GUI & assistive technology | Open — hosted CI verifies builds, tests, checksums, and headless CLI parity across macOS, Linux, and Windows; interactive native Linux and Windows desktop GPU/screen-reader runs remain unverified (Wine 7.7 lacked usable D3D12/Vulkan GPU). |
| Unnamed upstream `egui_dock` splitters | Open — two `AXSplitter` handles created inside `egui_dock` remain unnamed. |
| Phase 01/03 pilot discovery, permissioned datasets, and participant feedback | Deferred at user's direction; no external contact or pilot feedback is claimed. |
| Broader VTK/OpenFOAM formats & general unstructured meshes | Deferred to Phase 04–05 — Phase 03 supports serial uncompressed ASCII `.vtu` and local single-part `.pvd` on canonical axis-aligned hexahedral meshes and rejects unsupported variants with typed errors. |
