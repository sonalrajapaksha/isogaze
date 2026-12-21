# Phase 02 Time-Series Fixture (`F-TIME` Minimal Analytic Slice)

[Master §§4–5, 12–13](../archive/paraview-alternative-master-spec.md) · [Canonical data model](model.md) · [Format coverage](formats.md) · [Phase 02 static fixtures](phase-02-fixtures.md) · [Numerical contract](../science/numerics.md) · [Validation plan](../quality/validation.md) · [Phase 02 plan](../../plans/02-core.md)

This record specifies the deterministic analytic 3-frame ParaView Collection (`.pvd`) temporal fixture committed under `fixtures/phase-02/time-series/` for the Phase 02 pressure-history vertical slice. Per [Format coverage](formats.md), passing this fixture establishes support only for the documented single-part, empty-group, local-relative serial ASCII `.pvd` + `.vtu` subset and does not imply general temporal or partitioned collection support.

## Registry, Generation, Origin and Checksums

All files are original deterministic synthetic UTF-8 XML fixtures created for Isogaze Phase 02 with no third-party rights or pilot-data restrictions, safe for repository storage and PR CI. Each frame reuses the canonical `F-CUBE` unit-cube topology (`VTK_HEXAHEDRON = 12`, `[0, 1]^3`) with an exact binary-representable linear pressure field shifted by a per-frame constant offset.

| Asset | File | Role | Revision / seed | Size (bytes) | SHA-256 |
| --- | --- | --- | --- | ---: | --- |
| Collection | [f-time.pvd](../../fixtures/phase-02/time-series/f-time.pvd) | ParaView `.pvd` manifest (`type="Collection"`, `version="0.1"`, `byte_order="LittleEndian"`, `group=""`, `part="0"`) | `phase-02-v1` (deterministic, no RNG) | 359 | `b2c68b28e60c0bd93648388bb83c94e13f5b65505324f400b121495270588a77` |
| Frame 0 (`t = 0.0`) | [f-time-000.vtu](../../fixtures/phase-02/time-series/f-time-000.vtu) | Unit cube with pressure offset `-5.0` | `phase-02-v1` | 1999 | `85e6aadef006386753c327af4aea20022aa267317fa70cea03b053fe0fd62cf1` |
| Frame 1 (`t = 0.5`) | [f-time-001.vtu](../../fixtures/phase-02/time-series/f-time-001.vtu) | Unit cube with pressure offset `0.0` (byte-identical to [f-cube.vtu](../../fixtures/phase-02/f-cube.vtu)) | `phase-02-v1` | 2000 | `6da9d13e2cc7bfcb15476cf3cc5f90c8c84c220bce5813ac239f1d6d2f01cf99` |
| Frame 2 (`t = 2.0`) | [f-time-002.vtu](../../fixtures/phase-02/time-series/f-time-002.vtu) | Unit cube with pressure offset `+10.0` | `phase-02-v1` | 2000 | `57c4a9bc8a8e80da3d06517df619e185fd6d0813af6bbcc1eb213abfba4831df` |

## Shared Topology, Bounds and Field Schema

Every frame shares identical `schema_version = 1`, point count (`8`), bounds (`[0.0, 1.0]^3`), volume (`1.0`), surface area (`6.0`), and cell topology (`VTK_HEXAHEDRON = 12`, `connectivity = [0, 1, 2, 3, 4, 5, 6, 7]`, `offsets = [8]`, `types = [12]`), along with identical field schema:

| Field name | Association | Source VTK dtype | Components | Tuples | Behavior across frames |
| --- | --- | --- | ---: | ---: | --- |
| `pressure` | `Point` | `Float64` | `1` | `8` | Time-varying linear scalar field |
| `grad_pressure` | `Point` | `Float32` | `3` | `8` | Constant `(10.0, 20.0, 40.0)` |
| `vertex_index` | `Point` | `Int8` | `1` | `8` | Constant `[0, 1, 2, 3, 4, 5, 6, 7]` |
| `pressure` | `Cell` | `Float64` | `1` | `1` | Time-varying volume-average pressure |
| `cell_id` | `Cell` | `Int64` | `1` | `1` | Constant `[1]` |
| `zone_id` | `Cell` | `UInt32` | `1` | `1` | Constant `[100]` |

## Analytic Pressure Field and Temporal Expectations

For frame `k` with constant offset `delta_p_k`, the point pressure field is:

```text
p_k(x, y, z) = (100.0 + delta_p_k) + 10.0*x + 20.0*y + 40.0*z
```

| Frame | Physical time `t` | Source generation | Offset `delta_p` | Vertex `pressure` (`P0..P7`) | Point range | Center probe `(0.5, 0.5, 0.5)` | Interior probe `(0.25, 0.5, 0.75)` | Cell `pressure` |
| ---: | ---: | ---: | ---: | --- | --- | ---: | ---: | ---: |
| 0 | `0.0` | `1` | `-5.0` | `[95.0, 105.0, 125.0, 115.0, 135.0, 145.0, 165.0, 155.0]` | `[95.0, 165.0]` | `130.0` | `137.5` | `130.0` |
| 1 | `0.5` | `2` | `0.0` | `[100.0, 110.0, 130.0, 120.0, 140.0, 150.0, 170.0, 160.0]` | `[100.0, 170.0]` | `135.0` | `142.5` | `135.0` |
| 2 | `2.0` | `3` | `+10.0` | `[110.0, 120.0, 140.0, 130.0, 150.0, 160.0, 180.0, 170.0]` | `[110.0, 180.0]` | `145.0` | `152.5` | `145.0` |

### Irregular Physical Time Spacing Notes

Physical times `[0.0, 0.5, 2.0]` deliberately use irregular spacing (`dt_01 = 0.5`, `dt_12 = 1.5`) so filename ordinals (`000`, `001`, `002`) cannot be confused with physical times (see [Canonical data model](model.md) and [Numerical contract](../science/numerics.md)):

- **Exact center pressure history:** `[(0.0, 130.0), (0.5, 135.0), (2.0, 145.0)]` (tolerance `atol = 1e-12`, `rtol = 1e-12`).
- **Sample-based mean (center):** `(130.0 + 135.0 + 145.0) / 3 = 410.0 / 3 ≈ 136.66666666666666`.
- **Trapezoidal physical-time integral over `[0.0, 2.0]` (center):** `0.5 * (130.0 + 135.0) / 2 + 1.5 * (135.0 + 145.0) / 2 = 66.25 + 210.0 = 276.25`.
- **Trapezoidal physical-time-weighted mean over `[0.0, 2.0]` (center):** `276.25 / 2.0 = 138.125`.

## Unsupported `.pvd` Variants and Security Rejections

The Phase 02 reader (`crates/isogaze-core/src/vtk_series.rs`) explicitly rejects the following cases with typed `SeriesError` values:

- Empty `<Collection>` or missing `<VTKFile>` / `<Collection>` elements.
- Non-`Collection` `VTKFile` `type` attributes or non-empty `compressor` attributes.
- Non-empty `group` attributes or `part` attributes other than omitted / `"0"` (multi-part / multi-block temporal collections are deferred beyond this slice).
- Missing, non-numeric, or non-finite `timestep` attributes (`NaN`, `Inf`), duplicate timesteps, or non-ascending timesteps.
- Unsafe or invalid `file` attributes: empty strings, control characters, URI schemes (`http://`, `https://`, `file:`, etc.), absolute POSIX/Windows paths, parent-directory traversal (`..`), symlink escapes outside the `.pvd` directory, backslashes, non-`.vtu` extensions, and missing frame files.
- XML `<!DOCTYPE>` declarations or entity references (per [Threat model](../security/threat-model.md)).
- Cross-frame mismatches in `schema_version`, point count, cell types/offsets/connectivity, or field schema (`association`, `name`, `dtype`, `components`). Geometry coordinates and field values may vary across frames when topology and field schema match.

## Reproducible Verification and Planned CLI Commands

### Fixture Verification Commands (Available Now)

```sh
xmllint --noout \
  fixtures/phase-02/time-series/f-time.pvd \
  fixtures/phase-02/time-series/f-time-000.vtu \
  fixtures/phase-02/time-series/f-time-001.vtu \
  fixtures/phase-02/time-series/f-time-002.vtu
shasum -a 256 \
  fixtures/phase-02/time-series/f-time.pvd \
  fixtures/phase-02/time-series/f-time-000.vtu \
  fixtures/phase-02/time-series/f-time-001.vtu \
  fixtures/phase-02/time-series/f-time-002.vtu
```

### Planned Phase 02 CLI Commands

Once `vtk_series` is wired into `crates/isogaze-core/src/lib.rs` and the Phase 02 CLI:

```sh
# Unit tests for PVD parsing, schema validation, path guards, and analytic pressure history
cargo test --locked -p isogaze-core vtk_series::tests

# Reproduce center pressure history on F-TIME
cargo run --locked -p isogaze -- history fixtures/phase-02/time-series/f-time.pvd
```
