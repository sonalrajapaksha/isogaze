# Phase 01 local prototype evidence

Gemini Neon worker report (local commit `4dc66c5`) for [Phase 01 discovery](../../plans/01-discovery.md), [workspace specification](../../docs/design/workspace.md), [canonical data model](../../docs/data/model.md), and [ADR 0001](../../docs/architecture/decisions/0001-rust-core-and-isolated-adapters.md).

[ADR 0001](../architecture/decisions/0001-rust-core-and-isolated-adapters.md) remains proposed. The spike exercised typed mesh validation, explicit lease accounting, cooperative cancellation, catalog paging and a deterministic CPU pipeline on macOS ARM64. Desktop, GPU, cross-platform and independent adapter tests remain open.

## 1. Development environment and scratch artifact locations

| Item | Observed value |
| --- | --- |
| Machine | Apple M2 (arm64), 8-core GPU (Metal 4), 8,589,934,592 B (8 GiB) unified memory |
| OS | macOS 26.2 (`Build 25C56`, `Darwin 25.2.0 arm64`) |
| Toolchain | `rustc 1.96.0 (ac68faa20 2026-05-25)`, `cargo 1.96.0 (30a34c682 2026-05-25)` |
| External crates | None (pure Rust `std`, offline build, zero crates.io dependencies) |
| Scratch project path | `/tmp/isogaze-phase01-spike` (kept outside Git per [plans/01-discovery.md](../../plans/01-discovery.md)) |
| Reproducible local archive | `$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery/isogaze-phase01-spike.tar.gz` (21 KiB, excludes `target/` and `out/`) |
| Archive SHA-256 | `374791e5ba16c789280f32c1ce0d1706a2933b0adfab87fc93843c2b336d63fb` |
| Installed reference tools | None (`paraview`, `pvpython`, `vtkpython`, `gnuplot` unavailable to the prototype at run time) |

## 2. Architecture sketch and Ponytail scoping

Before writing code, two designs were evaluated against single-owner state, single task path, and minimal caller knowledge:

- **Shape A (rejected):** Shared mutable `Arc<Mutex<Workspace>>` updated directly by the background reader while the UI thread locks the same struct to render and browse the catalog. Rejected because reader locks contend with UI interactions (reproducing UI stalls), complicate atomic revision commits, and risk leaking partial state on cancellation.
- **Shape B (implemented):** Single-owner UI `Workbench` communicating with a single background worker exclusively over `mpsc` channels (`JobRequest` / `JobEvent`) and per-job `Arc<AtomicBool>` cancel tokens, publishing immutable `Arc<DatasetVersion>` and `Arc<RenderSnapshot>` handles backed by RAII `MemoryLease` guards.

| Module (`/tmp/isogaze-phase01-spike/src/`) | Lines | Owns | Boundary contract |
| --- | ---: | --- | --- |
| `model.rs` | 422 | `DatasetVersion`, `Topology`, `Geometry`, `Field`, `MemoryBudget`, `MemoryLease`, `SpikeError` | Validated monotonic offsets, vertex cardinality, index domain, checked 64-bit sizes, atomic RAII byte accounting |
| `vtk.rs` | 410 | Deterministic Legacy VTK 4.2 ASCII fixture writer + streaming parser | Reserves memory leases before allocating buffers; distinguishes `MalformedInput`, `UnsupportedVariant`, `MemoryBudgetExceeded`, `Cancelled` |
| `catalog.rs` | 197 | `VirtualCatalog`, `CatalogPage`, `CatalogId` | Materializes at most `limit` (capped at 256) rows per page; keeps `selected`, `visible`, and `locked` in separate sets by stable ID across paging, sort, and filter |
| `render.rs` | 424 | `RenderSnapshot`, `Camera`, `Framebuffer`, software Z-buffer + pick rasterizer, PPM writer | Camera-relative `f32` vertices from analytical `f64` coordinates; cell-ID pick buffer queries exact `DatasetVersion` `f64` data; NaN rendered in distinct magenta sentinel |
| `runtime.rs` | 297 | `Workbench` + background worker thread | Owns `requested_revision`, `committed_revision`, `stale`, and `JobStatus`; discards late/superseded worker completions without overwriting newer state |
| `main.rs` | 508 | `verify` harness and `interactive` command loop | Runs all deterministic assertions, concurrency/cancel/budget measurements, and live interactive commands (`load`, `orbit`, `zoom`, `pick`, `page`, `select`, `cancel`, `status`, `render`) |

### Changes from the initial sketch and known limits

1. **Atomic lease consolidation (`model.rs`, `vtk.rs`):** Added `MemoryLease::merge` instead of dropping temporary `points` + `topology` leases and re-acquiring a combined lease, eliminating a concurrent release/re-acquire race window.
2. **Narrowed field association (`model.rs`):** Kept `Association::Cell` only because the spike fixture exercises `CELL_DATA` scalars; point/face/field/block associations remain unexercised.
3. **Preview decimation stride (`render.rs`):** Adjusted `QualityLabel::DecimatedPreview` stride to `(cell_count / 256).max(2)` for `cell_count > 512` so decimated previews measurably reduce triangle count and memory footprint under the 512 KiB budget test.
4. **CPU rasterizer (`ponytail:` ceiling in `render.rs`):** Pure-CPU Z-buffered triangle/pick rasterizer gives deterministic offline PPM verification without GPU dependencies; must be replaced by a GPU pass (`wgpu`/Metal/Vulkan/DX12) once Phase 01 UI and driver testing begins.
5. **Filtered catalog scan (`ponytail:` ceiling in `catalog.rs`):** Unfiltered ID-sorted paging is `O(limit)` (4.0–6.8 µs); filtered/name-sorted queries linearly scan `indexed_count` (6.54–11.35 ms at 50,000 entries); add a prefix/trigram index if catalogs exceed 1M items.

## 3. Executed checks and observed evidence

The worker executed the checks on the local development machine with `cargo clippy --all-targets -- -D warnings` (0 warnings, 0.74 s) and `cargo build --release` (1.32 s). Two consecutive runs of `verify` into separate output directories (`out` and `out2`) were compared with `diff -rq` and confirmed **byte-identical** across all five `.vtk` fixtures and all three rendered `.ppm` images.

The timings below are two illustrative smoke runs of this CPU and CLI prototype. They do not establish a desktop responsiveness, scaling or comparative speed claim. A separate clean archive extraction passed offline Clippy and release build, and two additional runs produced byte-identical fixture and rendered output files. The cancellation check deliberately slowed reads to exercise a cooperative mid-job cancellation.

### 3.1 Parse-to-render, validation, and determinism

| Check | Observed result (Run 1 / Run 2) | Evidence / invariants proven |
| --- | --- | --- |
| Malformed VTK (OOB vertex index `99` for 4 points) | Rejected with `MalformedInput`; `leaked_bytes=0` | Fails topology validation before use; partial leases released |
| Unsupported VTK cell type (`VTK_TETRA = 10`) | Rejected with `UnsupportedVariant`; `leaked_bytes=0` | Explicitly refuses unsupported cell rather than silently skipping |
| Checked 64-bit buffer sizing (`u64::MAX` points) | Rejected with `MalformedInput: point buffer size overflow` | Checked 64-bit arithmetic prevents overflow before allocation |
| Small 40×40 mesh (`1,681` pts, `1,600` quads, 1 intentional `NaN`) | Parse `0.95 ms` / `0.63 ms`; snapshot `0.07 ms` / `0.04 ms`; render `1.38 ms` / `0.73 ms`; `31,290` rasterized pixels | `fnv1a=0xdf1a29b3ad5574e1`, center pick hits `cell=820`, `pressure_Pa=101773.875469 Pa`, `nan_count=1`, `inf_count=0`, `valid_count=1599` |
| Extreme-offset 32×32 mesh (`[1e7, -2.5e7, 5e6]`) | Render `1.01 ms` / `0.53 ms`; `31,290` rasterized pixels | Camera-relative `f32` projection retains camera-relative geometry; the picked cell reports its source-derived `f64` centroid `[10000000.031, -24999999.969, 5000000.027]` |
| Heavy 180×180 mesh (`32,761` pts, `32,400` quads, `64,800` tris) | Parse `17.66 ms` / `12.42 ms`; snapshot `1.25 ms` / `0.96 ms`; render `4.79 ms` / `4.00 ms` | Unthrottled end-to-end parse-to-render completes in ~17–24 ms; peak lease `7,259,408 B` |
| Determinism (`diff -rq out out2`) | Exit `0` (byte-identical) | Deterministic fixture generation, parse, snapshot, and raster output |

Observed SHA-256 digests of deterministic outputs in `/tmp/isogaze-phase01-spike/out`:

| File | SHA-256 |
| --- | --- |
| `fixture_small_40x40.vtk` | `b6e13126751e9b1e841f37075df7f241190bd2970c1177fb507f2aea0b40035e` |
| `fixture_offset_1e7_32x32.vtk` | `76951eda428de479f6fe1bde4f14c5f424523a5aec5dce8dde51862e207bcfaf` |
| `fixture_heavy_180x180.vtk` | `349866d73bc2948559f737516e7bac4cea4ae418016798e4a8397aa21f605266` |
| `fixture_malformed_oob_index.vtk` | `d8cb1437e2322d79d254aeb5cde47fa307512fbed813e58dcb5f64023a20453c` |
| `fixture_unsupported_cell_type.vtk` | `e9a14272a958c9421c426a0996c05ffc820c8eebe9ceb153990a59587478e1fd` |
| `render_small_40x40.ppm` | `11cad46d7f3d7476273930ddca3f87d1f879754761f90776aafaedb5827ec7ab` |
| `render_offset_1e7.ppm` | `2e657acd2bef61abc7ca052a085fd1e8857ecc25bf8c419a73028cd0feca4c8c` |
| `render_heavy_180x180.ppm` | `d6b052314a1a6ceee486d25267e864cba86011f0cac9ddafdcd38652a7a7f81b` |

### 3.2 Virtualized catalog, memory cap, cancellation, and responsive interaction

| Behavior proven | Observed result (Run 1 / Run 2) | Invariants verified |
| --- | --- | --- |
| Virtualized catalog (`50,000` logical entries) | Unfiltered page (20 rows, partial index `35,000/50,000`): `6.8 µs` / `4.0 µs`; filtered `fluid_core` descending page (25 rows of `12,500` matched, full index): `11.35 ms` / `6.54 ms` | Reports `indexed_complete` accurately; returns bounded page (`<= 256` rows); preserves `selected`, `visible`, and `locked` independently by stable `CatalogId` across paging, sorting, and filtering |
| Memory-cap enforcement (`512 KiB` = `524,288 B` cap) | Admitted small decimated preview (`live=152,928 B`); refused heavy 180×180 (`requested 786,272 B with 152,928 B in use`); `denied=1`, `peak=152,928 B <= 524,288 B` | Refused **before** allocating dependent buffers; prior committed revision (`rev=1`) remained intact; live bytes restored to `152,928 B`, and returned to `0 B` on drop |
| Responsive interaction during active parse + mid-flight cancel | `18` interactive UI ticks (orbit + catalog page + render) executed during active heavy parse: `p50=0.92 ms` / `0.70 ms`, `p95=1.20 ms` / `0.86 ms`, `max=1.20 ms` / `0.86 ms` | The 18 simulated interaction ticks each took under 2 ms; `stale=true` while active; `cancel_ack=0.0 µs` (acknowledgement rounded to the timer display resolution); `cancel_drain=5.02 ms` (across 4 ms poll cadence); prior committed revision preserved; temporary leases released back to baseline |
| Rapid revision supersession | Submitted slow heavy load followed immediately by fast offset load; `discarded_stale_events=1` | Late/cancelled worker result dropped cleanly with lease release; final committed revision matched latest request |
| Shutdown lease audit | `in_use_bytes=0`, `peak_bytes=7,259,408 B` | Zero leaked leases across valid, failed, refused, cancelled, and superseded paths |
| Interactive CLI session smoke | `status` → `page 0 5 fluid_core` (`matched=12500/50000`) → `select 1000004` → `orbit 0.3 0.1` (`0.64 ms`) → `zoom 0.9` (`0.60 ms`) → `pick 160 120` (`cell=820`, `101773.875469`) → `render` (`0.61 ms`, `fnv1a=0x83fb3d3cbf12b4da`) | Live interactive camera, catalog, pick, and render loop responds in <1 ms per command |

## 4. Limits of the original CPU spike

This section describes the initial CPU experiment. The [later engineering closeout](phase-01-closeout.md) records the desktop experiment, the independent VTK comparison and compatibility-worker isolation, including crash and hang checks.

The following requirements from [plans/01-discovery.md](../../plans/01-discovery.md), [docs/design/workspace.md](../../docs/design/workspace.md), and [ADR 0001](../../docs/architecture/decisions/0001-rust-core-and-isolated-adapters.md) remain open after the local spike:

1. **Unverified platforms and hardware:**
   - Only macOS 26.2 on Apple M2 (arm64, unified memory) was tested.
   - Windows x86-64 and Linux x86-64 (X11/Wayland) builds, rendering, packaging, and discrete CPU/VRAM memory separation are unverified.
2. **Unverified UI framework, docking, and multi-window behavior:**
   - No desktop UI toolkit candidate (e.g., `egui`/`eframe` + `egui_dock`, `iced`, `gpui`, `winit`, or native bindings) was evaluated in this spike.
   - Panel docking, detachment, layout persistence/migration with stable panel IDs, constrained-window tab fallback, high-DPI scaling, and multiple project windows are unverified.
3. **Unverified accessibility and assistive technology:**
   - Keyboard-only end-to-end journeys (`open -> field select -> slice -> probe -> export`), focus restoration across dialogs and recycled virtual catalog rows, shortcut conflict checks, and screen-reader semantics (macOS VoiceOver, Windows Narrator/NVDA, Linux Orca/AT-SPI) are unverified.
4. **Unverified GPU rendering and device-loss recovery:**
   - The spike used a CPU software rasterizer (`render.rs`). `wgpu`/Metal/Vulkan/DX12 buffer staging leases, culling/LOD policies, shader picking at extreme coordinates on GPU hardware, and GPU device-loss recovery/fallback are unverified.
5. **Unverified memory-cap dimensions beyond explicit Rust leases:**
   - `MemoryBudget` tracks explicit typed dataset and render-snapshot buffers via RAII leases, and currently excludes OS process RSS, allocator overhead/fragmentation, memory-mapped file residency, disk spill, or unified-vs-discrete GPU allocation accounting.
   - Cancellation was only tested cooperatively inside Rust parser loops (`chunk_delay_us` checkpoints), not against blocking OS I/O or non-cooperative native C/C++ libraries.
6. **Unverified compatibility-worker and independent-reference questions:**
   - An isolated compatibility worker still needs implementation and measurement.
   - Open questions blocking ADR 0001 acceptance: IPC serialization/shared-memory copy cost on matched meshes, non-cooperative worker kill grace period and resource cleanup, crash-without-project-or-UI-loss proof, exact numerical equivalence against an independent reference (ParaView/VisIt/PyVista), and third-party dependency license/redistribution impact.
7. **Unverified format breadth:**
   - Only Legacy VTK 4.2 ASCII `UNSTRUCTURED_GRID` with `Triangle=5`/`Quad=9` and `CELL_DATA` `double` scalars was parsed. Legacy binary endianness, 3D volume cells, VTK XML (`.vtu`/`.vtp`/`.vtm`/`.pvd`), OpenFOAM, VTKHDF, and multi-timestep physical-time series remain unverified.

## 5. ADR 0001 status after the initial CPU spike

| ADR 0001 confirmation criterion | Current status | Evidence / blocker |
| --- | --- | --- |
| Native Rust parse, snapshot, render, and cooperative cancel measured independently | Partial (local macOS ARM64 CPU path) | Measured in §3 above; GPU upload and real multi-million-cell corpora still needed |
| Matched isolated compatibility-adapter path measured on same workload | Unverified | Blocked: no native C/C++ compatibility adapter or subprocess IPC prototype yet |
| Crash containment without project or UI loss | Unverified | Blocked: requires out-of-process worker supervision fault-injection test |
| Exact output compared against independent reference | Unverified | Blocked: A matched cross-reader comparison is pending |
| Dependency versions, license evidence, and deployment coverage across P0 OSes | Unverified | Spike used zero crates; UI/GPU/adapter dependency matrix still undecided |
| **Recommendation** | **Keep ADR 0001 `Proposed`** | Do not accept until cross-platform UI/GPU, compatibility-worker IPC/crash, and independent reference tests land |

## 6. Local reproduction instructions

These commands use scratch files or archives on the original development machine. The distributed repository contains the report.

### Option A — Run directly from the local scratch directory

```sh
cd /tmp/isogaze-phase01-spike
cargo clippy --all-targets -- -D warnings
cargo build --release
./target/release/isogaze-phase01-spike verify /tmp/isogaze-phase01-spike/out
shasum -a 256 /tmp/isogaze-phase01-spike/out/render_*.ppm /tmp/isogaze-phase01-spike/out/fixture_*.vtk

# Interactive smoke session
printf "status\npage 0 5 fluid_core\nselect 1000004\norbit 0.3 0.1\nzoom 0.9\npick 160 120\nrender /tmp/isogaze-phase01-spike/out/interactive_orbit.ppm\nquit\n" \
  | ./target/release/isogaze-phase01-spike interactive /tmp/isogaze-phase01-spike/out/fixture_small_40x40.vtk
```

### Option B — Unpack from the local reproducible archive

```sh
phase01_archive="$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery/isogaze-phase01-spike.tar.gz"
shasum -a 256 "$phase01_archive"
# Expected: 374791e5ba16c789280f32c1ce0d1706a2933b0adfab87fc93843c2b336d63fb

phase01_scratch="$(mktemp -d -t isogaze-repro)"
tar -xzf "$phase01_archive" -C "$phase01_scratch"
cd "$phase01_scratch/isogaze-phase01-spike"
cargo run --release -- verify "$phase01_scratch/out"
```


## Linux x86-64 container smoke

The CPU spike compiled and passed its verification harness in a local Linux x86-64 container on the Apple Silicon development machine. It reproduced the macOS small-scene framebuffer fingerprint `0xdf1a29b3ad5574e1` and the cell 820 pressure value. Input rejection, catalog paging, memory accounting, cancellation and stale revision checks passed. This was an emulated headless container run with Rust 1.96.1. Native Linux desktop and GPU checks and all Windows checks remain open.

```sh
archive="$(git rev-parse --path-format=absolute --git-common-dir)/isogaze-discovery/isogaze-phase01-spike.tar.gz"
docker run --rm --platform linux/amd64 --network none \
  --mount "type=bind,src=$archive,dst=/local-spike.tar.gz,readonly" \
  rust@sha256:a339861ae23e9abb272cea45dfafde21760d2ce6577a70f8a926153677902663 \
  bash -euc 'tar -xzf /local-spike.tar.gz -C /tmp
    cd /tmp/isogaze-phase01-spike
    cargo build --release --locked --offline
    ./target/release/isogaze-phase01-spike verify /tmp/isogaze-out'
```
