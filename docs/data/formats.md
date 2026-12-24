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
| Exodus II / IOSS | Common FEA reader with vetted adapter; time, sets, variables, mesh and associations validated. | Expanded/native reader and writer. |
| XDMF/HDF5 / CGNS / EnSight Gold | Adapter only for prioritized pilot cases; explicit unsupported status elsewhere. | Selective/lazy reads, HDF layouts and zones, supported writers and wider versions. |
| NetCDF/CF / ADIOS2 BP / Zarr / AMReX / FLASH / Tecplot | Outside initial release. | P1 prioritized readers, P2 wider validated coverage and writers where appropriate. |
| TIFF stacks / NRRD / NIfTI / DICOM / SEG-Y / LAS / LAZ / PDB | Outside initial release. | P1 selected non-clinical research formats, P2 validated volume, earth science and molecular packs. |

For each promised writer test reimport into Isogaze and an independent compatible reader. For time formats test physical times, missing references, shared topology and field absence. A format with unsupported variants can still be offered with an exact capability list. Never infer support for an entire family from one fixture. See the committed [Phase 02 static fixtures](phase-02-fixtures.md), [Phase 02 time series](phase-02-time-series.md), and [Phase 03 OpenFOAM-derived VTK fixture](phase-03-openfoam-vtk.md) for current verified subsets and explicit rejections.

## Formats available in this build

Run `isogaze formats` for the registry used by the CLI and desktop open dialog.
Use `isogaze convert INPUT OUTPUT` to write a dataset by file extension.

| Extensions | Verified subset | Writer |
| --- | --- | --- |
| .vtu | Serial ASCII, binary and appended unstructured linear and quadratic cells | ASCII VTU with typed point and cell fields and original connectivity |
| .vtk | Legacy polygonal and unstructured grids in ASCII or big-endian binary, including quadratic unstructured cells | |
| .frd | ASCII and little-endian binary CalculiX meshes with linear and quadratic elements and nodal results | |
| .vtp | Points, lines, triangles and quads | ASCII VTP with typed point and cell fields |
| .vti, .vtr, .vts | Image, rectilinear and structured grids decoded to explicit linear cells | |
| .pvtu, .pvtp, .pvti, .pvtr, .pvts | Relative single-piece serial leaves with matching field schemas and explicit ghost ownership | |
| .pvd, .vtm | Relative VTU time frames and multiblock leaves | |
| .foam, .vtkhdf, .e, .exo, .ex2 | VTK adapter subsets in [the adapter evidence](phase-04-vtk-adapter.md) | |
| .case | EnSight Gold ASCII single static geometry part | |
| .cgns | CGNS HDF5 static tetrahedral zone | |
| .cas | Fluent ASCII case with a linear tetrahedral volume and triangular wall zone | |
| .tec | Tecplot ASCII FEPOINT triangle zone with point data | |
| .p3d | PLOT3D ASCII single-block XYZ geometry | |
| .xdmf, .xmf | XDMF 2 inline XML triangle | |
| .nc | Classic NetCDF coordinate grid and scalar variable using VTK's coordinate interpretation | |
| .png, .jpg, .bmp, .tiff, .ppm, .tga | Static 2D raster point samples via VTK, decoded as pixel quads | |
| .mha, .nii, .nrrd, .mrc | Static 3D raster point samples via VTK, decoded as hexahedra | |
| .byu, .facet, .mni | Static triangle surfaces via VTK | |
| .xyz | ASCII XYZ point vertices via VTK | |
| .ucd | AVS UCD ASCII triangle via VTK | |
| .geojson | Planar polygon geometry via VTK. Generated string feature IDs are discarded. | |
| .gltf | Static embedded triangle geometry with identity transforms via VTK. Material metadata is excluded from the dataset. | |
| .vtpd, .vtpc | VTK XML partition dataset and collection via VTK, selecting a static leaf | |
| .json | Isogaze project and solver result open | |
| .stl | ASCII single solid and little-endian binary triangles | ASCII triangles |
| .obj | XYZ vertices, triangles, quads, polylines and point cells. Texture coordinates, normals, groups and materials are discarded. External material files are never opened. | |
| .ply | ASCII and binary 1.0 XYZ vertices with optional triangle or quad faces | ASCII geometry |
| .off | Plain ASCII XYZ geometry with triangle or quad faces | |
| .csv, .tsv | Unquoted numeric columns with case-insensitive X, Y and Z headers. Other columns become scalar point fields. | CSV XYZ coordinates |
| .msh | Gmsh ASCII 2.2 and 4.1 explicit linear and quadratic elements. Reads scalar, vector and tensor node and element fields from the first stored result step. | |
| .inp | Flat Abaqus or CalculiX meshes with explicit nodes and supported linear and quadratic elements. Solver definitions and sets are discarded. A node without a Z value lies at Z = 0. A node section with `INPUT` or `SYSTEM` is refused. | |

Text files can start with a UTF-8 byte order mark.

Project, desktop and command-line opens of binary VTU or binary legacy VTK
size the arrays from file lengths and headers before reserving memory.
They read the payload in chunks and report progress as arrays are decoded.
The memory budget accounts for the peak during reading and retains the
dataset reservation afterward. A refusal reports the required and available
memory. Set `ISOGAZE_MEMORY_BUDGET_BYTES` to override the detected budget.
The desktop checks current system memory when admitting a new read. After
a refusal, close other apps and use **Try again** to reopen the same source
without restarting Isogaze. Environment overrides remain fixed.
`isogaze picture`, `isogaze movie` and pictures from Python reserve the memory
of the picture before they build it. A model that is too large is refused with
the exit code for a refusal, and nothing is written.
Binary legacy VTK includes big-endian unstructured grids and polygonal
datasets from versions 4.2 and 5.1.

Native VTK XML accepts inline ASCII, inline base64, appended base64 and
appended raw arrays with 32-bit or 64-bit headers in either byte order.
VTK 9.7.2 generated the compatibility fixtures. Isogaze decodes zlib
and LZ4 compression. In the streaming reader, each expanded block is
limited to 4 MiB and must match the declared length. Triangle strips and
nonempty dataset field metadata are outside the supported subset.
A parallel manifest can
reference up to 128 distinct leaves inside its directory. It shares a 16 MiB
input budget and a 24 MiB decoded leaf budget across the collection. A positive
`GhostLevel` requires a per-leaf scalar byte `vtkGhostType` cell array.
Cells with the VTK `DUPLICATECELL` bit are removed, along with points used
only by those cells. Other ghost cell bits and multiple serial pieces are
unsupported. The reader reconciles shared points when the leaves supply
global point IDs, including declarations in `PPointData GlobalIds`. Without
IDs, point identities remain local to each piece.

CalculiX FRD files are read in two passes. The first checks records and
sizes the mesh and its result steps for the memory budget. The second
loads ASCII or binary records in chunks, with progress and cancellation in
both passes. Result steps share geometry and their field arrays stay in
memory for time selection. Files above 4 GiB are refused.

Binary STL and the supported binary PLY geometry subset also stream under
the memory budget. STL checks the facet count against the file length. PLY
checks the vertex widths and face counts before allocating arrays. Both
readers report progress and accept cancellation. Files above 4 GiB are
refused.

The bounded in-memory mesh reader, including buffers received from plugins
and partitions, retains the 16 MiB input limit, 500,000-point limit and
2,000,000-index limit. Gmsh 2.2 and 4.1, ASCII STL and PLY, and the other
mesh readers that do not stream use those limits. Point tables allow up to 64 columns and
2,000,000 numeric values. STL retains three points per facet. Surface writers
discard scientific arrays, and the CSV writer discards fields and topology.
The native VTU writer streams ASCII output. The imported source fingerprint
for binary VTU, legacy VTK, FRD, STL and PLY reads the file in chunks up to the 4 GiB
project input limit.

The additional VTK adapter entries require filesystem confinement. The
adapter assigns numeric labels to nonempty leaves and defaults to leaf 0.
Use `isogaze inspect FILE` to list the labels, then
`isogaze validate FILE --block LABEL` to select a different leaf. The
generated compatibility fixtures exercise static reads. The worker decodes
the full dataset before projecting arrays or selecting a leaf. Its
normalized VTU output is limited to 128 MiB by default.

### Quadratic element compatibility

VTU preserves VTK cell types 21–29 and their typed fields. The same cells
open from legacy VTK 4.2 and 5.1. Gmsh 2.2 and 4.1 import their matching
explicit second-order elements, including the 9-node quadrilateral and
27-node hexahedron. INP imports C3D10, C3D15, C3D20, S6, S8, CPS6, CPS8,
CPE6, CPE8, T3D3 and the supported formulation variants, including C3D20R,
S8R, CPS8R and CPE8R. FRD imports the quadratic beam, triangle and
quadrilateral and the 10-, 15- and 20-node volume cells. The Exodus adapter
preserves quadratic tetrahedra, wedges and hexahedra and loads their nodal
and elemental results. Exodus QA and information records are omitted.

CalculiX lists the middle node of a T3D3 second in an INP file, and last in
an FRD file. Isogaze puts it last in both cases. Beam elements (B31, B32 and
their variants) are not read from INP. Their results are read from FRD.

Use VTU to export the original curved elements with their fields. VTP, STL
and PLY require linear cells where their formats cannot represent the
curved geometry. CSV exports coordinates.

The [VTK comparison tool](../../tools/compare_with_vtk.py) exercises points,
connectivity and fields for straight and curved elements at scales
of 10⁻⁶, 1 and 10³. The [Gmsh fixtures](../../fixtures/quadratic) were
generated by Gmsh 4.15.0. The
[CalculiX fixtures](../../fixtures/frd/quadratic) cover curved static
results in ASCII and binary and three modes from CalculiX 2.23. The
[line fixtures](../../fixtures/frd/lines) cover T3D3, B32 and B32R from the
same version, in ASCII and binary.

### CalculiX FRD result steps

FRD files can contain short or long ASCII records and little-endian binary
records. Geometry is shared across steps. The reader exposes nodal result
names from CalculiX, including `DISP`, `STRESS`, `TOSTRAIN` or `MESTRAIN`,
`NDTEMP` and `FORC`. It computes `DISP magnitude`, `FORC magnitude` and
`STRESS von Mises` as separate scalar fields. Missing nodal samples are NaN.
Modal results open as one frame for each mode. Other `1P`
header records are skipped.
CalculiX reports total nodal forces
in `FORC`; the values at constrained degrees of freedom give reactions when
no prescribed load also acts there.

The desktop exposes solver result times in its timeline. `isogaze inspect`
lists steps, increments, times and fields. `isogaze validate FILE --time T`
selects an exact stored time. Python accepts the zero-based `frame` option.
The default frame is the first saved result.

The two fixtures in `fixtures/frd` were generated offline with CalculiX 2.23.
The input uses an elastic tetrahedron and two known loads and temperatures.
For the binary fixture, replace `NODE FILE` with `NODE OUTPUT` and `EL FILE`
with `ELEMENT OUTPUT` in the input before invoking CalculiX.

The registry contains 22 native dataset families and 29 adapter-backed
families, counting format aliases and variants under their reader.
Isogaze project and result JSON is a separate entry.

### Quadratic cells

Cells with curved edges, VTK types 21 to 29, keep all their nodes when a file
is read. See [Cells with curved edges](../science/curved-cells.md).
