# Phase 03 OpenFOAM-Derived VTK Fixture and Workflow Validation (`F-FOAM-VTK-PREVIEW`)

[Master §§4–5, 9–10, 12–13](../archive/paraview-alternative-master-spec.md) · [Canonical data model](model.md) · [Format coverage](formats.md) · [Phase 02 static fixtures](phase-02-fixtures.md) · [Phase 02 time series](phase-02-time-series.md) · [Numerical contract](../science/numerics.md) · [CLI and exports](../projects/automation-and-export.md) · [Phase 03 plan](../../plans/03-preview.md)

This record specifies the deterministic OpenFOAM-derived VTK XML transient channel-flow fixture (`F-FOAM-VTK-PREVIEW`) committed under `fixtures/phase-03/openfoam-channel/`, together with its exact analytical references, Phase 03 open → slice → plot → export workflow contract, headless/desktop parity verification, and preview subset evidence for `B02`, `B09`, and `B12`.

Per [Format coverage](formats.md), passing this fixture establishes support **only** for the documented multi-cell canonical axis-aligned `VTK_HEXAHEDRON` serial uncompressed ASCII `.pvd`/`.vtu` subset and does **not** claim general polyhedral, unstructured tetra/wedge, binary/appended, compressed, or native decomposed OpenFOAM coverage (which remain Phase 04 scope).

## Registry, Generation, Origin and Checksums

All files are original deterministic synthetic UTF-8 XML assets created for Isogaze Phase 03 matching OpenFOAM `blockMesh` hexahedral topology and `foamToVTK -ascii` XML `UnstructuredGrid` + ParaView `.pvd` conventions (`p`, `U`, `cellID` across `PointData` and `CellData`). There are no third-party or pilot data restrictions; the complete 5-file fixture totals 16,236 bytes for fast PR CI execution.

| Asset | File | Role | Revision / seed | Size (bytes) | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| Collection | [channel.pvd](../../fixtures/phase-03/openfoam-channel/channel.pvd) | ParaView `.pvd` manifest (`type="Collection"`, `version="0.1"`, `byte_order="LittleEndian"`, `group=""`, `part="0"`) | `phase-03-v1` (deterministic, no RNG) | 420 | `ae15485139f123b74981cf5bbf1b87344ebe500d6603123c67966aafb17b54fd` |
| Frame 0 (`t = 0.0`) | [channel_0000.vtu](../../fixtures/phase-03/openfoam-channel/channel_0000.vtu) | `p = 132 - 8x`, `u_max = 2.0` | `phase-03-v1` | 3929 | `5a7c1810e296e62118d381bd12edf0425ab8f69b5d0ac98eb58da513917d5548` |
| Frame 1 (`t = 0.25`) | [channel_0001.vtu](../../fixtures/phase-03/openfoam-channel/channel_0001.vtu) | `p = 141 - 10x`, `u_max = 2.5` | `phase-03-v1` | 3971 | `096c6b1db916460207600e621977944089d02c97fb0c286392ed054f6362e6b9` |
| Frame 2 (`t = 0.75`) | [channel_0002.vtu](../../fixtures/phase-03/openfoam-channel/channel_0002.vtu) | `p = 152 - 12x`, `u_max = 3.0` | `phase-03-v1` | 3945 | `404a9799a356de923cd9fab68ca0af886c0c51eac5e200b929ad8e2374544426` |
| Frame 3 (`t = 1.5`) | [channel_0003.vtu](../../fixtures/phase-03/openfoam-channel/channel_0003.vtu) | `p = 126 - 6x`, `u_max = 1.5` | `phase-03-v1` | 3971 | `3d459c59fcc3611de40b9b00a1b038c925d65f5f41778c43160dcc73ea5c8379` |

## Geometry, Topology and Field Schema

- **Domain:** 3D rectangular channel `[0.0, 4.0] x [0.0, 1.0] x [0.0, 1.0]`.
- **Discretization:** `4 x 2 x 2 = 16` canonical axis-aligned `VTK_HEXAHEDRON` (`type = 12`) cells (`dx = 1.0`, `dy = 0.5`, `dz = 0.5`), `5 x 3 x 3 = 45` points.
- **Exact exterior boundary:** `16 * 6 = 96` cell faces minus `28` shared interior face pairs (`56` half-faces) = **40 outward exterior boundary faces** with exact total surface area **`18.0`** (`2*(4*1) + 2*(4*1) + 2*(1*1)`).

| Field name | Association | Source VTK dtype | Components | Tuples | Semantic role |
| --- | --- | --- | ---: | ---: | --- |
| `p` | `Point` | `Float64` | `1` | `45` | Kinematic pressure `p(x, t) = p_out(t) + G(t) * (4 - x)` |
| `U` | `Point` | `Float32` | `3` | `45` | Laminar duct velocity `(u_max(t) * 16 y(1-y) z(1-z), 0, 0)` with no-slip walls |
| `p` | `Cell` | `Float64` | `1` | `16` | Exact cell volume-averaged pressure `p(x_c, t)` |
| `U` | `Cell` | `Float32` | `3` | `16` | Cell-center FVM velocity `(0.5625 * u_max(t), 0, 0)` |
| `cellID` | `Cell` | `Int32` | `1` | `16` | OpenFOAM `foamToVTK` zero-based cell ordinal `0..=15` |

All numeric values in all four frames are exact binary-representable IEEE-754 floats (dyadic rationals with power-of-two denominators `<= 32`), eliminating decimal-conversion error. Comparison policy: exact equality for discrete counts, topology, associations, dtypes, and selected cell IDs; `atol = 1e-12`, `rtol = 1e-12` for `f64` analytic geometry/scalar/history assertions.

## Analytic Operator and Physical-Time References

### Spatial Reference Terms at Frame 2 (`t = 0.75`, `p = 152 - 12x`, `u_max = 3.0`)

| Operator | Parameters | Expected exact output |
| --- | --- | --- |
| Outward surface | `extract_hex_surface` | `40` exterior faces (all 28 interior pairs cancelled), total area `18.0` |
| Longitudinal seam slice | `z = 0.5`, normal `(0, 0, 1)`, field `p` | `8` deduplicated polygons, area `4.0`, range `[104.0, 152.0]`, area-weighted mean `128.0` |
| Transverse seam slice | `x = 2.0`, normal `(1, 0, 0)`, field `p` | `4` deduplicated polygons (no seam double-count), area `1.0`, range `[128.0, 128.0]`, mean `128.0` |
| Interior cross-section slice | `x = 1.5`, normal `(1, 0, 0)`, field `p` | `4` polygons, area `1.0`, mean `134.0` |
| Seam contour | field `p`, isovalue `128.0` (`x = 2.0`) | `4` deduplicated polygons, area `1.0`, centroid `(2.0, 0.5, 0.5)` |
| Interior contour | field `p`, isovalue `134.0` (`x = 1.5`) | `4` polygons, area `1.0`, centroid `(1.5, 0.5, 0.5)` |
| Cell threshold | `CellData p` in `[120.0, 140.0]` | `8` selected cells: `[1, 2, 5, 6, 9, 10, 13, 14]` (`p = 134.0` and `122.0`), `0` skipped non-finite |
| Centerline probe | `(2.0, 0.5, 0.5)` | `Point p = 128.0` (`Float64`), `Point U = (3.0, 0.0, 0.0)` (`Float32`), `Cell U = (1.6875, 0.0, 0.0)` (`Float32`) |
| Typed rejection | `contour` on vector `U` | Explicit `OperatorError::NonScalarField { components: 3 }` |

### Irregular Physical-Time Pressure History at `(2.0, 0.5, 0.5)`

| Frame | Physical time `t` | Source generation | `p(2.0, 0.5, 0.5, t)` | Centerline `U_x` (`PointData`) |
| ---: | ---: | ---: | ---: | ---: |
| 0 | `0.0` | `1` | `116.0` | `2.0` |
| 1 | `0.25` | `2` | `121.0` | `2.5` |
| 2 | `0.75` | `3` | `128.0` | `3.0` |
| 3 | `1.5` | `4` | `114.0` | `1.5` |

- **Sample-based arithmetic mean:** `(116 + 121 + 128 + 114) / 4 = 119.75` (exact).
- **Trapezoidal physical-time integral over `[0.0, 1.5]`:** `0.25 * 118.5 + 0.50 * 124.5 + 0.75 * 121.0 = 29.625 + 62.25 + 90.75 = 182.625` (exact).
- **Trapezoidal physical-time-weighted mean over `[0.0, 1.5]`:** `182.625 / 1.5 = 121.75` (exact; distinct from sample mean `119.75`).

## Compact Reusable Core APIs, Exports and CLI Exit Codes

Both desktop UI and headless CLI execute through the same `isogaze-core` modules:

- `isogaze_core::project`: `PreviewProject` (`schema_version = 1`), `save_atomic`, `load_safe`, portable relative source resolution, combined `.pvd` + frame SHA-256 `source_fingerprint`, and explicit `QualityMode::Exact | Preview`.
- `isogaze_core::workflow`: `open_source`, `default_project_for_source`, `build_workflow_graph`, `execute_workflow`, `execute_and_publish_workflow`, `run_project_file`, plus `OpenedSource::search_fields` and `OpenedSource::nearest_frame_index`.
- `isogaze_core::export`: `export_history_csv`, `export_slice_csv`, `export_history_svg` (true vector SVG 1.1), and `export_history_png` (standards-compliant PNG with `IHDR`, exact `pHYs` DPI metadata, `tEXt` provenance, and RFC 1950 zlib stored blocks). Every exact export refuses `QualityMode::Preview` (`PreviewSubstitutionForbidden`), stages to a sibling temp file, verifies byte length and SHA-256, checks cancellation immediately before atomic `rename`, and leaves prior destinations intact on error or cancel.

### CLI Exit Categories

| Exit code | Meaning |
| ---: | --- |
| `0` | Success (pure JSON report on stdout; zero human progress text) |
| `2` | Invalid CLI usage, malformed input/XML/JSON, or schema/parameter validation error |
| `3` | Unsupported format variant, operator capability, or preview substitution on exact export |
| `4` | Cancelled execution or export (prior published state and destination files left intact) |
| `5` | Runtime, missing file, overwrite-blocked destination, or I/O error |

## Reproducible Validation Commands

Run from the repository root:

```sh
# 1. Fixture XML well-formedness and SHA-256 verification
xmllint --noout fixtures/phase-03/openfoam-channel/channel.pvd fixtures/phase-03/openfoam-channel/channel_*.vtu
shasum -a 256 fixtures/phase-03/openfoam-channel/channel.pvd fixtures/phase-03/openfoam-channel/channel_*.vtu

# 2. Formatting, Clippy, locked workspace tests and build, and spec link checks
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
python3 tools/check_specs.py

# 3. End-to-end OpenFOAM-derived VTK open -> slice -> plot -> save/reopen -> exact export
cargo run --locked -p isogaze -- inspect fixtures/phase-03/openfoam-channel/channel.pvd
cargo run --locked -p isogaze -- history fixtures/phase-03/openfoam-channel/channel.pvd --field p --point 2.0,0.5,0.5
cargo run --locked -p isogaze -- save-project fixtures/phase-03/openfoam-channel/channel.pvd \
  --out target/phase03-review.isogaze.json --time 0.75 --field p \
  --slice-field p --slice-normal 0,0,1 --slice-offset 0.5 \
  --contour-field p --contour-value 128 \
  --threshold-field p --threshold-min 120 --threshold-max 140 \
  --probe 2,0.5,0.5 --history-field p
cargo run --locked -p isogaze -- execute target/phase03-review.isogaze.json
cargo run --locked -p isogaze -- export target/phase03-review.isogaze.json \
  --history-csv target/phase03-history.csv \
  --slice-csv target/phase03-slice.csv \
  --figure-svg target/phase03-history.svg \
  --figure-png target/phase03-history.png \
  --width 800 --height 480 --dpi 150 --overwrite

# 4. Preview subset of B02 (catalog-only scan), B09 (cancel & prior output), B12 (exact outputs)
cargo run --locked -p isogaze -- benchmark fixtures/phase-03/openfoam-channel/channel.pvd --trials 10
```

## Explicit Phase 03 Limits

- Supported geometry for surface/probe: one or more canonical axis-aligned `VTK_HEXAHEDRON` (`12`) cells with shared vertex topology. Other cells fail with a typed `OperatorError`. [Slices](../visualization/viewport.md#cutting-a-model-open) and [contours](../visualization/viewport.md#surfaces-of-equal-value) also accept tetrahedra, wedges, pyramids and skewed hexahedra, and interpolate a field that is not linear.
- Supported VTK subset: serial single-`<Piece>` uncompressed ASCII `.vtu` and single-part (`part="0"`), empty-group (`group=""`) local relative `.pvd` collections. Binary, appended, compressed, multi-piece, and native decomposed OpenFOAM case directories remain deferred to Phase 04.
- PNG figure export writes uncompressed RFC 1951 stored blocks inside valid RFC 1950 zlib streams to keep core zero-dependency during Phase 03; lossless DEFLATE compression can replace stored blocks when large raster output size warrants a dependency decision.
