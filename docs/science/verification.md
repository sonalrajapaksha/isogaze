# Verification checks and reports

[Master §3.3](../../Master-Spec.md) · [Numerical contract](numerics.md) · [Operators](operators.md) · [Validation plan](../quality/validation.md) · [Phase 06 plan](../../plans/06-solvers-and-verification.md)

This spec covers VER-01, VER-02 and VER-03. Verification tells an engineer, and an agent, whether a solver result can be trusted for the question asked. It is part of every result, not an optional report.

Verification here means checking that a computed result solves the stated model correctly: convergence, discretization, conservation and consistency. It does not validate that the model matches physical reality. Reports state that limit.

## Check definition

| Field | Meaning |
| --- | --- |
| ID and version | Stable identifier, for example `cfd.residuals@2`. |
| Applies to | Problem class, solver and result kinds the check accepts. Otherwise the verdict is `not-applicable` with a reason. |
| Inputs | Result fields, solver logs, mesh, case document. |
| Method | Exact computation, with operators and associations named. |
| Thresholds | Declared in the case document or the check's defaults before the solve starts. Never derived from the result. |
| Verdict | `pass`, `warn`, `fail` or `not-applicable`, with evidence values. |

Checks are pure functions of their inputs, deterministic and independently testable. They use exact data, never preview LOD.

## P0 checks

| Check | CFD (OpenFOAM) | Linear FEA (CalculiX) |
| --- | --- | --- |
| Convergence | Final residuals per equation below threshold. Monitored quantities steady over the last window. | Solver reports convergence. Residual force norm below threshold. |
| Mesh quality | Non-orthogonality, skewness and aspect ratio limits. Negative volumes fail. | Element Jacobian, aspect ratio and distortion limits. |
| Conservation | Mass imbalance between inlets and outlets. Energy balance where solved. | Sum of reactions equals applied loads. |
| Bounds | Physical ranges (positive pressure where absolute, temperature, turbulence quantities). | Displacement within small-strain assumption for linear analysis. Stress magnitudes finite. |
| Boundary consistency | Every patch has a condition. Patch names match the case document. | Every load and constraint lands on a non-empty region. The model is not under-constrained. |
| Reference comparison | Analytic or benchmark case when the case declares one. | Analytic beam, plate or bar case when declared. |

## Report

A verification report is stored beside the result in the project and contains the result identity and provenance, each check's verdict with evidence values and plots, the overall verdict (the worst individual verdict), and a coverage statement listing what the checks do not establish.

The workbench shows the report next to the result. The CLI prints it as JSON with `isogaze verify`. The agent interface returns it from `verify_report`. A failed result carries its failed label in every view, export and tool result.

## Defect corpus

Each P0 check ships with clean reference cases and seeded-defect cases, for example an unconverged run, a missing boundary patch or an unbalanced load. B16 requires every check to flag its seeded defects and pass the clean cases. The corpus lives with the other [fixtures](../quality/validation.md).

## Sensitivity studies (P1)

VER-03 runs a case on a mesh or time-step family. It reports observed order of convergence and a discretization error estimate, such as Richardson extrapolation or a grid convergence index, where the method's assumptions hold. Otherwise it reports why the estimate does not apply.

## Connector input contract

`isogaze-verify` accepts exact result data as `VerificationInputs`. The
`kind` tag identifies the supported solver, problem class and result kind
together. The crate has no connector dependency. Case settings and solver output
jointly supply the input record. Each check definition records the threshold
configuration selected before the solve.

- `CfdInputs` is the steady, incompressible laminar duct result from
  `simpleFoam`. Residual and monitor maps use equation and monitor names as
  keys. Samples are ordered oldest to newest, one per solver iteration.
  `CfdMeshQuality` summarizes the full mesh. Each `PatchFlux` gives the
  integrated mass flow in kg/s, positive outward, with the patch name and
  observed condition types keyed by field. The case declares expected patches
  and conditions using the same representation. The reference comparison uses
  volume flow in m³/s for a pressure-driven case or pressure drop in Pa for
  the pinned velocity-driven case.
- `FeaInputs` is the linear static cantilever result from CalculiX.
  `SolverLogSummary` records the solver's convergence status and residual
  force norm in newtons when available. `FeaMeshQuality` summarizes element
  extrema over the full mesh. Supply all nodal load and reaction contributions
  in newtons and their undeformed positions in metres, in a common Cartesian
  frame. Supply node counts for all case load and constraint regions,
  including zero for unresolved regions. Report whether the constraints
  eliminate rigid-body modes when established. The reference comparison uses
  signed transverse tip displacement in metres for the Euler–Bernoulli case.
- `ResultField` carries point or cell association, unit, tuple width and
  flattened tuple-major values. Use Pa for absolute pressure and stress, K
  for temperature and m for displacement. Pressure stored by the solver in
  kinematic or gauge units requires a valid conversion to absolute pressure
  before supplying that field. A null component records an invalid sample.
  Omit unavailable reference comparisons and use null for unavailable optional
  solver or mesh measurements.

### Convergence

`cfd.residuals@2` checks the initial residual of the last iteration, finite
and nonnegative, for each case-declared equation. SIMPLE judges convergence
on the initial residual. The final residual of the linear solve is smaller
by about the solver's relative tolerance and says nothing about the outer
iteration. Every supplied equation needs a declared residual
limit. For each declared monitor it takes the last `monitor_window` samples
and compares the range divided by the largest absolute value in that window
with the monitor's relative span limit. An all-zero window has zero span.
The case must declare at least one equation and monitor, and a window of at
least two samples.

`fea.convergence@1` requires an affirmative solver convergence status and a
finite, nonnegative residual force norm. Both checks accept values equal to the declared limit. A completed CalculiX
linear direct solve with no reported residual force norm gives a warning.
Unconfirmed solver completion and invalid supplied residuals or limits fail.
No default limits are selected for these checks. Supply the limits from case
settings established before the solve.

### Mesh quality

`cfd.mesh-quality@1` tests minimum signed cell volume and maximum
non-orthogonality, skewness and aspect ratio. `fea.mesh-quality@1` tests
minimum scaled Jacobian and maximum aspect ratio and distortion. Zero or
negative cell volumes and scaled Jacobians fail regardless of declared limits.
Missing or nonfinite extrema fail. Case limits apply inclusively.

The CalculiX connector measures distortion as equiangle skew against the
ideal face angle, 90° for hexahedra and 60° for tetrahedra. The scaled
Jacobian is 1 for a cube and for a regular tetrahedron. For C3D10 it is
multiplied by the smallest ratio of the curved to the straight Jacobian
determinant over the ten nodes, so a folded curved element is negative.

The connector sets the maximum distortion by element shape. The report records
the applied value in the thresholds of the `fea.mesh-quality` check.

| Elements | Maximum distortion | Basis |
| --- | ---: | --- |
| Hexahedra | 0.5 | Version 1 cantilever limit |
| Tetrahedra | 0.75 | User decision of 22 December 2026, supported by the Ansys Meshing User's Guide |

The source is [Skewness, Ansys Meshing User's Guide, Release 2024 R2](https://ansyshelp.ansys.com/public/Views/Secured/corp/v242/en/wb_msh/msh_skewness.html),
read on 22 December 2026. It covers the same metric:

- "In the normalized angle deviation method, skewness is defined (in general)
  as", followed by a formula in the "largest angle in the face or cell", the
  "smallest angle in the face or cell" and the "angle for an equiangular
  face/cell (60 for a triangle, 90 for a square)". The
  [Ansys ICEM CFD manual](https://ansyshelp.ansys.com/public/Views/Secured/corp/v242/en/icm_help/iedit_equiangle.html)
  prints the formula as text and states that it "applies to tetra, hexa, quad,
  and tri elements". ICEM CFD reports one minus the skew.
- Its table rates "0.5 — 0.75" as "fair", "0.75 — 0.9" as "poor" and
  "0.9 — <1" as "bad (sliver)".
- "The guidelines in the table above apply to the normalized equiangular
  skewness as well."
- "In 3D, most cells should be good or better, but a small percentage will
  generally be in the fair range and there are usually even a few poor cells."

The guide grades single cells and gives no pass or fail limit. Isogaze places
the limit at the top of the "fair" grade, so one "poor" tetrahedron fails the
check. The guide's averages for quality meshes, such as 0.4 in 3D, belong to
its equilateral-volume metric and are not used here.

### Conservation

`cfd.mass-balance@1` compares the absolute signed net mass flow to an
absolute tolerance in kg/s plus a relative tolerance times the larger
aggregate inward or outward flow. Every observed patch must supply a finite
integrated mass flow. The boundary consistency check establishes that the
observed patches match the case. The steady isothermal template does not
solve energy balance.

`fea.force-balance@1` compares the Euclidean norm of the net force vector
to an absolute tolerance in newtons plus a relative tolerance times the
larger norm of the summed reaction and summed applied force vectors. Both
contribution sets are required. This check covers translational balance.

### Physical bounds

`cfd.physical-bounds@1` checks strictly positive, finite absolute pressure
and temperature where supplied. An optional case upper limit also makes that
quantity required. If neither field nor either limit is present, the check
is not applicable unless the case declares a speed limit. A declared speed
limit requires a finite three-component velocity field and checks its largest
sample norm against that limit. The pipe uses this check for its kinematic
gauge-pressure formulation.

`fea.physical-bounds@1` requires finite six- or nine-component stress
tuples and three-component nodal displacement. It compares the largest
displacement magnitude divided by the undeformed beam length with the case
limit. This is a displacement screening check for the linear cantilever
assumption. It does not compute local strain.

### Boundary consistency

`cfd.boundary-consistency@1` compares the complete sets of declared and
observed patch names and their field-to-condition maps. Empty lists, unnamed
or duplicate patches, missing condition maps and differences fail.
`fea.boundary-consistency@1` requires at least one load region and one
constraint region, positive node counts for every declared region, and
affirmative evidence that all rigid body modes are constrained. These
discrete checks use exact comparisons.

### Analytic reference comparison

`cfd.reference-comparison@1` compares volume flow with the case-declared
Hagen–Poiseuille value for fully developed flow in a circular pipe. A
pressure-driven case compares volume flow with πR⁴Δp/(8μL). The pinned
velocity-driven pipe compares pressure drop with 8μLU/R². `fea.reference-comparison@1` compares signed transverse tip
displacement with FL³/(3EI) for an Euler–Bernoulli cantilever with a transverse
tip load. The case supplies the analytic value in the same coordinate and
sign conventions as the measured value. For an external mesh the measured
value is the area-weighted mean displacement of the loaded face along the
force, so both values are positive.

Both checks compare absolute error with absolute tolerance plus relative
tolerance times the absolute reference value. Missing references give
`not-applicable`. Present nonfinite values and invalid tolerances fail.

### Report and command interfaces

A verification result input is JSON containing `result`, `provenance`,
`inputs` and `thresholds`. The result records a stable ID, source SHA-256
and source generation. Provenance records the case ID and solver version.
Both the normalized inputs and the predeclared thresholds carry the same
`kind` tag. The report records check IDs, versions, methods, declared
thresholds, verdicts and numeric evidence, plus bounded CFD residual series
for plotting. Its overall verdict is the worst individual verdict.
Coverage lists skipped checks and limits of the assessment.

`isogaze verify result.json` computes and prints the JSON report.
`isogaze verify result.json --project project.json` also stores it in the
`verification_report` project extension after checking the source digest.
`isogaze verify project.json` reads the current stored report. A failed
report is still emitted as JSON, with process exit status 7. A stored report
is stale if its source fingerprint no longer matches.

The pinned connectors run verification after reading their exact results.
OpenFOAM supplies initial equation residuals, the outlet flow history, face
patch topology and conditions, `checkMesh` extrema, signed mass flows and
cell velocity. The pipe is a 5° wedge along x, so `Uz` is the
circumferential velocity, which is zero in this swirl-free case. Its
normalized residual stays near 10⁻³ on a field of order 10⁻¹⁶ m/s. When the
parsed patch conditions show a wedge patch, the connector exempts `Uz` from
`cfd.residuals`. The report keeps its initial residual as
`exempt_initial_residual.Uz` and states the reason. Any other mesh is judged
on all of `p`, `Ux`, `Uy` and `Uz`. A wedge case with swirl would need this
exemption revisited. A full 3D pipe has no wedge patch, so all four equations
are judged and its fluxes cover the whole cross section. CalculiX supplies nodal displacements, stresses and support
reactions, and the exact applied loads, constraint sets and mesh geometry
from the generated case. The report identity uses the SHA-256 of the raw
VTU or FRD produced by the connector.

`isogaze solve` prints an attached verification report and verdict. Its
optional `--out` artifact carries both, and `isogaze verify` reads the
report from that artifact. With `--project`, the CLI stores the latest
solver report in the manifest. MCP `solve_run` stores it in the active
project as `latest_solve_verification`. The project report readers return
the stored solver report when present. A later `verify_run` clears it, so
the readers return the most recently stored report. The manual `verification_report`
extension remains bound to the active VTU source fingerprint.
