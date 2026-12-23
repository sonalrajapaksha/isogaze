# Scientific operators and acceptance fixtures

[Master §5](../archive/paraview-alternative-master-spec.md) · SCI-01, SCI-02

Every operator declares stable ID/version, typed inputs/outputs, associations, units, parameters and defaults, required halos, global/time dependencies, streaming support, estimated resources, cancellation points, validated backends and quality/determinism. A signature rejects unsupported inputs before scheduling. The method choices below identify specification points for the operator author. Record exact conventions and limits before marking an operator supported.

| Family | P0 inventory | Method and fixture acceptance |
| --- | --- | --- |
| Spatial extraction | Plane slice, plane/box/sphere clip, contour/isosurface, threshold, surface/edge/block/cell/point extract, crop and masks | Specify signed side, containment and tie handling, cell thresholds, interpolants, boundaries and output identity. Verify unit cube area, analytic contour, on-plane vertices and partition seams. |
| Geometry | Transform, normals, triangulation, merge/clean, connectivity, warp by scalar/vector, mesh quality | Specify normal transform and winding, merge tolerance/units and transitivity, adjacency and quality metric by cell type. Verify affine transforms, reversed cells, degenerate and disconnected geometry. |
| Field algebra | Typed calculator with arithmetic, dot/cross, magnitude, components and masks; cell/point conversion; gradient/divergence/curl | Declare broadcasting, dimensional analysis, domain errors, averaging weights and derivative stencils. Compare analytic scalar/vector fields with boundaries, invalid input and ghost layers. |
| Flow and probes | Glyphs, streamlines, line/point probes, vector inspection, area/volume integration | Declare seed interpretation, interpolation, integrator and error bounds, termination and cell ownership. Verify uniform and analytic flows, out-of-domain seeds, exact measures and repeatability. |
| Sampling | Nearest and cell interpolation, grid resampling and coordinate sampling | Specify tie policy, boundary containment and validity/coverage mask. Verify constant and linear fields, outside-domain and partial coverage. |
| Statistics | Min/max/count, mean, variance, histogram, sum, exact or labeled approximation for quantiles, area/volume-weighted integrals | Define weights, bins, denominator, empty and invalid populations. Compare explicit small arrays, stress large dynamic ranges and verify partition invariance. |
| Temporal | Window, stride, min/max/mean/std, sample histories and matched-time difference | Declare physical interval and topology support. Verify irregular spacing, absent steps, legal fusion and results equal to separate passes. |
| Comparison | Identical-topology difference, side-by-side overlay and linked views | Validate correspondence, association, frames, units and time. Verify success on an identity match and clear refusal for incompatible arrays or topology. |
| Sources | Lines, planes, cubes, spheres, seed points and synthetic structured fields | Declare coordinate frame, deterministic IDs, sampling and resolution bounds. Verify analytic bounds and metadata. |

P1 expands implicit clipping, surfaces and geometry operators, tensors and stress metrics, derivative and vortex diagnostics, flow trajectories, LIC, flux/force, conservative transfer, advanced statistics and spectrum, temporal interpolation/derivatives, registration and ensembles. P2 adds high-order, AMR-aware, advanced Lagrangian/turbulence, scientific ML, uncertainty and domain workflows. Apply the same registry and evidence rules.

## Professional and Scientific Platform inventory

| Family | P1 methods | P2 methods and evidence |
| --- | --- | --- |
| Spatial extraction | Arbitrary implicit clipping, multiple contours, cookie-cutter extraction, validated polyhedral clipping | Specialized extraction with explicit input domain; compare boundaries and ownership under partitioning. |
| Geometry | Decimation, subdivision, smoothing, booleans/intersection, curvature and tetrahedralization | Advanced remeshing/domain packs; report topology changes, error measures and conservation properties where claimed. |
| Field algebra | Tensor invariants/eigenvalues, stress metrics, vorticity, Q criterion, Lambda2, interpolation and spectral filters | High-order/domain operations; validate shape functions, basis, derivatives and reference convergence by supported element. |
| Flow | Stream surfaces, pathlines, streaklines, particle tracing, LIC, flux and forces | Advanced Lagrangian and turbulence methods; use transient reference fields, explicit time alignment, surface orientation and boundary geometry. |
| Sampling | Source/target grids, validated conservative transfer and spatial joins | AMR-aware transfer; verify level overlap, ghosts, refinement interfaces and conservation. |
| Statistics | Correlation, FFT/spectrum, robust statistics, distribution comparisons and custom reductions | Ensembles and scientific ML adapters; bind populations, units, method, uncertainty and exact/approximate guarantees. |
| Temporal | Interpolation, derivatives, transforms and moving-mesh particle trajectories | Adaptive temporal pipelines; validate irregular steps, topology transitions, dropped previews and analytical completeness. |
| Comparison | Registration, interpolated comparison, validity/error masks and ensemble parameters | Uncertainty visualization and probabilistic fields; document distribution assumptions, units and confidence semantics. |
| Sources | Parametric geometry and programmable sources under the extension trust contract | Domain-specific sources with method, bounds and provenance validation. |

## Phase 06 balance operators

The CPU methods below use float64 Neumaier compensated summation in input
order. They return no value for an empty population, nonfinite input or
nonfinite arithmetic. Supply physical faces and force contributions exactly
once, with any partition duplicates removed. All three accept a serial
stream of contributions with constant accumulator storage and no halo
requirement.

| Operator | Input and convention | Output |
| --- | --- | --- |
| `surface_integral@1` | Positive face areas in m² and piecewise constant scalar face samples. For mass flow, provide density of outward mass flow in kg/(m²·s). | Sum of area times sample, in kg/s for mass flow. |
| `patch_mass_balance@1` | Integrated patch mass flows in kg/s, positive outward. | Inward magnitude, outward magnitude, and signed net, all in kg/s. Net is reduced directly to preserve small imbalances. |
| `sum_nodal_forces@1` | Nodal force contributions in newtons in one Cartesian frame. | Cartesian vector sum in newtons. |

## Flow tracing

The flow locator finds tetrahedra, hexahedra, wedges and pyramids with a
bounding-volume hierarchy and inverts each candidate cell's reference
coordinates. Point data uses the cell shape functions, including the
collapsed bilinear base of a pyramid. Cell data is piecewise constant.
Shared boundaries select the lowest source cell index.

Streamlines use the embedded Dormand–Prince 4(5) pair. Its local position
error tolerance is relative to the solid-domain diagonal and the step's
displacement. Time and arc length limits apply independently in each travel
direction. A trace approaching an exit ends at its last accepted sample.
Close features below the step size and discontinuities in cell data can
affect the result. The solid rotation fixture completes one revolution and measures endpoint
orders of 4.974 and 5.004 as the maximum time step halves. The smallest
step gives an endpoint error of about `2.49e-10` in the fixture's coordinate
units. The Poiseuille fixture doubles the number of cells across the flow
and measures second-order spatial interpolation on both refinements.
The test output reports the order as the base-two logarithm of consecutive
errors.

The inlet option infers the dominant mean flow axis and places a grid of
seeds just inside the upstream side of the solid bounds. Supply explicit
point, line, plane or sphere seeds for other inlet geometry. Each output line
copies the source cell fields at its seed and interpolates the source point
fields along its path. It also carries signed integration time and speed as
`trace_time_s` and `trace_speed_m_s`.

For transient flow, sample the velocity in each bracketing frame at the same
physical position and interpolate those vectors in time. Both frames must
contain a sample between frame times. Particle positions are unavailable
when the particle leaves the mesh before the observation time. A streakline
samples particles released from the same seed at successive times.
