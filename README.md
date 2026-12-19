# Isogaze

Isogaze is a planned Rust-native scientific visualization and post-processing workbench. Its first release targets time-dependent and partitioned CFD and FEA data on a workstation.

- [Start with the specification map](docs/README.md)
- [Read the proposed master specification](ParaView-Alternative-Master-Spec.md)
- [Follow the phased build plan](plans/README.md)
- [Review requirements and acceptance coverage](docs/quality/traceability.md)
- [Run or extend CI](docs/delivery/ci.md)

The repository contains product specifications and development infrastructure. Product capabilities and performance targets are pending implementation and validation.

## Headless Rust slice

The initial Phase 02 workspace reads serial, uncompressed ASCII VTK XML UnstructuredGrid files (`.vtu`). It preserves the listed scalar dtypes, point/cell associations, component counts, topology and reports unsupported variants explicitly.

```sh
cargo run --locked -p isogaze -- demo
cargo run --locked -p isogaze -- inspect fixtures/phase-02/f-mesh.vtu
cargo run --locked -p isogaze -- validate fixtures/phase-02/f-mesh.vtu
cargo run --locked -p isogaze -- validate fixtures/phase-02/f-cube.vtu
cargo run --locked -p isogaze -- recipe fixtures/phase-02/f-cube.vtu
cargo run --locked -p isogaze -- history fixtures/phase-02/time-series/f-time.pvd
cargo test --workspace --locked
```

The reader and fixture specification are linked from [data contracts](docs/README.md). The recipe runs surface, slice, contour, cell threshold and point probe for the single canonical axis-aligned analytic hexahedron. The history command samples center pressure at each physical time listed in a supported PVD series. Binary/appended/compressed payloads, multiple pieces, other VTK dataset types and general-mesh operators remain out of scope for this first slice.

## Desktop developer preview

Run from the repository root:

```sh
cargo run --locked -p isogaze-desktop
cargo run --locked -p isogaze-desktop -- --smoke
```

Open the bundled channel PVD to exercise file loading, catalog selection, physical time, slice, pressure history, and exact export. The smoke command needs an active graphical session and a working graphics backend. See the [channel fixture and exact references](docs/data/phase-03-openfoam-vtk.md) and the [preview plan](plans/03-preview.md).
