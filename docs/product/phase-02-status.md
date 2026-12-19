# Phase 02 implementation status

[Phase 02 plan](../../plans/02-core.md) · [Fixture specification](../data/phase-02-fixtures.md) · [Phase 01 closeout](phase-01-closeout.md)

## Current state

Phase 02 has a local, runnable Rust headless slice on branch `core/phase-02`. This is implementation progress, not phase completion. Phase 01 remains open under its pilot, architecture approval, and native cross-platform evidence gates. The user directed the work to proceed while pilot discovery and unavailable local Windows/Linux machines remain deferred.

## Delivered in this slice

- Exact Rust 1.96.0 toolchain pin, workspace manifests, committed-format Cargo lockfile, `.gitignore`, Rust core crate, and CLI crate. The existing GitHub Actions matrix activates automatically when the workspace is present.
- Schema-versioned `Dataset` with a positive source generation, immutable `Arc`-backed point, cell and field chunks, validated connectivity/offsets/cell arity, field association, component count and dtype preservation.
- Serial, single-piece, uncompressed ASCII VTK XML `UnstructuredGrid` (`.vtu`) reader. It preserves all ten supported scalar dtypes and rejects malformed arrays, unsupported cell types, multiple pieces, other dataset types, and binary/appended/compressed payloads with typed errors.
- Deterministic in-memory unit-cube source with linear point pressure `100 + 10x + 20y + 40z`; the generated source equals the separately authored `F-CUBE` fixture.
- Immutable graph revisions with stable signatures, structural input validation and cycle rejection; a bounded nonblocking job queue; cancellation tokens; and stale/cancelled output publication checks.
- Five analytic operators for one canonical, axis-aligned VTK hexahedron: outward surface extraction, plane slice, linear scalar contour, inclusive cell threshold, and trilinear probe. Unsupported shape/type, field or parameter combinations fail explicitly.
- Headless `recipe` command that validates a graph revision and runs the F-CUBE surface, slice, contour, threshold, and probe path. The static fixture returns surface area 6, mid-plane slice area 1, slice pressure range 120–150 and area mean 135, and center point/cell pressure 135.
- F-MESH mixed triangle/quad/tetra data and F-CUBE analytic unit cube fixtures, with checksums, exact schemas, expected topology, dtype/association coverage, and independent geometry/pressure references in the fixture record.

## Reproduction and local checks

Run these commands from the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
python3 tools/check_specs.py
go run github.com/rhysd/actionlint/cmd/actionlint@v1.7.12
cargo run --locked -p isogaze -- validate fixtures/phase-02/f-mesh.vtu
cargo run --locked -p isogaze -- validate fixtures/phase-02/f-cube.vtu
cargo run --locked -p isogaze -- recipe fixtures/phase-02/f-cube.vtu
cargo run --locked -p isogaze -- history fixtures/phase-02/time-series/f-time.pvd
```

The local macOS run passed all **55 Rust unit, fixture, and CLI integration tests**, formatting, Clippy with warnings denied, locked build, specification checks, Actionlint, and JSON parsing of the recipe report. The JSON report includes the graph revision and signature and each operator result.

## Open Phase 02 exit gates

| Gate | State |
| --- | --- |
| Run locked formatting, Clippy, tests and builds on supported macOS, Windows and Linux CI runners | macOS passed formatting, Clippy, locked tests and build. An emulated Linux x86-64 Docker container passed all 55 locked tests and the locked build. The worker ran 49 Windows GNU tests under Wine before publication was exported. Native Windows MSVC verification remains open. |
| Headless command reproduces fixture outputs and validation report | F-MESH and F-CUBE validation commands pass locally. The F-CUBE analytic recipe command passes locally. |
| Typed graph execution for a general VTK scene | The F-CUBE recipe uses a typed executor that runs nodes in dependency order and checks cancellation and revision before returning outputs. Supported connections are direct from a single dataset source. |
| Pressure history and time-dependent source input | The PVD reader and history command reproduce center pressures 130, 135 and 145 at physical times 0, 0.5 and 2. See the [time series fixture](../data/phase-02-time-series.md). |
| Catalog and payload separation | The inspect command catalogs ASCII VTU declarations without decoding numeric arrays. The malformed-number fixture passes catalog discovery and fails full payload validation. |
| Broader VTK XML support | Not implemented. Binary, appended, compressed, parallel and multi-piece variants remain unsupported. |
| General operator coverage and numerical validation | Only the documented canonical axis-aligned hexahedron subset is supported for the five initial operators. |
| Cancellation and revision publication | The publication API commits graph results atomically. Tests cover cancellation, stale or superseded revisions, and preservation of the previous snapshot. Shared-job scheduling and native worker supervision remain later work. |

No changes from this branch have been pushed. Native Windows/Linux desktop tests and pilot evidence remain open from Phase 01, and the proposed architecture ADR has not been accepted.
