# Scientific Visualization Workbench — Master Specification
**Version:** 1.0 (proposed) | **Research cut-off:** 19 December 2026  
**Product:** An independently designed, Rust-native alternative to ParaView for scientific post-processing  
**Audience:** Founders, engineers, technical leads and implementation agents

## 0. Executive decision

Build a scientific visualization and analysis platform that makes large simulation datasets feel interactive on an ordinary workstation, while retaining the precision, repeatability and distributed-computing capabilities that professional scientific users expect.

The initial commercial wedge is **CFD/FEA post-processing for time-dependent and partitioned simulation datasets**, especially OpenFOAM and VTK-family outputs. Expand into generalized scientific visualization, volume data, remote HPC and in-situ processing only through explicit release gates.

This is not a CAD package, physics solver or cosmetic clone. It is a new application with original interaction design, a typed dataflow runtime, bounded-memory execution and an explicit scientific accuracy contract. The program must be useful when offline and without AI.

**North-star experience:** Open a large simulation, see a labeled preview quickly, explore its blocks and time steps without freezing the UI, create reproducible slices/plots/derived fields, compare runs, produce exact exports, close the project, and resume it safely on a different machine.

**Non-negotiables:** no silent numerical degradation; no blocking the UI on I/O, compute or network; no unbounded caches; no hidden dependence on a vendor cloud; no marketing of unbenchmarked speedups; no claiming unsupported formats/functions are supported.

### Scope and priority vocabulary

- **P0 / Workstation 1.0:** polished, supported commercial desktop release for constrained CFD/FEA workflows. All P0 gates must pass before general availability.
- **P1 / Professional platform:** broader format coverage, advanced numerical analysis, production remote execution and enterprise collaboration. Required for a mature multi-domain alternative.
- **P2 / Full platform:** distributed HPC, in-situ, specialized scientific modalities, extended ecosystems. Required before claiming broad ParaView-class platform coverage.
- **Research:** experimental; never silently replace validated kernels. No promise of complete ParaView parity until a published capability-by-capability audit succeeds.
- Every requirement is a **proposed target**, not evidence that the product exists or has achieved a benchmark.

## 1. Evidence: what people complain about

### 1.1 Research method and limitations

Targeted web searches across the ParaView support forum, developer discussions, Kitware GitLab, and official documentation were conducted on 19 December 2026. The table groups representative reported problems and maintainer explanations rather than counting all tickets. It is qualitative evidence; it cannot establish prevalence, current universal behavior, market size or willingness to pay. Some historical issues have workarounds or have been addressed; reproduce them on the current stable build before positioning against them. Particular platform and driver defects are not proof of an inherently slow engine.

The feature baseline uses publicly documented ParaView 6.2.x capabilities, including its VTK-backed dataflow, batch Python, client/data/render servers, animation and Catalyst in-situ workflow. ParaView is not obsolete: it is an established, scalable tool and a demanding reference. [D01–D09]

### 1.2 Complaint-to-requirements traceability

| ID | Evidence and scope | Required product response | Acceptance tests |
|---|---|---|---|
| C01 | April 2025 report: about 1.5 GB across 160,000 blocks takes hours to load, even in a table view. Developers asked about data distribution; block count was suspected, not proven as sole cause. [R01] | Asynchronous catalog; paged block metadata; parallel bounded reads; separate metadata, decode and render timing. | B01, B02 |
| C02 | July 2024 report: selecting a roughly 70 MB / 900-block input takes ~5 s; 30k blocks can take ~1 min. Maintainer confirmed GUI scaling concerns. [R02] | Virtualized tree; lazy children; O(visible rows) UI refresh; selection independent of full mesh loading. | B02 |
| C03 | 2021 report: exceeding available memory could crash the process. A 2023 downstream-project report sought warnings. [R03, R04] | Admission control, memory estimates, bounded workers/caches, spill, explicit failure and durable recovery. | B03, B11 |
| C04 | 2019 XDMF/HDF5 report: ~20 GB peak on one workload, resolved by adjusting chunk size. [R05] | Hyperslab/chunk-aware reads; diagnostics for poor layout; no claims that all HDF5 files are intrinsically slow. | B01, B03 |
| C05 | 2021 OpenFOAM report: >200 GB decomposed case across 72 processor folders took 8–9 h to open on v5.8.1. Developer identified repeated directory/topology checks and worked on improvements. [R06] | Preselect time range, region and fields; reuse directory index; avoid scanning every topology at open; cache topology generations. | B04 |
| C06 | 2024 maintainer explanation: separate temporal-statistics and plot-over-time operations each traverse the series; a temporal cache saves repeated reads at memory cost. [R07] | Multi-sink temporal plan; shared per-step reads; online reductions and bounded prefetch; explain fallback passes. | B05 |
| C07 | 2022 report of poor animation/scrubbing on one version compared with an earlier one; caching was suggested. [R08] | Seek coalescing, latest-request-wins, frame priorities, adaptive playback and explicit full-quality export. | B06 |
| C08 | 2026 reports of severe UI latency in one NVIDIA/Qt configuration and a separate AMD transparency-related GUI hang. [R09, R10] | Render/backend capability probing, device-loss recovery, fallback modes, GPU/OS matrix and independent UI/render worker. | B07, B11 |
| C09 | 2025 disconnect report: client quit after a temporary network drop; maintainer said reconnection code was absent in that context. [R11] | Persistent session identity, reconnect/resume, local project durability, retryable control protocol. | B08 |
| C10 | 2026 development discussion describes client/server abort work and follow-on fixes; earlier 2024 report of an unresponsive connection dialog. [R12, R13] | Cancellation is mandatory and observable across I/O, filters, export and network; supervised termination for uncooperative jobs. | B09 |
| C11 | 2024 report and FAQ show how uncommitted source parameters can leave filters disabled even when an object is visible; display properties differ from computational properties. [R14, R15] | Clear preview/commit semantics, automatic cheap changes, disabled-action reasons, cost-aware expensive actions. | B10 |
| C12 | Historic state-load failures, including configuration-specific crash resolved by resetting settings, plus moved-input path problems. [R16, R17] | Transactional autosave, schema migration, relative paths, fingerprints, relinking and safe-open recovery. | B11 |
| C13 | October 2026 developer discussion: interactive local rendering in client/server mode felt slow on WAN. Separate 2025 report of setup/representation latency when scaling to thousands of processes. [R18, R19] | Camera interaction decoupled from RPC round-trips; locality-aware plans; measure control-plane scaling separately from computation. | B08, B13 |
| C14 | 2023 forum explanation of gradient conventions and a plugin post identifying volume-computation limitations on concave cells. [R20, R21] | Numerical semantics documented per operation; independent reference tests, cell/point distinction, unsupported geometry errors, precision/provenance. | B12 |

### 1.3 Opportunity ordering

The most compelling differentiator is not a prettier rendering window. It is **less waiting for the same trustworthy result** through metadata indexing, demand-driven execution, data locality, bounded memory, shared timestep evaluation and nonblocking interaction.

Start with C01–C07, C10–C12 and C14: these are measurable on a single workstation. C09/C13 become pivotal when remote execution ships. Treat accessibility and original UX as core, not an afterthought.

Competition: VisIt is a real scalable scientific alternative; PyVista offers an effective Python-centric mesh ecosystem. [D10, D11] Benchmark both where workflows overlap. Do not assume a vacant market or that Rust alone outperforms optimized C++/VTK.

## 2. Customers and workflows

| Persona | Primary job | Success metric |
|---|---|---|
| CFD engineer | Pressure/velocity contours, wall data, streamlines, section integrals, transient review, mesh motion | Time from opening a case to trustworthy analysis |
| FEA analyst | Displacement, stress/strain, beam/shell data, deformed/undeformed view, hotspots and comparisons | Correct association/units, reproducibility, export accuracy |
| Researcher | Derive fields, plot, compare experiments, automate repeated analysis, publish figures | Repeatable methods and portable projects |
| HPC researcher (P1/P2) | Explore data where it was produced; avoid huge transfers; batch across runs | Remote responsiveness, reliable sessions, bounded resources |
| Engineering manager (P1) | Share review artifacts, annotate differences, run templates | Reduced handoffs and transparent provenance |

### Required end-to-end journeys
1. Select an OpenFOAM case → choose times, arrays and regions → preview → exact section & scalar coloring → probe history and integration → export figure/CSV and reproducible project.
2. Load VTK/Exodus simulation → inspect point/cell attributes → apply displacement with original/deformed overlay → threshold stress → compare load cases → export.
3. Browse 160k-block composite → search/select lazily → isolate a subtree → calculate a field → cancel expensive operation → continue working.
4. Open time series exceeding RAM → playback adaptively → compute two statistics and a probe in one shared pass when legal → export full time series.
5. Move project and datasets → relink verified sources → restore views, pipeline and results or show exact reasons for unavailable outputs.
6. P1: Start remote worker via SSH → disconnect client → reattach to same session or restore from checkpoint → download only requested extract.
7. P2: Execute batch pipeline across partitioned distributed data and receive validated results matching serial reference within documented tolerance.

## 3. Original user experience (UX)

### UX-01 — workspace / P0
Design an original professional native interface, not a visually indistinguishable copy of any incumbent. Use a configurable docking workspace: central multi-view canvas, searchable data/catalog panel, typed DAG editor or compact execution outline, context-sensitive parameter inspector, time scrubber, task/resource drawer. Panels can detach, resize, hide and save layout. Include command palette, keyboard shortcuts, drag/drop, recent work, templates, multi-window projects, high-DPI, dark/light and system themes. Accessibility: keyboard-only critical journeys, visible focus, screen-reader semantics for controls, scalable font, contrast, color-independent selection markers. No decorative performance indicators unless values are real.

### UX-02 — progressive interaction / P0
On open, show metadata and bounds without pretending full data loaded. Show stages (indexing, reading, decode, compute, upload, render), bytes/blocks/time range, progress or an honest indeterminate state, cancel, pause where safe, estimated cost when defensible. Display last committed result while computing, visibly mark stale. Rapid pointer/time edits cancel or coalesce obsolete preview work; only current revision may publish.

### UX-03 — editing and discovery / P0
Search filter by name, synonym and intent; show applicable inputs/array types, example, documented method and cost; disabled actions explain why and offer valid conversion. Cheap view changes apply immediately. Computationally expensive changes preview with debounced small work or explicit run; clarify preview vs exact, undo/redo and current configuration. Provide duplicate/branch/rename/group/connect/disconnect/replace/reorder graph operations; validate acyclicity and port types before mutation. Multi-select, isolate, hide, lock, search and bookmarks must work at large hierarchy cardinality.

### UX-04 — analyst workflow / P0
Linked camera, clipping plane, time and selections across views; independent linking groups. Direct picking with cell/point/block IDs, fields and coordinates. Interactive plane/box/sphere/line widgets, orthographic front/top/side and perspective controls. Numeric entry, snapping, reset-to-bounds, coordinate axes, scale bar, legend editing, measurements, annotations, keyboard shortcuts and palettes designed for scientific legibility.

### UX-05 — explainability / P0
Inspector shows data kind, field association, component order, dtype, bounds, spatial frame, units (known/unknown), counts, missing/NaN/Inf values, time coordinates, topology generation, input provenance and memory footprint. Distinguish stored, computed, interpolated and approximated values. Never replace a cell value with an interpolated point value without user-visible method.

## 4. Data compatibility and canonical representation

### DAT-01 — typed intermediate data model / P0
Immutable, versioned dataset handles with schema and separate topology, geometry, attributes, partitions and time accessor. Support explicit and implicit coordinates, scalar/vector/tensor/categorical arrays, field/point/cell/face/block association and global IDs. Use structured grids (uniform/image, rectilinear, curvilinear), polydata (vertex/line/polygon), unstructured grids (tri/quad/tet/hex/wedge/pyramid; validate exact supported higher-order/polyhedral subsets), table, point cloud, tree/composite and partition collections. Preserve block hierarchy, assembly metadata, ghost cells, local/global indexing, coordinate system, time values, precision, units and read-only source metadata. AMR levels/refinement/ghost overlaps are first-class P1. Particle trajectories, graphs, molecules, geospatial coordinates and higher-order FEM semantics extend in P2.

Use structure-of-arrays buffers, typed integer/float32/float64, explicit offsets plus connectivity, validity masks and ownership/version semantics. Use Arrow for table/attribute interoperability when appropriate; avoid forcing all mesh types into Arrow tables. 64-bit sizes/offsets with checked arithmetic; partition GPU buffers to device limits. Do not silently downcast data or truncate IDs; render camera-relative float32 coordinates if needed but scientific computation remains precision-configurable.

### DAT-02 — file format support matrix

A format is supported only when reader variants, writer variants (if promised), preserved metadata and limitations are documented and tested. Every unsupported feature must produce an actionable error rather than silently flattening data.

| Family / format | P0 | P1 | P2 |
|---|---|---|---|
| Legacy VTK (.vtk) | read/write core meshes, ASCII/binary endian variants | additional valid cell types | incremental extensions |
| VTK XML (.vtu/.vtp/.vti/.vtr/.vts, parallel .pvtu etc., .vtm/.pvd) | read/write core; collections, inline/appended binary, common compression, relative paths | partitioned .vtpc and collections, broader schemas | all validated variants |
| OpenFOAM (.foam, case directory) | read reconstructed and decomposed common ASCII/binary/gzip variants, selected regions/times/fields, boundary patches, static/moving meshes; explicit dialect support | broader forks, polyhedral and topology-changing cases, lagrangian fields, specialized boundary metadata | broader parity |
| VTKHDF | read validated static/common temporal structured/poly/unstructured variants; write documented subset | wider version/partition/temporal support | broaden per published schema |
| STL, OBJ, PLY, CSV/TSV, Parquet, Arrow IPC | read/write applicable surfaces, clouds and tables, not full simulation semantics in exchange formats | additional variants | — |
| Exodus II / IOSS | common mesh/field reader through vetted adapter; validated sets/variables and time | native/expanded support and writer | additional high-order |
| XDMF/HDF5, CGNS, EnSight Gold | adapter coverage for prioritized pilot cases, otherwise explicit unsupported status | lazy read, selective fields, HDF layouts and zones; supported writers specified | additional versions |
| NetCDF/CF, ADIOS2/BP, Zarr, AMReX/AMR/FLASH, Tecplot | — | priority readers based on pilot demand and licenses | broad coverage / appropriate writers |
| TIFF image stacks, NRRD, NIfTI, DICOM, SEG-Y, LAS/LAZ, PDB | — | selected non-clinical research formats | volume, earth science and molecular domain packs |

No claim of clinical diagnostic qualification. Professional release covers the tested P0 variants, not every file ever emitted by each solver. Format fixtures must include real producer versions and synthetic corruptions. Optional restricted/proprietary SDKs require separate license review.

### DAT-03 — import and indexing / P0
File discovery without eagerly decoding arrays: sniff format safely, show reader choices, dataset catalog, select time interval/stride/fields/blocks/ROI before load. Group files by verified time metadata or explicit pattern mapping, never guess physical time from filename without confirmation. Index source version by canonical path, stat/ETag and content identity where appropriate; incremental refresh with generation invalidation. Cache manifest per dataset, store original immutable references; filesystem watcher detects changes, supports stable-file/live mode. Recursion cycle and path traversal protections, bounded parse/decompression, malformed input diagnostics and per-file error reports. Read local/network filesystem and optional S3-compatible range reads P1; remote files stay near compute.

### DAT-04 — memory and chunked access / P0
Memory mapping only for compatible local contiguous storage; compressed or chunked HDF/VTK data require selective decode. Implement range/chunk iterators, array projection, region filtering, reusable topology, CPU/GPU staging limits, pinning rules and cache eviction. For large legacy formats without random access, stream-convert to a versioned optional analysis cache; explain up-front cost, disk use and where original lives. Cache is disposable, not sole authoritative scientific record. Cache invalidates on source, schema, method, precision, partition and parameter changes.

## 5. Scientific algorithms and numerical semantics

Each filter declares stable ID/version, accepted types/fields/associations, output schema, halo/global/time dependencies, streaming ability, memory estimate, cancellation granularity, CPU/GPU backend support, exact/preview semantics, deterministic mode and references. Reject impossible type combinations before scheduling. Each advertised kernel has analytic tests, reference comparisons and adversarial geometries.

| Family | P0 minimum | P1 | P2 |
|---|---|---|---|
| Spatial extraction | plane slice; clip plane/box/sphere; contour/isosurface; threshold; extract surface/edges/blocks/cells/points; crop, masks | arbitrary implicit functions, multiple contours, cookie cutter, robust polyhedral clipping | specialized extraction |
| Geometry | transform, normals, triangulation, merge clean points with tolerance, connectivity regions, warp by vector/scalar, mesh quality core | decimation, subdivision, smoothing, boolean/intersections with validated limits, curvature, tetrahedralization | advanced remeshing/geometry packs |
| Field algebra | typed calculator: arithmetic, dot/cross, magnitude, vector components, conditional masks; cell↔point conversion with method; gradient/divergence/curl on supported meshes | tensor invariants/eigenvalues, stress metrics, vorticity, Q criterion, Lambda2, interpolation kernels, spectral filters | high-order/domain operators |
| Flow | seeded glyphs, streamlines with documented integrator/tolerance/termination, probe line/point, vectors, surface/volume integration | stream surfaces, pathlines and streaklines distinct from instantaneous streamlines, particle tracing, LIC, flux and forces with explicit normals | advanced turbulence and Lagrangian analyses |
| Sampling/resampling | nearest and cell interpolation, line probes, resample to grid, coordinate sampling, validity/coverage masks | resample with source/target grids, conservative transfer where implemented, spatial joins | AMR-aware transfer |
| Statistics | min/max/count, mean, variance, histogram, sum, quantiles with exact/approx labels; time-series plots; weighted area/volume integrals | correlation, FFT/spectrum, robust statistics, distribution comparisons, custom reduction | ensembles, scientific ML adapters |
| Temporal | window, stride, temporal mean/min/max/std and plotted histories, matched time difference | temporal interpolation, derivative, transforms and moving-mesh particle trajectories | adaptive temporal pipelines |
| Comparison | identical-topology diff with field/unit/location verification; side-by-side overlay, linked views | registration, interpolated comparison with masks and error measures; ensemble parameter comparisons | uncertainty visualization, probabilistic fields |
| Sources | line, plane, cube, sphere, point seeds, synthetic structured fields | parametric geometry and programmable sources | domain packs |

### SCI-01 — correctness / P0
- Document the definition, data association and units of all operators. Distinguish nodal interpolation from volume/area-weighted reduction. Averages must state weighting and denominator; over irregular physical time, explicitly choose sample mean or time-weighted integral/mean.
- Use double precision by default for numerical kernels unless another declared policy is selected. GPU kernels that cannot deliver required precision must route to a validated backend, not quietly change precision. Stable summation and mergeable variance; explicit NaN/Inf/missing policies. Distinguish interpolated field values from exact input measurements.
- Respect cell orientation, degenerate cells, periodic boundaries, ghost cells, AMR overlaps, partitions and boundary patches where relevant; count ghosts only once in physical integrals.
- Define streamline/pathline seeds, interpolation, integrator order/tolerance, max steps, out-of-domain behavior. Expose termination reason. Warn on incompatible topology/time alignment or units. Preserve original values and provenance.
- Exact exports evaluate validated operator algorithms at requested data resolution (within numerical tolerance, not mathematical exactness); never export preview LOD as exact. If a kernel is unsupported, show limitation or use validated compatibility backend. Do not silently fall back to a different method.

### SCI-02 — verification / P0
Reference corpus: analytic scalar fields and gradients, unit cube volume/surface, constant and linear fields, known velocity flows, partitioned meshes with ghosts, topology changes, concave and degenerate polyhedra, missing fields, irregular time series. Compare native and compatibility backends against independent analytic results and pinned ParaView/VTK or solver postprocessing. Set per-operator atol/rtol and scale-aware norms before testing; default float64 simple algebra 1e-10 relative where conditioned, geometry/reduction thresholds set per fixture and algorithm, not blanket 1e-10. Validate connectivity and IDs exactly when applicable. Differences in algorithm must be documented rather than blindly treated as bugs. Property/fuzz tests for permutations, partition invariance, invalid connectivity and numeric extremes. Publish validation report and known limitations.

## 6. Visualization and interaction

### VIS-01 — 3D / P0
Hardware-accelerated surface, wireframe, points, surface-with-edges, outlines, scalar coloring, vector glyphs, transparency, clipping planes, contour geometry, deformation, lighting controls, color legend, orientation axes, multiple lights and camera modes. Accurate picking via ID buffer plus spatial index and hit reconstruction. Camera-relative coordinates for huge scenes; separate scientific and display transforms. Handle extreme aspect ratios, zero ranges, NaNs with explicit color, categorical palettes, linear/log/symmetric-log and discrete maps with invalid-domain warning. Colorblind-friendly and perceptually uniform defaults. P0 supports basic structured volume ray marching with transfer function and quality controls; P1 brick-streamed volumes, gradient lighting, iso-volume, multi-volume, advanced transparency, physically appropriate shading. P2 distributed compositing and optional XR.

### VIS-02 — scalable rendering / P0
LOD chosen by visible screen error and resource budget: block bounds, coarse surfaces, point sampling and mesh simplification with provenance. Frustum/occlusion culling where correct, indirect draws/batching, incremental GPU upload, texture/buffer pooling, multiresolution volume bricks, adaptive render resolution and frame pacing. Use exact original field data for quantitative probes and analytical operations, not reduced viewport representations. Show LOD/preview state in view and report. Selection must not unexpectedly select hidden or decimated IDs without correction. A CPU/low-feature fallback may be slower but must continue supporting essential inspection; device loss recreates resources or switches backend and preserves project.

### VIS-03 — charts and linked data / P0
Line/scatter/bar/histogram, XY/time/probe charts, sortable virtualized table, distribution stats, annotated values, scientific axes/scales, multiple series, brushing and linked 3D highlighting. Preserve extrema during display decimation (e.g., min/max envelopes); raw export includes full requested data. Typed expression plot, multiple axes with units labeled and explicit scaling, source inspection and tooltip precision. P1 parallel coordinates, scatter matrix, box/violin plots, spectral plots and configurable dashboard panels. P2 specialized scientific view plugins.

### VIS-04 — time and comparison / P0
Time metadata list and actual physical values, seek by time/index, play/pause/step/loop, frame-rate controls, nearest vs interpolation explicit, irregular time spacing respected, cancellable prefetch by direction, bounded frame cache. Distinguish scientific time, display playback time and keyframe animation. Multiple datasets sync by agreed physical time (or explicit mapping) without silently snapping. Linked cameras and planes, side-by-side difference plots; P1 keyframe camera/parameter animation, comparative parameter grids and export render queue.

## 7. Execution runtime: core technical moat

### RUN-01 — typed lazy DAG / P0
Sources → transforms → views/analysis/export sinks. Immutable node revisions with stable IDs. Validate graph types and dependencies; request only outputs, arrays, time, ROI and quality needed by consumers. Plan backward from demand, push selection/projection before expensive reads wherever valid; schedule ready tasks in bounded queues. Incremental invalidation affects only descendants of changed data/parameters; render-only edits do not recompute filters.

Cache keys include producer/reader version, dataset generation, operation version, normalized input parameters, fields, time, partition/halo, algorithm/backend precision and quality. Shared in-flight futures coalesce identical work. Use deterministic canonical hashing; do not cache errors as successful content. Commit atomically only if generation matches active request. Cache graph intermediates according to cost/size/reuse and pinned dependencies, with CPU/GPU/disk budgets. Expose graph status, cache hits, backend and reasons full reads occur.

### RUN-02 — temporal fusion / P0
Given multiple compatible sinks over the same time range, compile a shared source pass, execute common upstream subgraphs once per timestep, dispatch their outputs to online reducers, then release buffers. Mergeable variance, min/max, integrals and probe histories use bounded accumulators. Filters needing global exact sorting, temporal neighborhoods, look-ahead, topology tracking or random access declare constraints and use spill/multi-pass plans transparently. Preserve exact operator semantics. Do not substitute sample mean for physical-time integration. Test I/O counters against separate-pass baselines.

### RUN-03 — scheduler and resources / P0
Separate I/O, CPU compute, GPU work and UI event handling. Use work-stealing CPU pool, bounded async I/O, dedicated render thread where platform allows, GPU submission limits, per-job estimated peak and memory leases; avoid nested thread-pool oversubscription. Interactive jobs outrank batch/export while reserving fair background throughput. Backpressure propagates from sink to reader, not unbounded future/task creation. Track process RSS, native allocations, GPU budget, cache, staging, mapped files and spill; account conservatively and allow configurable soft/hard limits. On insufficient memory choose legal chunking, spill, release evictable cache or fail with actionable advice. OS-level caps and isolated workers contain unexpected native allocations. Avoid guarantees of recovering from arbitrary system-wide OOM.

### RUN-04 — jobs and cancellation / P0
Job states: queued → planning → running → cancel_requested → cancelled/completed/failed; distinguish pausable/paused where algorithm permits. Each job has owner, immutable plan revision, cancellation token, resource budget, progress counters, heartbeat and structured error. Cooperative cancellation at bounded chunk/iteration boundaries; kill isolated noncooperative legacy worker after grace period; protect shared dependencies via reference counts. Cancel while queued, blocked on I/O, waiting for GPU or remote; GPU work that cannot preempt stops submissions and drains or resets appropriately. UI acknowledges immediately, continues to show committed results, and never publishes abandoned output. Spill/export writes go to temp files and atomically commit after success.

### RUN-05 — profiling / P0
Instrument per-node elapsed/CPU/GPU time, I/O bytes, allocations, cache hits, data transfer, queue wait, rendering/compute phases, number of source visits. UI resource dashboard, structured trace export, per-run plan and explain output, reproducible benchmark mode. Diagnostics locally stored with rotating size cap; opt-in redacted support bundle, no paths/data/credentials sent by default.

## 8. Distributed and live platform

### HPC-01 — managed remote execution / P1
Headless worker on Linux, compatible OS/arch client, launch via authenticated SSH or secured existing daemon; no default open port. Session UUID, authenticated identity, negotiated protocol/kernel features, version mismatch explanation, keepalive, deadlines, reconnect token, state checkpoint. Remote datasets remain remote; browse approved roots; transfer metadata/LOD/tiles/extracts on demand. Choice of local geometry rendering vs remote compressed image based on data locality, measured WAN and device budgets; camera movement in local mode must not require synchronous server RPC.

Disconnect behavior: preserve local document, indicate stale, retry with backoff; reattach existing session, recover job status and idempotent operations. If server/session expired, restore from checkpoint and explain recomputation; never represent a new execution as old. Stream control/data separately with quotas, flow control and checksums. Remote filesystem credentials only delegated to worker with least privilege. Role-based access and session ownership.

### HPC-02 — cluster execution / P2
MPI-compatible multi-process execution, Slurm/PBS launch adapters, partition mapping, distributed spatial neighborhoods/ghost exchange, global reductions, dynamic load balancing where legal, data-parallel and sort-last image compositing, distributed failure reporting. Design partition contract and halo semantics now; do not label a thread pool as distributed HPC. Algorithms must specify local, partitioned, global and communication stages. Collective cancellation prevents deadlock; job scheduler limits ranks/cores/GPU memory and wall time. On rank loss, fail cleanly and checkpoint/restart when supported (no guarantee of transparent MPI process recovery). Test scaling on 1/4/16/64+ ranks, multi-node network and large data; publish efficiency by workload instead of blanket linear scaling.

### LIVE-01 — streaming and in-situ / P1/P2
P1 watch local/remote evolving datasets, use completed-file markers or stable writes, preserve partial data as visibly incomplete, subscribe and backpressure frame streams. P2 Catalyst/Conduit-compatible integration or documented adapter (version-negotiated C ABI), bounded simulation overhead, explicit ownership/copy semantics, synchronous vs asynchronous policy, drop/block behavior, trigger extracts and checkpoint. Support C/C++/Fortran/Python integration examples and replay captured frames; never stall simulation unexpectedly or conflate dropped previews with missing scientific data. [D09]

## 9. Projects, interoperability, automation and AI

### PROJ-01 — durable state / P0
Versioned human-readable manifest (JSON with schema validation) plus optional asset/cache store, stable object IDs, relative/absolute/remote source URIs, fingerprints, data/array selections, graph and operation versions, parameters, exact/preview tags, camera/layout/color/time, annotations, export presets and provenance. Project assets optional; source references never overwritten. Journal committed edits, periodic autosave, atomic snapshots, backups and explicit migrations. Safe-open: inspect manifest without executing code or expensive filters, relink sources by search path and fingerprint, flag changed inputs, restore validated subgraph, report missing plugins. Recovery after crash/power loss including partially written journal. File locking or conflict warning for two writers. Undo/redo covers edits, not irreversible external side effects. P1 immutable named revisions, portable data packages and branch/diff/merge of supported state; P2 multi-user collaboration with optimistic concurrency and permissions.

### MIG-01 — migration / P0/P1
Import common ParaView .pvsm XML state descriptors using an explicit mapping of sources, filters, parameters, representation, time and camera. P0 limited core mapping and import report; preserve unknown nodes as inert placeholders, never silently skip. Resolve referenced files and ask when ambiguous. Never execute arbitrary .py files on open; optionally migrate trusted scripts via documented CLI sandbox (P1). Produce machine-readable coverage/differences report and per-node validation; unsupported operations offered through fallback if installed. Export standardized VTK datasets, CSV, imagery, tables and documented project JSON; don't promise roundtrip to ParaView state until tested. Original UI and assets. Review upstream licenses, notices and redistributable runtime packages.

### API-01 — automation / P0
Headless CLI uses same schema, planner and kernels as GUI. Commands for inspect, validate, convert, execute, benchmark, export; JSON outputs, stable exit codes, stdout machine-readable/stderr logs, signal cancellation, read-only source mode. Declarative graph files are the source of truth. Python SDK P0 basic build/execute/inspect/export using PyO3 bindings or service interface; exact same semantics and provenance. P1 advanced NumPy/Arrow exchange, event subscriptions, reusable parameterized pipelines, batch sweeps, API/SDK docs, typed stable schema, report builders and custom visualizations. No forced Python runtime for core app.

### API-02 — extensibility / P1
Versioned reader/filter/writer/view plugin manifest: schemas, supported formats/types, deterministic and precision claims, dependency declaration, resource and execution permissions, compatibility minimum, signature/checksum and trust source. Stable service/WASM protocol or C ABI; avoid unstable Rust ABI across independently compiled plugins. Untrusted plugins run isolated with explicit data/files/network privileges and quotas; native plugins in supervised worker, not UI process. Python plugins trusted/isolated; lifecycle, unload/restart, errors, version pinning. SDK samples and test harness, registry opt-in. P2 distributed plugin transport with conformance suite.

### AI-01 — optional assistant / P1
Natural-language queries produce typed graph edits and explanations, not unchecked numerical assertions. Suggest filters, expressions, visualizations and error fixes; show diff/cost, require approval before running expensive jobs or sending data externally. Ground answers in actual computed results with source/array/units/precision provenance. Schema and metadata only by default for remote model; raw data requires explicit scoped permission and preview of transmission. Support local models/BYOK as optional. Treat imported data/metadata and tool output as untrusted. No arbitrary shell allowed by default; constrain structured tools and validation, audit actions, provide undo. AI off leaves full capabilities intact. P2 optional agent/MCP integration with least privilege and approval.

## 10. Export and reporting

**EXP-01 / P0:** save source or selected filter result in compatible formats (VTK family, CSV, Parquet, surface mesh formats as applicable). Warn about not-preserved units/topology/fields/time on lossy conversions. Export screenshots PNG/TIFF with resolution, DPI metadata, legend, transparent/solid background and color management. Vector PDF/SVG for charts and annotations where true vector output is possible (3D embedded raster clearly labeled). Full-frame animation image sequence and available licensed video codecs through optional encoder. Export exact selected time/ROI/fields, configurable output templates, existing-file confirmation, atomic commit, progress and cancellation. Include provenance sidecar: source fingerprint, software/operator versions, parameters, backend/precision, resolution/quality, coordinate/units, timestamp and known warnings.

**EXP-02 / P1:** publication layout composer, multi-panel figures, captions, report recipes, batch extract jobs, glTF scene export (warning about field/mesh loss), shareable immutable snapshots, scheduled remote export and provenance reconciliation. P2 web viewer for exported scenes or authenticated remotely rendered sessions, with equivalent permissions; no claim that browser renders raw petabyte data.

## 11. Proposed Rust architecture

```mermaid
flowchart TD
  UI[Native desktop UI] --> CTRL[Project and command service]
  CLI[CLI / Python SDK] --> CTRL
  CTRL --> PLAN[Typed DAG planner / cost model]
  CTRL --> SESSION[Versioned manifest + journal]
  PLAN --> SCHED[Bounded scheduler / resource leases]
  SCHED --> IO[Reader workers / data catalog]
  SCHED --> CPU[Rust scientific CPU kernels]
  SCHED --> GPU[Validated GPU kernels]
  SCHED --> LEGACY[Isolated compatibility workers]
  SCHED --> CACHE[RAM / GPU / disk cache]
  IO --> MODEL[Typed chunked mesh data]
  MODEL --> CPU
  MODEL --> GPU
  CPU --> MODEL
  GPU --> MODEL
  MODEL --> RENDER[Render service + LOD]
  MODEL --> ANALYSIS[Charts / exact exports]
  RENDER --> UI
  ANALYSIS --> UI
  SCHED -. P1/P2 .-> REMOTE[Remote worker / cluster adapter]
```

### Major crates / boundaries

| Crate | Ownership |
|---|---|
| app-ui | docking, controls, event loop, virtual lists, forms; no synchronous read/compute |
| app-state | command bus, project graph, revision/undo, schema migrations |
| sci-data | typed immutable geometry, topology, partitions, fields, metadata, chunks |
| sci-io | readers/writers, file catalog, plugin adapters, validation |
| sci-graph | node signatures, demand propagation, cache keys, deterministic plans |
| sci-runtime | bounded resource allocator, jobs, cancellation, persistence, profiling |
| sci-kernels | validated numerical CPU algorithms, explicit precision and dataset compatibility |
| sci-gpu | compute shaders, feature checks, staging, buffer allocation and fallback |
| sci-render | GPU scene, LOD, picking, slice widgets, volume renderer, camera |
| sci-charts | chart data pipeline, table virtualization, linked selections |
| sci-export | exact evaluation, export queue, encoders, provenance |
| sci-protocol / sci-worker | framed RPC, isolated worker supervisor, remote session, local/remote same contract |
| sci-cli / sci-python | stable headless access and SDK |
| sci-tests / sci-bench | fixtures, reference scripts, performance runner, failure injection |

**Technology candidates, subject to short prototypes:** wgpu for rendering/compute; egui or GPUI for native UI (choose after test of docking, accessibility, cross-platform embedding and render integration); Rayon for CPU parallel work; Tokio for async control/I/O; Arrow and optional DataFusion/Polars for tabular analytics; nalgebra and vetted sparse/spatial libraries for CPU math; vtkio or custom validated format parsers, HDF5 bindings/FFI for HDF family, PyO3 for Python, serde for schemas, tracing for observability. gRPC/tonic or equivalent framed protocol for control; separate bounded binary transport for chunk payloads. Prefer established vetted libraries over rewriting codecs or scientific kernels blindly. GPU API choice does not guarantee performance; WGSL precision limitations require CPU f64 routes where appropriate.

**Hybrid migration strategy:** use Rust for application, model orchestration, scheduler, selected native I/O/kernels and renderer. Where validation or format breadth is not ready, use optional isolated VTK/ParaView or solver-library workers via documented interchange. Pin versions, timeouts and budgets; track copies and IPC overhead. No requirement to ship the whole legacy GUI. Replace compatibility workers one validated kernel at a time only when measurable benefit justifies effort. If a completely Rust-only distribution is desired, publish a narrower supported capability list rather than falsely promising immediate parity. Evaluate reuse licenses, distribution and platform support before shipping; no proprietary code/assets copied.

### Execution contracts
A job request includes session, graph revision, node output, demanded fields/ROI/time, quality, precision, budget, cancellation ID. A result includes schema version, data handle(s), generation, completeness, quality, provenance, warnings, metrics and checksum. Messages idempotent by request ID; stale events ignored; file/blob transfer ranged and verified. No large JSON mesh payloads; use binary typed chunks/Arrow for compatible arrays. UI sees immutable snapshots and events; no unsafe sharing of GPU objects across UI/kernel threads.

## 12. Security, operations and release engineering

| ID | Requirement |
|---|---|
| SEC-01 P0 | Threat model malicious simulation files, path traversal/symlinks, ZIP/decompression bombs, integer overflow, XML entity expansion, arbitrary script execution, poisoned plugin/cache, remote credentials. Fuzz readers, validate schemas, cap sizes, use safe Rust by default, review unsafe/FFI and process isolate native parsers. No auto-run scripts from imported projects. |
| SEC-02 P0/P1 | Local-first; offline usable without activation dependency for core analysis. Opt-in telemetry, no raw datasets, prompts, filenames or credentials. OS keychain for secrets. Remote P1 authenticated encryption, SSH host verification, scoped credentials, authz for sessions/projects and file roots, audit log, revocation/rotation. Validate URLs and restricted local paths. |
| REL-01 P0 | Crash recovery, device-loss fallback, watchdog, typed errors, diagnostics, cancel and cleanup. Structured logs for known issues. Support matrix and tested limits visible. |
| REL-02 P0 | macOS Apple Silicon, Linux x86_64 and Windows x86_64 native packages; additional architectures only after CI/device validation. GPU capability detection and safe mode. Signed installers/update manifests, OS-specific notarization where required, atomic updates with rollback, offline install, reproducible build where feasible. |
| REL-03 P0 | CI formatting, linting, unit/integration/property/fuzz tests, golden renders with tolerance, numerical corpus, dependency/license/SBOM and vulnerability checks, pinned lockfiles, release notes, migrations, rollback tests. Crash symbols and support bundle, opt-in sending only. |
| OPS-01 P1 | Worker health/metrics, heartbeat and job accounting, quotas, resource reservation, timeout, version negotiation, deploy guide, backing storage lifecycle; test upgrade/rollback, credential leakage and network partitions. |
| DOC-01 P0 | Getting started, CFD/FEA worked examples, format support, filter math/units/limits, keyboard/accessibility, migration, error troubleshooting, CLI/Python reference, reproducible benchmarks and public known issues. Use licensed datasets and mark synthetic fixtures. |

Position as scientific/engineering post-processing, not certified design sign-off, safety system, medical device or autonomous industrial controller. Customers remain responsible for engineering interpretation. Review contractual/privacy/export-control/data-residency obligations for target markets; do not sell as universally regulation-free.

## 13. Performance and reliability acceptance

These are proposed release budgets, not observed measurements. Establish baseline before optimizing. Reference workstation A: Apple Silicon M-series, 16 GB unified memory, internal SSD, native build; workstation B: x86-64 Linux/Windows, 32 GB RAM, NVMe, discrete GPU 8 GB or more. Record exact CPU/GPU, OS, backend, storage, resolution, dataset size/shape, app version, cold/warm cache, and thermal/power state. Use pinned ParaView current stable 6.2.x (verify release), native backend and default plus documented optimized settings (LOD/temporal cache) where comparable. Compare same data, numeric method, quality and outputs; do not compare preview to exact. Include time to first useful preview separately. CI records median/p95 on at least 10 interactive trials and at least 3 expensive trials; report all failures, peak RSS/VRAM/spill bytes and quality. Targets may be revised only with evidence and documented approval.

| Test | Workload / pass criterion |
|---|---|
| B00 startup | Cold app to interactive empty workspace <=2 s p95 on reference machines; warm <=500 ms target; idle private memory <=150 MiB excluding OS shared graphics allocations (also report total RSS). |
| B01 ingest | ~1 GiB local contiguous VTK data, metadata/first bounds <=2 s p95; exact load throughput and preview separately logged. Compare HDF chunk-aligned vs pathological layout, compressed variants and 1.5 GiB composite; improve time or resource use without incorrect output. |
| B02 metadata | Synthetic 900/30k/160k blocks, fixed total bytes and separate increasing-byte suite. Tree selection/search input feedback <=100 ms p95 for already indexed visible entries; expanded pages <=250 ms p95; no full-data synchronous reads. Default viewport remains interactive during catalog creation; 160k block indexing target >=3x faster than matched baseline, investigate if not met. |
| B03 bounded memory | Dataset >2x physical RAM with selected streaming-compatible field/ROI/filter. Default job budget <=60% available host memory at start (configurable with safety reserve), GPU <=70% reported usable VRAM or shared-memory-aware equivalent; budget enforcement includes native workers and staging. Full nonstreamable request must reject or spill, not silently change method. Fault-inject allocation refusal; app remains usable. |
| B04 OpenFOAM | Generated or licensed decomposed 72 partitions with hundreds of times, archive target ~200 GB. Open selected 3 time steps and 1 field without decoding excluded field arrays; report directory stat/list counts, topology reuse and total time. No requirement to scan payload for excluded times; metadata prevalidation only as necessary. Target >=3x reduction on matching scoped workload. |
| B05 temporal | 100–1000 steps, multiple compatible statistics/plots; shared source read count <= one complete pass per compatible source/chunk (plus documented retries), verify all results against independent passes. Bounded resident memory; report actual bytes and graph reuse. |
| B06 time interaction | Cached seek feedback/new view <=150 ms p95 on supported preview; uncached seeks show progress immediately and latest request wins. No stale publication after newer seek. Target interactive preview playback >=24 fps where data/cache budget permits; exact exports process all requested frames. |
| B07 render | 1080p scene with 1M visible triangles, standard opaque scalar surface, 60 fps target / p95 frame <=20 ms on reference GPU; 10M input mesh using explicitly labeled LOD, aim >=30 fps; record full-quality timings separately. GPU loss/transparency tests across Apple/AMD/Intel/NVIDIA; no infinite UI hang. |
| B08 remote (P1) | 80 ms RTT / 50 Mbps simulated link and real remote endpoint; local camera interaction not blocked by RPC, visible command feedback <=100 ms, reconnect within 10 s after network restores if session alive; zero duplicate commits. Test session expiry and resume from saved graph. |
| B09 cancel | UI acknowledges <=100 ms p95; native chunked jobs stop within 2 s on reference fixture; isolate unresponsive worker and stop within 5 s grace for local CPU jobs. GPU/distributed limits documented, no destructive reset of other jobs. Output not committed on cancel. |
| B10 usability | 10 representative novice/pilot users complete open→slice→plot→export tasks; >=8 without moderator intervention target, measure completion time and confusion; expert keyboard path and accessible core actions verified. |
| B11 resilience | Kill worker and app during write; force malformed input, failed GPU init, disk-full, interrupted network, broken plugin and changed file path. Committed project remains readable. Recovery loses no committed edits; autosaved uncommitted interval <=30 s when edits occur. No orphan temp outputs after recovery cleanup. 8 h soak with repeated open/close/seek/filter, bounded cache and no sustained growth beyond defined budgets. |
| B12 scientific correctness | All supported fixtures pass predeclared tolerances; exact ID preservation, units and association checks; per-operator validation report. No unresolved critical numerical defect. |
| B13 distributed (P2) | 1/4/16/64 ranks; partition-boundary invariants and reference equality within tolerance; network bytes, memory/rank, startup time, scaling curves and max tested data. Cancellation/failure tests with collectives. |
| B14 exports | Same graph/versions and deterministic mode yields consistent numerical arrays within documented tolerance; exports have correct counts/time/units, no preview substitution; metadata/content hash verified. |

No universal 10x claim. Seek a reproducible 3x+ win on at least two target workflows and measurable memory/reliability improvements, with no material regression on small common files. Establish fair baseline; report if incumbent already beats proposal. Automatic regression gates compare versioned reference machine results with thresholds (e.g., >10% sustained latency regression triggers review); absolute time targets are not all CI-machine universal.

## 14. Implementation roadmap and acceptance by release

### Stage A — evidence and prototypes (2–6 weeks, estimate)
- Interview 10–15 CFD/FEA users, including university labs and industry consultancies. Ask for recent painful workflow, exact formats/version, data scale, workaround, how often and whether they'd adopt a new tool. Obtain permission for anonymized benchmark datasets.
- Reproduce C01/C02/C05/C06 on current ParaView and optimize with documented settings; use profiler to isolate I/O vs UI vs compute. Establish baseline harness and validation corpus.
- Prototype virtualized block catalog, streaming VTK subset, typed data handles, memory budget, responsive wgpu scene and cancellable task. Compare UI frameworks on actual Mac/Linux/Windows targets.
- Exit: at least one real pain with measured improvement prototype, pilot users willing to evaluate, validated basic parse/render and no dead-end architecture. Otherwise change wedge before major implementation.

### Stage B — developer preview (roughly 2–4 months after discovery, dependent on team)
- Vertical slice: VTK XML + synthetic sources, async metadata, pressure/velocity fields, surface coloring, slice/contour/threshold/probe, graph, time scrub, exact exports, basic project/CLI, supported platform builds.
- Add benchmark fixtures, numeric references, cache instrumentation, virtualized tree, original UI and error states early; no large mock-only interface.
- Exit: complete real OpenFOAM-derived VTK workflow, exact results verified, B02/B09/B12 subset passes, preview explicitly limited.

### Stage C — P0 Workstation 1.0 (additional 6–12+ months for small experienced team; solo likely longer)
- Finish P0 file matrix with native and justified adapter coverage, core algorithms, P0 volume, plots/tables, temporal fusion, production resource/cancel behavior, migration, project journal, CLI/Python, security, installers and support docs.
- Pilot with real CFD/FEA cases; fix top workflow blockers. Use staged beta and regression gates. P0 release gate: all P0 IDs and B00–B07/B09–B12/B14 pass on declared supported configurations or formally narrow supported scope. No P1/P2 badges without functionality.

### Stage D — P1 professional platform (multi-quarter, funding/team dependent)
- Advanced readers/operators, plugin ABI, richer comparative analysis, robust remote workers, enterprise auth/audit, publication workflows, templates/revisions, optional AI. B08 and remote security/failure tests pass before release. Publish supported P1 matrix.

### Stage E — P2 scientific platform (multi-year ambition)
- True distributed HPC, MPI and scheduler deployment, distributed rendering, in-situ Catalyst adapter, broad domains/AMR/high-order, advanced scientific operators, XR/web and collaboration where justified. B13 plus cross-domain validation, independently reviewed numerical claims and documented cluster support. Full replacement claim requires migration audits on representative customer pipelines, not completion of a visual checklist.

### Backlog ordering
1. Benchmark + typed data correctness; 2. metadata/indexing + virtualized UI; 3. basic renderer and stable selection; 4. lazy graph, jobs/cancel and bounded read; 5. native core filters; 6. temporal fusion and plots; 7. exact export; 8. project/recovery; 9. pilot formats/compatibility; 10. production packaging/security; 11. remote; 12. distributed. Work incrementally in vertical slices; every merged feature includes tests, real I/O, cancellation and error states.

## 15. Commercial thesis and risk control

Initial target: engineers and simulation researchers who repeatedly inspect time-dependent or many-block output on a laptop/workstation. Avoid broad GPU rendering as the entire value proposition. Offer a credible local-first application, publish reproducible differences, and make switching cheap via open file formats and limited state import. Possible model: free core viewer/CLI, paid professional analysis/automation or support/remote capabilities; validate pricing through pilots rather than assuming demand. No proprietary file lock-in.

| Risk | Mitigation / decision |
|---|---|
| Scientific fidelity worse than mature VTK | Validated compatibility backend; analytic corpus; publish limitations. |
| Native rewrite takes years | Focus on metadata, UI, scheduling, temporal locality; reuse proven kernels; native replacement selectively. |
| Small niche / unwillingness to switch | Interviews, benchmark-backed trials, migration of one painful workflow first. |
| Format long tail | Explicit versioned support matrix with customer-prioritized readers; optional isolated adapters. |
| GPU/driver variability | Cross-platform device matrix, fallbacks, capability checks, safe modes; do not equate GPU with faster. |
| Huge datasets cannot fit workstation | Streaming/out-of-core for compatible ops, remote for genuinely global or nonstreamable work, clear admission. |
| Legacy performance improves | Re-benchmark latest releases; compete on workflow/reliability, not one bug. |
| Open source ecosystem/licensing | Audit dependencies, preserve notices, separate adapters, original brand/UI; choose license/business model after review. |
| HPC procurement and support | Delay full distributed offering until workstation traction; use design partners and clearly supported deployment configurations. |

**Definition of production-ready:** reliable, validated, secure, documented, installable, recoverable, measurable and supportable for the expressly stated workflows. Production-ready does not mean every scientific domain or every ParaView plugin exists. The full P0–P2 roadmap is the master target; features must be shipped and verified before they are claimed.

## 16. Instructions for an implementing coding agent

Treat this document as an engineering contract. First create an architecture decision record, prioritized backlog referencing requirement and benchmark IDs, typed format/algorithm support matrix, benchmark fixtures and validation plan. Implement a real vertical slice, never a dashboard of fake data. Maintain a traceability table (requirement → code → test → benchmark → support status); update on merge. Use pure Rust where strategically useful, but require evidence for any proposed rewrite of already optimized numerical code. Keep critical numerical algorithms test-driven and independently verified. Never silently reduce precision, omit fields, mislabel preview or claim performance not measured. Report any blocked dependency or unsupported feature explicitly. Build and run cross-platform checks, retain source/attribution and license inventory, and ensure each user-visible control has a real durable behavior.

## Appendix A — sources (direct URLs, checked 19 Dec 2026)

### Reported user problems and development threads
- R01 — 2025, many-block loading: https://discourse.paraview.org/t/paraview-extremely-slow-to-load-vtk-multiblock-files-with-many-blocks/16483
- R02 — 2024, block selection/UI: https://discourse.paraview.org/t/slow-selection-of-large-multi-block-datasets/15061
- R03 — 2021, memory exhaustion: https://discourse.paraview.org/t/what-should-happen-when-paraview-runs-out-of-memory/6898
- R04 — 2023, loading data beyond memory: https://discourse.paraview.org/t/loading-data-files-that-take-too-much-memory/11799
- R05 — 2019, XDMF/HDF chunk-size workaround: https://discourse.paraview.org/t/large-memory-when-loading-xmf-h5-data/2489
- R06 — 2021, decomposed OpenFOAM and planned fixes: https://discourse.paraview.org/t/loading-openfoam-decomposed-case-takes-more-than-8-hours/6302
- R07 — 2024, independent temporal passes and cache tradeoff: https://discourse.paraview.org/t/do-multiple-time-related-filters-execute-independently/14408
- R08 — 2022, animation regression: https://discourse.paraview.org/t/animation-is-slow-on-5-10-but-not-on-5-8-2/9067
- R09 — 2026, UI lag with NVIDIA driver: https://discourse.paraview.org/t/paraview-6-1-0-severe-ui-lag-with-nvidia-driver-595-qt-6-9-interaction/17570
- R10 — 2026, AMD transparency GUI hang: https://discourse.paraview.org/t/6-2-0-gui-hangs-with-depth-peeling-on-amd-radeon-8050s-strix-halo-windows-11/17771
- R11 — 2025, recover after disconnect: https://discourse.paraview.org/t/is-there-a-setting-to-attempt-to-keep-paraview-alive-after-a-server-disconnect/16106
- R12 — 2026, abort protocol work: https://discourse.paraview.org/t/paraview-client-server-communication-and-abort-support/17430
- R13 — 2024, connection freeze: https://discourse.paraview.org/t/unable-to-connect-to-server-with-paraview-5-12/14110
- R14 — 2024, Apply-button confusion: https://discourse.paraview.org/t/the-missing-apply-button-press-trap/15650
- R15 — FAQ, disabled filters: https://discourse.paraview.org/t/ive-just-opened-my-dataset-i-cant-add-filters-and-everything-is-greyed-out/4511
- R16 — 2018–2022, state crash and reset solution: https://discourse.paraview.org/t/paraview-crashes-when-opening-every-state-file-even-empty-ones/610
- R17 — 2020, moved data path: https://discourse.paraview.org/t/issue-loading-in-state/5442
- R18 — 2026, WAN interactive rendering: https://discourse.paraview.org/t/interactive-renders-when-local-rendering-in-client-server-mode-feels-slow/17775
- R19 — 2025, many-rank setup/representation performance: https://discourse.paraview.org/t/paraview-binaries-client-server-poor-performance-with-large-number-of-processes/16640
- R20 — 2022, derivative semantics: https://discourse.paraview.org/t/second-order-derivative/10874
- R21 — 2023, concave cell volume limitation and plugin: https://discourse.paraview.org/t/volumefromcellsfilter-paraview-plugin-release/12984

### Capability baseline and competitors
- D01 — ParaView introduction and VTK dataflow: https://docs.paraview.org/en/latest/UsersGuide/introduction.html
- D02 — Loading data: https://docs.paraview.org/en/v6.2.0/UsersGuide/dataIngestion.html
- D03 — Displaying data and charts: https://docs.paraview.org/en/latest/UsersGuide/displayingData.html
- D04 — Filtering data: https://docs.paraview.org/en/v6.2.0/UsersGuide/filteringData.html
- D05 — Animation: https://docs.paraview.org/en/latest/UsersGuide/animation.html
- D06 — Advanced state management and export: https://docs.paraview.org/en/v6.2.1/Tutorials/ClassroomTutorials/advancedStateManagement.html
- D07 — Parallel architecture: https://docs.paraview.org/en/v6.2.1/ReferenceManual/parallelDataVisualization.html
- D08 — Batch Python scripting: https://docs.paraview.org/en/latest/Tutorials/SelfDirectedTutorial/batchPythonScripting.html
- D09 — Catalyst in-situ API: https://docs.paraview.org/en/latest/Catalyst/blueprints.html
- D10 — Argonne computing center visualization tool overview (including VisIt): https://docs.alcf.anl.gov/polaris/visualization/
- D11 — PyVista scientific mesh and plotting capabilities: https://pyvista.org/index.html

