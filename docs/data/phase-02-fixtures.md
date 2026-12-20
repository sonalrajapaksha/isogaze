# Phase 02 Fixtures (`F-MESH` and `F-CUBE`)

[Master §§4–5, 12–13](../archive/paraview-alternative-master-spec.md) · [Canonical data model](model.md) · [Format coverage](formats.md) · [Numerical contract](../science/numerics.md) · [Validation plan](../quality/validation.md) · [Phase 02 plan](../../plans/02-core.md)

This record specifies the independent Phase 02 serial ASCII VTK XML UnstructuredGrid (`.vtu`) acceptance fixtures committed to the repository for pull-request CI and headless vertical-slice validation. Per [Format coverage](formats.md), passing these two fixtures establishes support only for the documented serial ASCII single-piece `.vtu` subset and must not be inferred as full VTK XML family coverage.

## Registry, Generation, Origin and Checksums

| Fixture ID | File | Origin and generator | Revision / seed | Rights and storage | Size (bytes) | SHA-256 |
| --- | --- | --- | --- | --- | ---: | --- |
| `F-MESH` | [f-mesh.vtu](../../fixtures/phase-02/f-mesh.vtu) | Original hand-authored deterministic synthetic ASCII VTK XML `UnstructuredGrid` (`version="0.1"`, `byte_order="LittleEndian"`, UTF-8) created for Isogaze Phase 02 | `phase-02-v1` (deterministic, no RNG) | Original repository test asset; no third-party or pilot restrictions; committed in git for PR CI | 2366 | `136268cca6115b1a24cf23d2fee7b6863bd6e293a1846fb95d0e353aa938f326` |
| `F-CUBE` | [f-cube.vtu](../../fixtures/phase-02/f-cube.vtu) | Original deterministic analytic unit-cube ASCII VTK XML `UnstructuredGrid` (`version="0.1"`, `byte_order="LittleEndian"`, UTF-8) created for Isogaze Phase 02 | `phase-02-v1` (deterministic, no RNG) | Original repository test asset; no third-party or pilot restrictions; committed in git for PR CI | 2000 | `6da9d13e2cc7bfcb15476cf3cc5f90c8c84c220bce5813ac239f1d6d2f01cf99` |

Both files target `isogaze-core` `SCHEMA_VERSION = 1`, omit `<!DOCTYPE>` and external XML entities, and use exact binary-representable IEEE-754 floating-point values so `Float32`/`Float64` parsing and analytic comparisons introduce zero decimal-conversion error. Together, the two fixtures exercise all 10 `VtkDtype` variants in `isogaze-core` (`Int8`, `UInt8`, `Int16`, `UInt16`, `Int32`, `UInt32`, `Int64`, `UInt64`, `Float32`, `Float64`) across both `Point` and `Cell` associations and component shapes `1`, `2`, `3` and `6`.

---

## `F-MESH` — Mixed-Cell Unstructured Grid (`fixtures/phase-02/f-mesh.vtu`)

`F-MESH` validates catalog/payload separation, core mixed-cell unstructured topology, strictly monotonic offsets, exact 64-bit integer ID preservation (`> u32::MAX`), signed integer preservation, distinct source dtypes, and scalar/2-tuple/vector/symmetric-tensor component shapes.

### Geometry and Expected Bounds

- **Points:** `NumberOfPoints="6"`, `Points` array stored as `Float64`, `NumberOfComponents="3"` (18 values). All 6 points are finite and referenced by at least one cell.
- **Expected axis-aligned bounds:**
  - `x`: `[0.0, 3.0]`
  - `y`: `[0.0, 1.0]`
  - `z`: `[0.0, 1.5]`

| Point ID | Coordinates `(x, y, z)` | `pressure` (`Float64`) | `velocity` (`Float32[3]`) | `node_id` (`UInt64`) | `boundary_tag` (`UInt16`) |
| ---: | --- | ---: | --- | ---: | ---: |
| 0 | `(0.0, 0.0, 0.0)` | `100.0` | `(1.0, 0.0, 0.0)` | `5000000001` | `1` |
| 1 | `(2.0, 0.0, 0.0)` | `102.0` | `(1.5, 0.25, 0.0)` | `5000000002` | `2` |
| 2 | `(2.0, 1.0, 0.0)` | `103.0` | `(1.5, 0.5, 0.0)` | `5000000003` | `2` |
| 3 | `(0.0, 1.0, 0.0)` | `101.0` | `(1.0, 0.25, 0.0)` | `5000000004` | `1` |
| 4 | `(0.0, 0.0, 1.5)` | `98.5` | `(0.5, 0.0, -0.5)` | `5000000005` | `3` |
| 5 | `(3.0, 0.5, 0.0)` | `104.5` | `(2.0, 0.5, 0.0)` | `5000000006` | `2` |

### Exact Topology

- **Cells:** `NumberOfCells="3"`
- **`connectivity` (`Int64`, length 11):** `[0, 1, 2, 3, 1, 5, 2, 0, 1, 3, 4]`
- **`offsets` (`Int64`, length 3):** `[4, 7, 11]` (strictly monotonic, final offset equals connectivity length `11`)
- **`types` (`UInt8`, length 3):** `[9, 5, 10]`

| Cell ID | VTK cell type | Type ID | Connectivity slice | End offset | Orientation and exact measure |
| ---: | --- | ---: | --- | ---: | --- |
| 0 | `VTK_QUAD` | `9` | `[0, 1, 2, 3]` | `4` | Planar `z = 0`, `+z` normal, exact area `2.0` |
| 1 | `VTK_TRIANGLE` | `5` | `[1, 5, 2]` | `7` | Planar `z = 0`, `+z` normal, exact area `0.5` |
| 2 | `VTK_TETRA` | `10` | `[0, 1, 3, 4]` | `11` | Positive orientation (`((p1-p0) x (p3-p0)) . (p4-p0) = +3.0`), exact volume `0.5` |

### Field Dtype, Association and Cardinality

| Field name | Association | Source VTK dtype | Components | Tuples | Total values | Shape / semantic role | Exact range or values |
| --- | --- | --- | ---: | ---: | ---: | --- | --- |
| `pressure` | `Point` | `Float64` | `1` | `6` | `6` | Scalar point pressure | min `98.5`, max `104.5`, mean `101.5` (`[100.0, 102.0, 103.0, 101.0, 98.5, 104.5]`) |
| `velocity` | `Point` | `Float32` | `3` | `6` | `18` | 3-component vector `(vx, vy, vz)` | `vx in [0.5, 2.0]`, `vy in [0.0, 0.5]`, `vz in [-0.5, 0.0]` |
| `node_id` | `Point` | `UInt64` | `1` | `6` | `6` | 64-bit global point IDs (`> u32::MAX`, `< 2^53`) | `[5000000001..=5000000006]` |
| `boundary_tag` | `Point` | `UInt16` | `1` | `6` | `6` | Categorical unsigned boundary ID | `[1, 2, 2, 1, 3, 2]` |
| `material_id` | `Cell` | `Int32` | `1` | `3` | `3` | Categorical signed cell material ID | `[10, 20, 30]` |
| `region_flag` | `Cell` | `UInt8` | `1` | `3` | `3` | Unsigned per-cell region/flag byte | `[0, 1, 2]` |
| `heat_flux` | `Cell` | `Int16` | `2` | `3` | `6` | 2-component signed tuple (includes negatives) | `(-12, 34)`, `(0, -7)`, `(125, -250)` |
| `stress_sym` | `Cell` | `Float64` | `6` | `3` | `18` | 6-component symmetric tensor `[xx, yy, zz, xy, yz, xz]` | Cell 0: `(10.0, 20.0, 30.0, 1.5, -2.5, 0.5)`; Cell 1: `(12.5, 18.0, 24.0, -0.5, 1.25, 0.0)`; Cell 2: `(8.0, 16.0, 32.0, 0.25, 0.75, -1.5)` |

---

## `F-CUBE` — Analytic Unit Cube (`fixtures/phase-02/f-cube.vtu`)

`F-CUBE` provides an analytic single-cell unit hexahedron on `[0, 1]^3` with an exact linear point pressure field, an exact analytic pressure gradient vector, an exact cell-average pressure value, and association-scoped field naming (`pressure` exists in both `PointData` and `CellData`).

### Geometry, Expected Bounds, Area and Volume

- **Points:** `NumberOfPoints="8"`, `Points` array stored as `Float64`, `NumberOfComponents="3"` (24 values).
- **Expected axis-aligned bounds:**
  - `x`: `[0.0, 1.0]`
  - `y`: `[0.0, 1.0]`
  - `z`: `[0.0, 1.0]`
- **Centroid:** `(0.5, 0.5, 0.5)`
- **Exact volume:** `V = 1.0` (unit Jacobian determinant `+1.0`, positive VTK hexahedron orientation)
- **Exact surface area:** `A = 6.0` (6 unit-square faces of exact area `1.0` each)
- **Axis-aligned mid-plane cross-sections (`x = 0.5`, `y = 0.5`, `z = 0.5`):** unit square with exact area `1.0` and exact perimeter `4.0`

### Exact Topology

- **Cells:** `NumberOfCells="1"`
- **`connectivity` (`Int64`, length 8):** `[0, 1, 2, 3, 4, 5, 6, 7]`
- **`offsets` (`Int64`, length 1):** `[8]`
- **`types` (`UInt8`, length 1):** `[12]` (`VTK_HEXAHEDRON`)
- **Outward-oriented boundary faces (right-hand rule):**
  - `z = 0`: `(0, 3, 2, 1)`, outward normal `(0, 0, -1)`
  - `z = 1`: `(4, 5, 6, 7)`, outward normal `(0, 0, +1)`
  - `y = 0`: `(0, 1, 5, 4)`, outward normal `(0, -1, 0)`
  - `y = 1`: `(3, 7, 6, 2)`, outward normal `(0, +1, 0)`
  - `x = 0`: `(0, 4, 7, 3)`, outward normal `(-1, 0, 0)`
  - `x = 1`: `(1, 2, 6, 5)`, outward normal `(+1, 0, 0)`

### Exact Pressure Values and Analytic Reference Terms

The point pressure field is the linear function:

```text
p(x, y, z) = 100.0 + 10.0*x + 20.0*y + 40.0*z
```

| Point ID | Coordinates `(x, y, z)` | `pressure` (`Float64`) | `grad_pressure` (`Float32[3]`) | `vertex_index` (`Int8`) |
| ---: | --- | ---: | --- | ---: |
| 0 | `(0.0, 0.0, 0.0)` | `100.0` | `(10.0, 20.0, 40.0)` | `0` |
| 1 | `(1.0, 0.0, 0.0)` | `110.0` | `(10.0, 20.0, 40.0)` | `1` |
| 2 | `(1.0, 1.0, 0.0)` | `130.0` | `(10.0, 20.0, 40.0)` | `2` |
| 3 | `(0.0, 1.0, 0.0)` | `120.0` | `(10.0, 20.0, 40.0)` | `3` |
| 4 | `(0.0, 0.0, 1.0)` | `140.0` | `(10.0, 20.0, 40.0)` | `4` |
| 5 | `(1.0, 0.0, 1.0)` | `150.0` | `(10.0, 20.0, 40.0)` | `5` |
| 6 | `(1.0, 1.0, 1.0)` | `170.0` | `(10.0, 20.0, 40.0)` | `6` |
| 7 | `(0.0, 1.0, 1.0)` | `160.0` | `(10.0, 20.0, 40.0)` | `7` |

- **Point pressure extrema:** `p_min = 100.0` at `(0, 0, 0)`, `p_max = 170.0` at `(1, 1, 1)`.
- **Constant analytic gradient:** `grad(p) = (10.0, 20.0, 40.0)` (distinct non-zero components on all three axes to catch axis permutations or sign errors).
- **Exact volume integral:** `integral_[0,1]^3 p(x, y, z) dV = 100.0 + 5.0 + 10.0 + 20.0 = 135.0`.
- **Cell pressure (`CellData` `pressure`, 1 tuple):** `135.0`, matching the exact volume average `integral(p dV) / V`, the centroid probe value `p(0.5, 0.5, 0.5)`, and the arithmetic mean of all 8 vertex pressures (`1080.0 / 8 = 135.0`).
- **Mid-plane slice pressure reference:**
  - `z = 0.5`: `p(x, y, 0.5) = 120.0 + 10.0*x + 20.0*y`, range `[120.0, 150.0]`, area `1.0`, area integral `135.0`.
  - `x = 0.5`: `p(0.5, y, z) = 105.0 + 20.0*y + 40.0*z`, range `[105.0, 165.0]`, area `1.0`, area integral `135.0`.
  - `y = 0.5`: `p(x, 0.5, z) = 110.0 + 10.0*x + 40.0*z`, range `[110.0, 160.0]`, area `1.0`, area integral `135.0`.
- **Contour reference:** the isosurface `p = 135.0` is a planar polygon passing through centroid `(0.5, 0.5, 0.5)` with normal parallel to `(10.0, 20.0, 40.0)`.
- **Comparison policy:** exact equality for discrete counts, topology, cell types, dtypes, associations, and integer fields; float64 analytic scalar/measure/gradient checks within `rtol = 1e-12`, `atol = 1e-12` (tighter than the general `1e-10` guideline in the [numerical contract](../science/numerics.md) because all inputs are exact binary floats).

### Field Dtype, Association and Cardinality

| Field name | Association | Source VTK dtype | Components | Tuples | Total values | Shape / semantic role | Exact range or values |
| --- | --- | --- | ---: | ---: | ---: | --- | --- |
| `pressure` | `Point` | `Float64` | `1` | `8` | `8` | Analytic linear point pressure | `[100.0, 110.0, 130.0, 120.0, 140.0, 150.0, 170.0, 160.0]` |
| `grad_pressure` | `Point` | `Float32` | `3` | `8` | `24` | Constant analytic gradient vector | `(10.0, 20.0, 40.0)` at all 8 points |
| `vertex_index` | `Point` | `Int8` | `1` | `8` | `8` | Signed 8-bit vertex ordinal | `[0, 1, 2, 3, 4, 5, 6, 7]` |
| `pressure` | `Cell` | `Float64` | `1` | `1` | `1` | Exact volume-averaged cell pressure | `[135.0]` |
| `cell_id` | `Cell` | `Int64` | `1` | `1` | `1` | Signed 64-bit cell identifier | `[1]` |
| `zone_id` | `Cell` | `UInt32` | `1` | `1` | `1` | Unsigned 32-bit zone identifier | `[100]` |

---

## Unsupported Variants and Explicit Rejection Matrix

In accordance with [Format coverage](formats.md) and the [threat model](../security/threat-model.md), the Phase 02 serial ASCII `.vtu` slice covers **only** uncompressed, single-piece, inline ASCII `VTKFile type="UnstructuredGrid"` inputs with numeric `PointData`/`CellData` arrays and core linear cell types. Readers must classify out-of-scope inputs explicitly rather than silently dropping data or misreporting them:

| Variant or input class | Required classification | Reason / Phase boundary |
| --- | --- | --- |
| `format="binary"` (inline Base64) or `format="appended"` (`<AppendedData>`) | `UnsupportedVariant` | Deferred until binary/appended decoding and bounded allocation checks land |
| Compressed payloads (`compressor="vtkZLibDataCompressor"`, `vtkLZ4DataCompressor`, `vtkLZMADataCompressor`) | `UnsupportedVariant` | Requires bounded decompression guards against zip bombs |
| Other VTK XML dataset types (`PolyData` `.vtp`, `ImageData` `.vti`, `RectilinearGrid` `.vtr`, `StructuredGrid` `.vts`) | `UnsupportedVariant` | Outside this single-piece `UnstructuredGrid` slice |
| Collections and parallel layouts (`.pvtu`, `.vtm`, `.vtpc`, `.pvd`, multi-`<Piece>` files) | `UnsupportedVariant` | Multi-block / partitioned / temporal discovery belongs to Phases 03–05 |
| Non-numeric or unmapped array types (`String`, `Bit`, `IdType` if unmapped) or unsupported `<FieldData>` | `UnsupportedVariant` | `isogaze-core` currently models the 10 fixed-width numeric `VtkDtype` buffers on `Point`/`Cell` associations |
| Higher-order, polyhedral, or non-core cell types (e.g., `VTK_POLYHEDRON = 42` with `faces`/`faceoffsets`, `VTK_QUADRATIC_TETRA = 24`, `VTK_QUADRATIC_HEXAHEDRON = 25`) | `UnsupportedVariant` | Must reject explicitly rather than skipping cells and distorting geometry or integrals |
| Big-endian binary payloads or unsupported `VTKFile` schema versions | `UnsupportedVariant` | Must not silently reinterpret byte order or unknown schemas |
| XML DTD / external entity declarations (`<!DOCTYPE>`, `ENTITY`, `SYSTEM`/`PUBLIC`) | `MalformedInput` / security rejection | Forbidden by the [threat model](../security/threat-model.md) |
| Non-finite point coordinates (`NaN`, `Inf`), non-monotonic or truncated `offsets`, out-of-bounds `connectivity` indices | `MalformedInput` / `DataError` | Rejected by `isogaze-core` `Dataset::from_schema` invariants |
| Cardinality mismatch (`values != tuples * components`), `NumberOfComponents="0"`, empty field name, or duplicate field name within the same association | `MalformedInput` / `DataError` | Rejected before execution |

---

## Reproducible Verification and Planned CLI Commands

### Fixture Verification Commands (Available Now)

Run XML well-formedness and checksum checks directly from the repository root:

```sh
xmllint --noout fixtures/phase-02/f-mesh.vtu fixtures/phase-02/f-cube.vtu
shasum -a 256 fixtures/phase-02/f-mesh.vtu fixtures/phase-02/f-cube.vtu
```

Run the current workspace smoke command (uses the in-memory demo dataset; `validate` currently returns a placeholder error until the VTK XML reader lands):

```sh
cargo run --locked -p isogaze-cli -- demo
```

### Planned Phase 02 CLI Commands

As the Phase 02 VTK XML reader, headless recipe runner, and analytic validators land (see [Phase 02 plan](../../plans/02-core.md) and [CLI and exports](../projects/automation-and-export.md)), these commands are planned to reproduce fixture validation and analytic checks deterministically:

```sh
# 1. Validate canonical schema, topology, bounds, and source-dtype preservation
cargo run --locked -p isogaze-cli -- validate fixtures/phase-02/f-mesh.vtu
cargo run --locked -p isogaze-cli -- validate fixtures/phase-02/f-cube.vtu

# 2. Inspect catalog metadata (bounds, topology counts, field dtypes/associations/cardinality) without decoding unselected payloads
cargo run --locked -p isogaze-cli -- inspect --json fixtures/phase-02/f-mesh.vtu
cargo run --locked -p isogaze-cli -- inspect --json fixtures/phase-02/f-cube.vtu

# 3. Planned headless Phase 02 analytic verification on F-CUBE (surface area, volume, slice/contour/threshold/probe, pressure checks)
cargo run --locked -p isogaze-cli -- execute --fixture f-cube --input fixtures/phase-02/f-cube.vtu --report-json target/phase-02-fcube-report.json
```

JSON outputs must write machine-readable reports to stdout with zero human progress text, send diagnostics to stderr, and use distinct exit categories for valid input, malformed input, and unsupported variants.
