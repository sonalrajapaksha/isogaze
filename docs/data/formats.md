# Format coverage and compatibility

[Master §4](../archive/paraview-alternative-master-spec.md) · DAT-02

All entries are targets. Before advertising a variant, record producer and format versions, encoding/compression, mesh/cell types, arrays and associations, time support, parallel layout, preserved semantics, limitations, write capability and fixtures. Publish the result for each release. Every reader must distinguish unsupported variant, malformed input and partial discovery.

| Format family | P0 contract | P1 / P2 progression |
| --- | --- | --- |
| Legacy VTK | Core mesh read/write. Validate ASCII and binary endianness and file-version layouts. | More validated cells and encodings. |
| VTK XML | Core serial surfaces, volumes and grids; parallel collections, .vtm and .pvd references; validate inline/appended and common compressed payloads. Read/write core subsets and record collection writing separately. | .vtpc and partitioned collections, expanded schemas. |
| OpenFOAM | Reconstructed and decomposed case read; selected regions, times, fields and boundary patches; validated ASCII/binary/gzip, dialects and static and moving geometry with supported topology. | More forks, polyhedra, topology changes, Lagrangian and boundary metadata; later broader parity. |
| VTKHDF | Read selected static and common temporal structured, polygonal and unstructured cases. Write a documented subset. | Extend version, partition and temporal matrix. |
| STL / OBJ / PLY | Read/write applicable surfaces or points. Report loss of scientific attributes and topology semantics. | Additional validated variants. |
| CSV / TSV / Parquet / Arrow IPC | Read/write applicable table types with documented null, dtype, units and metadata rules. | Additional schema and column variants. |
| Exodus II / IOSS | Common FEA reader with vetted adapter; time, sets, variables, mesh and associations validated. | Expanded/native reader/writer, then higher order. |
| XDMF/HDF5 / CGNS / EnSight Gold | Adapter only for prioritized pilot cases; explicit unsupported status elsewhere. | Selective/lazy reads, HDF layouts and zones, supported writers and wider versions. |
| NetCDF/CF / ADIOS2 BP / Zarr / AMReX / FLASH / Tecplot | Outside initial release. | P1 prioritized readers, P2 wider validated coverage and writers where appropriate. |
| TIFF stacks / NRRD / NIfTI / DICOM / SEG-Y / LAS / LAZ / PDB | Outside initial release. | P1 selected non-clinical research formats, P2 validated volume, earth science and molecular packs. |

For each promised writer test reimport into Isogaze and an independent compatible reader. For time formats test physical times, missing references, shared topology and field absence. A format with unsupported variants can still be offered with an exact capability list. Never infer support for an entire family from one fixture. See the committed [Phase 02 static fixtures](phase-02-fixtures.md), [Phase 02 time series](phase-02-time-series.md), and [Phase 03 OpenFOAM-derived VTK fixture](phase-03-openfoam-vtk.md) for current verified subsets and explicit rejections.
