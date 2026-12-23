# Experimental isolated VTK worker

`tools/vtk-adapter/worker.py` accepts one JSON request on standard input and writes a JSON status to standard output. The request specifies `format` (`openfoam`, `openfoam_decomposed`, `vtkhdf`, or `exodus`), `source`, a new `output` path, optional physical `time`, optional `point_arrays` and `cell_arrays`, and `block` (required for Exodus), and optional Exodus `object_kind` (`element_block`, `node_set`, or `side_set`). On success, the worker writes one ASCII VTU file and reports the VTK version, available arrays, times, counts and supported Exodus field metadata. The process requires Python and VTK; it was exercised with VTK 9.7.2 on macOS arm64. `python3 tools/vtk-adapter/test_worker.py` checks the fixtures when VTK is installed; `ISOGAZE_VTK_PYTHON=python3 cargo test -p isogaze-core --test phase04_adapter_supervisor` exercises the real supervised path. The output can be decoded by the existing serial VTU reader, which still rejects unsupported cell types and encodings.

The verified fixtures cover one ASCII reconstructed OpenFOAM hexahedron and boundary patch at two physical times, including gzip-compressed points and field files and an OpenFOAM 5.x binary mesh and nonuniform field, two static ASCII processor directories each containing one disconnected hexahedron, static unstructured and image VTKHDF hexahedra and a six-quad polygonal surface, and a static and a two-time Exodus element block, plus a static node set and side set. The OpenFOAM processor case is merged by VTK and does not retain processor identity. The VTKHDF and Exodus files were generated from the Phase 02 cube by `tools/vtk-adapter/generate_fixtures.py`; the Exodus writer embeds a creation timestamp. Tests verify bounds, counts, cell type, pressure 135 and field selection. Exodus element block ID and title metadata are returned separately; other field data is rejected. The worker selects Exodus element blocks, node sets, side sets and point/cell variables, and one OpenFOAM internal mesh or reconstructed boundary patch. VTKHDF static unstructured grids, images and polygonal surfaces are accepted; images and polygonal surfaces are converted to unstructured grids, losing the implicit structured representation. VTK is asked to restrict selected fields, but whether source I/O is pushed down and how many bytes it reads have not been measured.

`adapter::read_adapter` invokes the worker through the resource supervisor with a configured interpreter, worker path, private temporary root, output limit, and memory reservation. It applies a Unix per-file limit and checks source generation before and after decoding. It removes the staging directory and releases the worker reservation before returning. The product reserves decoded data separately for as long as it uses it. Set `ISOGAZE_VTK_WORKER` to an explicit worker path when the script is outside the executable's installation tree.

The supervisor samples the worker process group's footprint, records the peak, and kills the group when it observes usage above the reservation. This path was exercised on macOS and in a Linux arm64 container. Platforms without a sampler refuse the request. The memory limit is sampled and applies to the worker group. It covers neither the in-process VTU decoder nor processes outside the group. Cancellation covers worker execution and the boundaries of VTU decoding. The worker stages a full ASCII VTU, which requires space for the intermediate file and memory for decoding. [Resource evidence](../runtime/phase-04-resource-evidence.md)

Release verification still needs real OpenFOAM processor interfaces, multiple regions, moving meshes, additional binary variants, per-processor selection, additional temporal and structured VTKHDF variants, Exodus side ordinals and set variables, full type preservation, and broader producer and version compatibility. For a generated two-time VTKHDF composite, selection uses the VTK reader step index. The test verifies the second value, and the worker checks payload time metadata when present. Backend error reporting and malformed input classification also need further verification.

Exodus set selections return VTK implicit node IDs, and side selections also return implicit element IDs, in the JSON metadata. Side ordinals, global ID maps and distribution factors are not preserved by this path. The synthetic set fixture follows the [Exodus netCDF set layout](https://polyxios.org/stable/formats/exodus.html) and requires SciPy only when regenerating fixtures.

The binary OpenFOAM fixture was produced from the ASCII cube with `foamFormatConvert` in `microfluidica/openfoam:5` (OpenFOAM 5.x build 68e8507efb72, Linux amd64, little endian, 32-bit labels and 64-bit scalars). The `1/p` nonuniform field contains a binary scalar payload.

The normal CLI `inspect` and `validate` commands and desktop open workflow route `.foam`, `.vtkhdf`, and Exodus files through the adapter, in addition to native VTK formats. Adapter access requires an available Python interpreter with VTK; the resulting supported dataset is converted to VTU and remains subject to the native reader's cell-type restrictions.

On VTK 9.7.2, disabling an OpenFOAM cell array does not prevent the reader from opening and reading its field payload. For static meshes, the worker can create a temporary symlink view of the selected times and explicitly requested point and cell fields before invoking VTK. If either array selection is unspecified, fields are not pruned. Cases with a time-dependent `polyMesh` use the full source timeline, and staging failures fall back to VTK's direct reader, so neither case promises excluded-field I/O elimination. Batch requests reuse a reader across times; `topology_reused` reports the static-mesh case, while `projection_pushed_down` and `selective_path` identify whether staging succeeded. Metadata indexing uses the first processor and first time for field discovery, so later-only fields and nonstandard OpenFOAM layouts are outside the verified scope.

A mesh written at an earlier, unselected OpenFOAM time can still be active at a selected time. The full timeline lets VTK resolve it. For VTKHDF image ROI requests, refresh reader metadata after choosing arrays and before setting `UPDATE_EXTENT`. VTK can reset the extent when array selection changes.

Reproducible synthetic B04 timing and I/O traces live in `docs/data/phase-04-evidence/`; the benchmark generator is `tools/phase04_openfoam_bench.py`. It compares normalized geometry and field values, checks source reads separately using the macOS interposer, and removes its dedicated temporary fixture directory on completion or failure. These synthetic measurements do not establish behavior for all OpenFOAM cases or cold-storage workloads.

The static compatibility reader also accepts `ensight`, `cgns`, `fluent`,
`tecplot`, `plot3d`, `xdmf` and `netcdf`. The normal product entry points
require ADR 0004 filesystem confinement for these readers. EnSight, Fluent and
XDMF may read companions within their source directory. The other readers get
a grant for the source file. The worker enumerates nonempty leaves after a
full VTK read and converts a selected leaf to the native VTU subset.
`test_compatibility.py` generates one example per format and exercises the
supervised CLI with VTK 9.7.2. The generated CGNS and NetCDF fixtures use the
libraries bundled in that VTK install.

## Additional VTK 9.7.2 readers

The generated fixtures in `test_additional_formats.py` exercise the confined
CLI. The raster reader converts implicit VTK pixels or voxels to explicit
quads or hexahedra and retains numeric sample arrays. Geometry and partition
collections are still subject to the native cell and array schemas. The
tests use synthetic image and geometry data with known topology.

| Format | Reader exported by the installed wheel |
| --- | --- |
| PNG | `vtkPNGReader` |
| JPEG | `vtkJPEGReader` |
| BMP | `vtkBMPReader` |
| TIFF | `vtkTIFFReader` |
| Netpbm PPM | `vtkPNMReader` |
| MetaImage | `vtkMetaImageReader` |
| NIfTI | `vtkNIFTIImageReader` |
| NRRD | `vtkNrrdReader` |
| MRC | `vtkMRCReader` |
| Targa | `vtkTGAReader` |
| BYU | `vtkBYUReader` |
| FACET | `vtkFacetReader` |
| MNI Object | `vtkMNIObjectReader` |
| XYZ points | `vtkSimplePointsReader` |
| AVS UCD | `vtkAVSucdReader` |
| GeoJSON | `vtkGeoJSONReader` |
| glTF | `vtkGLTFReader` |
| VTK XML partitioned dataset | `vtkXMLPartitionedDataSetReader` |
| VTK XML partitioned collection | `vtkXMLPartitionedDataSetCollectionReader` |

The other fixture-tested readers are `vtkOpenFOAMReader`,
`vtkPOpenFOAMReader`, `vtkHDFReader`, `vtkExodusIIReader`,
`vtkGenericEnSightReader`, `vtkCGNSReader`, `vtkFLUENTReader`,
`vtkTecplotReader`, `vtkMultiBlockPLOT3DReader`, `vtkXdmfReader` and
`vtkNetCDFCFReader`. OpenFOAM's two readers cover one file family.

To inventory the reader classes exported by the installed wheel, run
`~/.cache/isogaze-ci/vtk/bin/python -c 'import vtk; print("\n".join(n for n in dir(vtk) if n.startswith("vtk") and n.endswith("Reader")))' `.
An installed class alone does not establish that Isogaze can decode its
output or preserve its scientific semantics.
