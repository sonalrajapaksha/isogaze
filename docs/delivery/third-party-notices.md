# Third-party notices

[Delivery and release](release.md) · [Engine store](../pipeline/engine-store.md) · [STEP source review](../quality/geometry-licences.md)

This notice lists third-party components used by Isogaze at Phase 14, separated into dependencies compiled into Isogaze binaries, external engines and tools run as separate isolated processes, and test/benchmark data. It is an engineering inventory prepared for legal review, not legal advice.

## 1. Rust workspace dependencies (compiled into binaries)

All 414 external crates pinned in `Cargo.lock` (checked via `cargo metadata --format-version 1 --locked` on 26 December 2026) are available under permissive licences or dual-licensed with permissive terms (`MIT`, `Apache-2.0`, `Zlib`, `BSD-2-Clause`, `BSD-3-Clause`, `0BSD`, `ISC`, `Unlicense`, `BSL-1.0`, `Unicode-3.0`), with one bundled fallback font crate noted below. No mandatory GPL, AGPL, LGPL, or MPL crate is linked into the Rust binaries.

| Direct crate | Version | SPDX licence expression | Role |
| --- | --- | --- | --- |
| `bytemuck` | 1.25.2 | `Zlib OR Apache-2.0 OR MIT` | Plain-data casts for GPU buffers |
| `eframe` | 0.38.1 | `MIT OR Apache-2.0` | Desktop window and UI shell |
| `egui_dock` | 0.23.0 | `MIT` | Dockable pane layout |
| `epaint_default_fonts` | 0.38.1 | `(MIT OR Apache-2.0) AND OFL-1.1 AND Ubuntu-font-1.0` | Fallback proportional/monospace fonts (Hack / Ubuntu / Emoji fallback) |
| `flate2` | 1.1.11 | `MIT OR Apache-2.0` | Zlib/gzip compression |
| `libc` | 0.2.191 | `MIT OR Apache-2.0` | OS system bindings |
| `lz4_flex` | 0.14.2 | `MIT` | LZ4 compression |
| `memchr` | 2.8.4 | `Unlicense OR MIT` | Fast byte search |
| `objc2` | 0.6.5 | `MIT` | macOS Objective-C bridge |
| `objc2-metal` | 0.3.2 | `Zlib OR Apache-2.0 OR MIT` | macOS Metal graphics bindings |
| `png` | 0.18.1 | `MIT OR Apache-2.0` | PNG image export |
| `pollster` | 1.0.3 | `MIT OR Apache-2.0` | Minimal future executor |
| `quick-xml` | 0.38.3 | `MIT` | VTK XML reader |
| `rmcp` | 3.16.0 | `Apache-2.0` | Model Context Protocol server |
| `schemars` | 1.2.3 | `MIT` | JSON Schema generation |
| `serde` | 1.0.230 | `MIT OR Apache-2.0` | Serialization framework |
| `serde_json` | 1.0.157 | `MIT OR Apache-2.0` | JSON serialization |
| `skrifa` | 0.49.0 | `MIT OR Apache-2.0` | System font metrics |
| `tempfile` | 3.27.0 | `MIT OR Apache-2.0` | Temporary staging directories |
| `thiserror` | 2.0.21 | `MIT OR Apache-2.0` | Typed errors |
| `tokio` | 1.54.2 | `MIT` | Async runtime |
| `unicode-normalization` | 0.1.26 | `(MIT OR Apache-2.0) AND Unicode-3.0` | Unicode text normalization |
| `weezl` | 0.1.12 | `MIT OR Apache-2.0` | LZW codec |
| `wgpu` | 30.0.2 | `MIT OR Apache-2.0` | Cross-platform GPU rendering |
| `winapi-util` | 0.1.11 | `Unlicense OR MIT` | Windows utility bindings |
| `windows-sys` | 0.61.2 | `MIT OR Apache-2.0` | Windows OS bindings |

Transitive crates that offer copyleft alongside a permissive option are consumed under their permissive option:

- `r-efi` 7.2.0 (`MIT OR Apache-2.0 OR LGPL-2.1-or-later`) — used under MIT/Apache-2.0.
- `self_cell` 1.3.0 (`Apache-2.0 OR GPL-2.0-only`) — used under Apache-2.0.

Font note: `epaint_default_fonts` embeds fallback fonts governed by the SIL Open Font License 1.1 (`OFL-1.1`) and Ubuntu Font Licence 1.0 (`Ubuntu-font-1.0`). Preserve their copyright and licence texts in any binary distribution of `isogaze-desktop`, or replace the fallback fonts if Ubuntu-font-1.0 restrictions conflict with the chosen distribution terms.

## 2. External engines, meshers, and services (isolated separate processes)

Isogaze does not link against or embed the executables below. It launches them as separate supervised OS or container processes and exchanges data strictly through input/output files and standard streams. When users or release bundles install these engines from `engines/catalog.json` or pinned container images, each engine's upstream licence applies to that engine binary and its runtime libraries.

| Component | Version / Pin | Upstream licence | Process boundary |
| --- | --- | --- | --- |
| CalculiX CrunchiX (`ccx`) | 2.23 (`engines/catalog.json` and pinned image) | GPL-2.0-only (with SPOOLES public domain, ARPACK-NG BSD-3-Clause) | Separate process (Docker or local engine store) |
| Code_Aster | 18.2.1 (`engines/catalog.json`, conda-forge lock) | GPL-3.0-only AND CECILL-C AND Apache-2.0 AND LGPL-3.0-only (includes MFront/MGIS, MUMPS, METIS, Scotch, OpenBLAS) | Separate process (Linux x86-64 container / local engine store) |
| OpenFOAM (OpenCFD) | v2412 (`engines/catalog.json` and pinned image) | GPL-3.0-or-later | Separate process (Docker or local engine store) |
| Elmer FEM | 9.0 (`engines/catalog.json`) | GPL-2.0-or-later (solver/modules), LGPL-2.1-or-later (selected libraries) | Separate process (local engine store) |
| Gmsh | Pinned container image (ADR 0006) | GPL-2.0-or-later (with exception for specific modules) | Separate container process |
| fTetWild | Commit `8118f810` (`engines/catalog.json`) | MPL-2.0 (with Eigen MPL-2.0, Geogram BSD-3-Clause, libigl MPL-2.0, fmt/spdlog MIT, CLI11 BSD-3-Clause) | Separate process (local engine store) |
| OpenCASCADE (`cadquery-ocp`) | 7.9.3 (`engines/catalog.json`) | LGPL-2.1-only with OCCT Exception 1.0 | Separate geometry container process |
| build123d | 0.12.0 (`engines/catalog.json`) | Apache-2.0 | Separate geometry container process |
| VTK (optional comparison/adapter) | Host Python `vtk` package | BSD-3-Clause | Separate supervised Python adapter process |

Each local engine-store build copies upstream licence files into `entries/<digest>/` and pins their digests in `receipt.json`. If a future Isogaze distribution bundles any GPL, LGPL, MPL, or CECILL-C engine binary or container image, the release must include complete corresponding source code (or a compliant written offer, where allowed) and all required upstream notices.

## 3. Benchmark geometry and test fixtures

- **Original Isogaze capability fixtures** (`fixtures/capabilities/`): authored for Isogaze; individual README files record CC0-1.0 where stated.
- **Bundled NIST CAD fixtures** (`fixtures/geometry-corpus/`): 16 public-domain models from `usnistgov/engineering-design-models`.
- **External B29 corpus** (fetched on demand, never committed to this repository): governed by their respective upstream licences (CC BY 3.0 with author attribution for FreeCAD-library, GPL-2.0 for Prusa SL1/i3, GPL-3.0 for Prusa MINI and Voron-0/Tap, public domain for NIST). See [STEP source review](../quality/geometry-licences.md).
