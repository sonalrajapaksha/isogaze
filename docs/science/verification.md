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
| Convergence | Final residuals per equation below threshold. Monitored quantities steady over the last window. | Solver completes the step. Equilibrium residual computed by Isogaze below threshold. |
| Mesh quality | Non-orthogonality, skewness and aspect ratio limits. Negative volumes fail. | Element Jacobian, aspect ratio and distortion limits. |
| Conservation | Mass imbalance between inlets and outlets. Energy balance where solved. | Sum of reactions equals applied loads. |
| Bounds | Physical ranges (positive pressure where absolute, temperature, turbulence quantities). | Displacement within small-strain assumption for linear analysis. Stress magnitudes finite. |
| Boundary consistency | Every patch has a condition. Patch names match the case document. | Every load and constraint lands on a non-empty region. The model is not under-constrained. |
| Reference comparison | Analytic or benchmark case when the case declares one. | Analytic beam, plate or bar case when declared and valid for the shape. |
| Accuracy range | Without a reference, a warning unless accuracy has been measured for the same kind of flow and mesh. | Without a reference, a warning unless accuracy has been measured for the same kind of beam and mesh. It covers the tip deflection, not the root stress. |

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
  `SolverLogSummary` records whether the solver completed the step. It
  refuses the removed field `residual_force_norm_n` by name, because the
  residual now comes from `EquilibriumResidual`.
  `EquilibriumResidual` holds the residual that Isogaze computes from nodal
  forces, its largest component, the output rounding bound and the number of
  unconstrained degrees of freedom. `FeaMeshQuality` summarizes element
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

`fea.convergence@3` requires a completed solve and an equilibrium residual
within the declared fraction of the applied load. Isogaze computes the
residual. CalculiX does not report one for a linear static step. Version 1 of
the check expected a norm from the solver and always warned for CalculiX.
Version 2 used a fixed limit in newtons.

The residual at an unconstrained degree of freedom is the internal nodal force
minus the applied load. The check uses the Euclidean norm over all of them, in
newtons. A constrained node is excluded only on its constrained axes. Loaded
nodes are included.

| Input | Verdict |
| --- | --- |
| Completed solve, norm plus rounding bound within the limit | Pass |
| Completed solve, norm within the limit but norm plus rounding bound above it | Warn |
| Completed solve, no residual computed | Warn |
| Norm above the limit | Fail |
| Nonfinite or negative residual, no unconstrained degrees of freedom, invalid limit, or unconfirmed completion | Fail |

The limit in newtons is `residual_to_load_max` times the norm of the summed
applied loads. The report shows it as `allowed_residual_norm`.
[Limits that follow the load](#limits-that-follow-the-load) gives the values.

Both checks accept values equal to the declared limit and select no default
limits. Supply the limits from case settings established before the solve.

#### Source of the CalculiX nodal force

The CalculiX 2.23 output `RF` is the internal force. `resultsmech.f` integrates
it from the element stresses, which come from the computed displacements.
`resultsforc.c` then adjusts it for multipoint constraints, which Isogaze decks
do not contain. Applied loads are not an input to either step, so the
difference is not zero by construction. In the reference runs `RF` equals the
applied load at loaded nodes, is near zero at other free nodes, and is the
reaction plus any applied load on constrained axes.

The connector reads `RF` from the `*NODE PRINT` table in `beam.dat`, which has
seven significant digits. The FRD file has six. Each printed component is
within half a unit of its last digit, and the rounding bound is the Euclidean
norm of those half units over the unconstrained degrees of freedom. A printed
zero adds nothing, because the exponent format shows any other value as
nonzero digits. A missing,
incomplete or malformed table stops the solve with an error.

The residual measures how well the displacements satisfy the discrete
equations. It does not measure discretisation error, which the reference
comparison covers.

#### Difference from the force balance

`fea.force-balance` adds all reactions and applied loads, so errors that cancel
in the sum are invisible to it. `fea.convergence` squares each component before
adding. The connector tests move 0.05 N from one free node to another. The net
force is unchanged and the balance passes, while the residual is 0.0707 N and
convergence fails.

### Mesh quality

`cfd.mesh-quality@2` tests minimum signed cell volume and maximum
non-orthogonality, skewness and aspect ratio. `fea.mesh-quality@1` tests
minimum scaled Jacobian and maximum aspect ratio and distortion. Zero or
negative cell volumes and scaled Jacobians fail regardless of declared limits.
Missing or nonfinite extrema fail. Case limits apply inclusively.

#### Cell centres behind a wall

A flow mesh of tetrahedra is solved on cells around its nodes. Where the fluid
bends around a solid corner, such a cell wraps around the corner, and its centre
can lie behind one of its own wall faces. The distance to that wall then has the
wrong sign. Meshes from gmsh have a few such faces on most of these edges, at
every cell size that was tried, so smaller cells do not remove them.

`cfd.mesh-quality@2` counts these faces on every external flow mesh and warns if
there is one, so the report cannot be a plain pass. A failed limit still fails.
The evidence is:

- `boundary_faces_with_centre_behind`: the number of boundary faces.
- `deepest_centre_behind_in_cell_sizes`: the largest distance of a centre behind
  its face, divided by the cube root of the cell volume.

There is no limit on either number, because their effect on the pressure drop is
not known. Two solves of a duct that steps from 5 to 10 mm high are the only
evidence so far. The inlet is developed, the mean speed is 0.01 m/s and the
viscosity is 1e-6 m²/s.

| Mesh | Boundary faces behind | Deepest offset | Pressure drop | Difference from the prisms |
| --- | ---: | ---: | ---: | ---: |
| Tetrahedra, 1.4 mm | 5 of 5,670 | 0.071 | 0.06367 Pa | −1.3% |
| Tetrahedra, 1 mm | 5 of 9,558 | 0.148 | 0.06304 Pa | −2.3% |
| Swept prisms, 0.5 mm, 46,960 cells | 0 | 0 | 0.06450 Pa | |

The prism result is a single mesh and not a converged reference. The differences
also contain the ordinary error of both meshes, so they do not isolate the effect
of these faces.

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

`cfd.mass-balance@2` compares two values with a fraction of the declared
inflow: the absolute net mass flow, and the difference between the total
inward flow and the declared inflow. The second comparison fails a still
result, whose imbalance is zero. The declared inflow comes from the case and
the inlet geometry before the solve, never from the result. The report shows
it as `declared_inflow` and the limit as `allowed_mass_flow_error`, both in
kg/s. Every observed patch must supply a finite integrated mass flow. The boundary consistency check establishes that the
observed patches match the case. The steady isothermal template does not
solve energy balance.

`fea.force-balance@2` compares the Euclidean norm of the net force vector
with a fraction of the norm of the summed applied force vector. The report
shows the limit in newtons as `allowed_net_force_norm`. Both contribution
sets are required. This check covers translational balance.

#### Limits that follow the load

A fixed limit in newtons is too loose for a small load and too strict for a
large one. With the fixed limits, a load of 0.00005 N passed with a result of
zero, and seven-digit solver output could not prove a residual of 0.001 N under
loads of many kilonewtons. Each limit is now a fraction of what the case applies.

| Check | Fraction | Limit at the reference case |
| --- | ---: | ---: |
| `fea.convergence` | 1 × 10⁻⁵ of the applied load | 0.001 N at 100 N, unchanged |
| `fea.force-balance` | 1.01 × 10⁻⁴ of the applied load | 0.0101 N at 100 N, unchanged |
| `cfd.mass-balance` | 1 × 10⁻⁵ of the declared inflow | 2.18 × 10⁻¹¹ kg/s at 2.18 × 10⁻⁶ kg/s, was 2.28 × 10⁻¹¹ kg/s |

No limit has an absolute part, so a zero result fails at any load. The mass
flow limit is stricter than before at every flow, because the absolute part of
10⁻¹² kg/s is gone. The connectors also set the absolute tolerance of the
reference comparison to zero.

A total force below 10⁻⁹ N is refused when the case is read. Far smaller values
would underflow when the residual is squared.

Tests apply loads from 10⁻⁹ N to 10⁹ N to both cantilevers. A zero result fails
both checks and an equilibrium result passes both. Real solves at 10⁻⁶ N and
1,000 N pass:

| Load | Mesh | Residual | Residual limit | Net force | Net force limit |
| ---: | --- | ---: | ---: | ---: | ---: |
| 10⁻⁶ N | Hexahedra | 8.2 × 10⁻¹⁷ N | 10⁻¹¹ N | 1.0 × 10⁻¹¹ N | 1.01 × 10⁻¹⁰ N |
| 10⁻⁶ N | Tetrahedra | 1.3 × 10⁻¹⁴ N | 10⁻¹¹ N | 3.3 × 10⁻¹¹ N | 1.01 × 10⁻¹⁰ N |
| 1,000 N | Hexahedra | 7.9 × 10⁻⁸ N | 0.01 N | 0.010 N | 0.101 N |
| 1,000 N | Tetrahedra | 1.3 × 10⁻⁵ N | 0.01 N | 0.024 N | 0.101 N |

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
affirmative evidence that all rigid body modes are constrained. The connector
takes that evidence from [each body](../pipeline/connectors.md#supported-bodies),
where only a shared face joins elements into one body. These
discrete checks use exact comparisons.

### Analytic reference comparison

`cfd.reference-comparison@1` compares volume flow with the case-declared
Hagen–Poiseuille value for fully developed flow in a circular pipe. A
pressure-driven case compares volume flow with πR⁴Δp/(8μL). The pinned
velocity-driven pipe compares pressure drop with 8μLU/R². A version 2 case with
this reference and a `uniform` inlet is refused, because the flow behind that
inlet still develops and [its inlet-plane pressure does not converge](#behind-a-uniform-inlet).
On one pipe (Re 20, L/D 10, tolerance 4%) the verdict changed with the mesh: at
2.5, 1.25 and 0.8 mm the drop was −5.1%, +2.7% and +6.1% from the formula, so the
report failed, passed and failed. The version 1 pipe keeps its uniform inlet and
its own tolerance. `fea.reference-comparison@3` compares signed transverse tip
displacement with FL³/(3EI) for an Euler–Bernoulli cantilever with a transverse
tip load. The case supplies the analytic value in the same coordinate and
sign conventions as the measured value. For an external mesh the measured
value is the area-weighted mean displacement of the loaded face along the
force, so both values are positive.

Both checks compare absolute error with absolute tolerance plus relative
tolerance times the absolute reference value. Missing references give
`not-applicable`. Present nonfinite values and invalid tolerances fail.

#### Where the beam reference is valid

Euler–Bernoulli theory leaves out two effects. Shear makes the beam softer, and
the clamped root makes it stiffer, because a fixed face cannot contract
sideways. `fea.reference-comparison@3` estimates both from the declared shape
and Poisson ratio ν before it compares anything. L is the length, h the height
along the force and w the width.

- Shear adds 0.6 (1 + ν) (h/L)² to the relative deflection.
- The root takes away between 0 and 1.02 ν² max(w, h) / L. This is three times
  a length shift of at most 0.34 ν² max(w, h), divided by L.

The true answer therefore lies between those two sums, relative to
Euler–Bernoulli. If either end of that range is larger than the relative
tolerance, the check returns `warn`, gives the range as
`lowest_theory_gap` and `highest_theory_gap`, and states the tolerance. The
measured value and the reference are never corrected.

Both numbers have limits. The factor 0.34 is the largest value measured in 12
three-dimensional solutions from
[`clamped_beam_reference.py`](../../tools/clamped_beam_reference.py). It is not
derived. The typical shift is 0.27 ν² w for w/h from 1 to 4. The shear
coefficient 6/5 behind the factor 0.6 is not exact for wide sections. The
solutions cover w/h from 0.25 to 8, ν from 0.1 to 0.45 and lengths of at least
5 times the widest side. Outside those shapes the check also returns
`warn`.

| Beam | L, w, h (m) | ν | Estimated range | Three-dimensional solution | At 3% tolerance |
| --- | --- | ---: | --- | ---: | --- |
| Reference | 1, 0.04, 0.04 | 0.3 | −0.24% to +0.12% | −0.15% | Compared |
| Upright section | 0.6, 0.03, 0.06 | 0.25 | +0.11% to +0.75% | +0.45% | Compared |
| Slender | 0.8, 0.02, 0.02 | 0.1 | +0.02% to +0.04% | +0.02% | Compared |
| Deep | 0.25, 0.05, 0.05 | 0.3 | +1.28% to +3.12% | +1.75% | Warns |
| Flat | 0.4, 0.08, 0.02 | 0.45 | −3.91% to +0.22% | −3.14% | Warns |

The deep beam is excluded because the upper end of its range passes 3%, although
its true gap is smaller. A tolerance below the estimated gap also gives a
warning, because the theory cannot judge the result that closely. The overall
verdict is then `warn` at best, so a declared reference that was not used never
reads as a plain pass. `not-applicable` is only for a case that declares no
reference. Nonfinite values and a negative tolerance still fail.

### Accuracy range

A solve can meet every other check and still be wrong. The
[held-out](held-out-accuracy.md) pipe at a Reynolds number of 1,500 on
tetrahedra was 30% off while its residuals, mesh quality and mass balance
passed. `cfd.accuracy-range@1` stops such a result from reading as a pass when
no reference is there to catch it.

| Case | Verdict |
| --- | --- |
| The case has a reference | `not-applicable`. The reference comparison passes or fails the result |
| No reference, inside a measured range | `pass`, with the largest error seen there as `largest_shown_error` |
| No reference, outside every measured range | `warn`, with the reason |
| No reference, and the inputs do not describe the mesh | `warn` |

The connector describes the case with four values, all taken from the mesh and
the case before the solve:

- **Flow pattern.** A developed inlet into a straight round pipe, a developed
  inlet into a straight duct of another section, a uniform inlet, or a duct that
  is not straight. A straight duct has parallel and equal ends in
  line with each other, and walls along the axis. Accuracy is about the reported
  total pressure drop, and that has not been shown behind a uniform inlet.
- **Element kind.** Prisms swept along the flow, tetrahedra, the median dual of
  tetrahedra, or anything else. A tetrahedral mesh is solved on its dual.
  Prisms count as swept only if their triangles face the flow direction.
- **Reynolds number.** From the mean inlet speed and the hydraulic diameter, four
  times the inlet area divided by its perimeter.
- **Cells across the section.** The hydraulic diameter divided by the cell size.
  For swept prisms the size is the square root of the mean face area at the
  coarser end. For other cells it is the cube root of the mean cell volume.
  The two scales differ, so compare them only within one element kind.

The measured ranges are the table `SHOWN_FLOW_ACCURACY` in
`crates/isogaze-verify/src/accuracy.rs`.

A section is round if the nodes on its rim are at the same distance from the
centre within 2%, and `4πA/P²` is at least 0.98 for area A and perimeter P. The
first rule excludes an annulus, whose rim includes the hole. The second excludes
a square whose rim has only its corners. The hydraulic diameter shows a thin slot
as coarse. A circle of equal area hid this: a 20 by 1 mm slot with about 4 cells
across its gap counted as 28 cells, and its report passed with an error of −6.3%.

To extend the range, add a row with the
evidence in [Held-out accuracy](held-out-accuracy.md). The report prints the
whole table as the thresholds of the check. A request cannot change it.

| Flow pattern | Elements | Reynolds number | Cells across | Largest error | Evidence |
| --- | --- | --- | ---: | ---: | --- |
| Developed, straight pipe | Swept prisms | 0.98 to 1,500 | 27.5 | 0.38% | Re 1, 20, 200, 300, 1,000 and 1,500, L/D 5 to 30. Held out at Re 300 and 1,000 |
| Developed, straight pipe | Median dual of tetrahedra | 59.9 to 1,200 | 15.4 | 1.92% | Held out at Re 60, 500 and 1,200, L/D 8 to 12 |
| Developed, straight pipe | Median dual of tetrahedra | 19.9 to 1,500 | 16.0 | 2.51% | Reference pipe at Re 20, 200 and 1,500, L/D 10. Not held out |

Each range spans the Reynolds numbers that were measured. The values between them
were not. The three held-out tetrahedral meshes have 15.45 to 15.52 cells across
the section at the frozen size `D/16`, and the 0.6 mm reference mesh has 16.03.

The table does not record L/D, and the check does not test it. Swept pipes were
shown for L/D 5 to 30. Tetrahedra were shown for L/D 8 to 12. A tetrahedral pipe
at Re 1,500 and L/D 15 did not converge in 600 iterations. There
`cfd.accuracy-range` passes and `cfd.residuals` fails, so the report fails.

A bend, a uniform inlet and any other shape still warn on every mesh.

The lower Reynolds numbers are just below 1, 20 and 60 because a faceted inlet is
slightly smaller than its circle.

A later mesh study can also satisfy the check. A measured two-mesh uncertainty
would be a new optional input beside `accuracy`, tested before the table. No
such input exists yet.

A stored flow report from before this check stays readable if a reference
judged it. Without one it is refused, and the case must be solved again.

### Accuracy range of a beam

`fea.accuracy-range@1` applies the same rule to a cantilever. Without a
reference, the result passes only if its beam is like the four held-out beams.
The tip deflection of those was compared with an independent three-dimensional
solution, not with beam theory. [Results](held-out-accuracy.md#first-round-results)

| Quantity | Shown range |
| --- | --- |
| Length to height | 5 to 40 |
| Length to the widest side | 5 or more |
| Width to height | 0.5 to 4 |
| Poisson ratio | 0.1 to 0.45 |
| Thinnest side divided by the longest element edge | 0.999 or more |
| Largest error of the tip deflection | 0.40%, on the beam with L/h 5 |

**The root stress is not covered.** The report lists it as
`root_stress_with_unknown_accuracy`, and the reason says so for every beam. No
held-out case measured it, and at a clamped edge it can grow as the mesh is
refined.

Height is the side along the force. The longest edge of any element sets the
element size. A mean size would hide elements that are large at the clamped end,
and a volume would hide elements that are stretched. The held-out meshes have
1.000 to 1.167. The code widens the limits on shape by 0.01 to allow for
rounding. Four
beams set these ranges, so combinations between them were not measured.

The connector takes the shape from the mesh. It describes a beam only if all of
these are true:

- One material fills the part, and one face is clamped in all directions.
- The one force is across the axis from the clamped face to the loaded face.
- The volume and the outer area of the mesh equal those of its bounding box along
  the axis and the force. This excludes holes, steps, tapers and unbonded layers.
- Both faces cover the full end of that box.

Any other solid warns. A stored beam report from before this check stays readable
if a reference judged it. Without one the case must be solved again.

### Behind a uniform inlet

The mean pressure on the inlet plane does not converge behind a uniform inlet.
Along the inlet edge the uniform velocity meets a wall at rest, and the pressure
there grows without limit as the cells shrink. [Measurements](held-out-accuracy.md#the-inlet-corner)

A flow result with a uniform inlet therefore carries a second quantity,
`interior_pressure_drop`, beside `evidence`. It is the drop from a section two
hydraulic diameters inside the duct to the outlet. The hydraulic diameter is
four times the meshed inlet area divided by its perimeter. The pressure at the
section is a volume-weighted straight-line fit over nearby cells.

| `status` | Meaning |
| --- | --- |
| `measured` | `pressure_drop_pa`, `distance_from_inlet_m`, `hydraulic_diameter_m` and the `reason` to prefer it |
| `not_measured` | The `reason`: the duct is not straight, is not longer than two hydraulic diameters, or its cells do not resolve the section |

The inlet-plane value stays in `evidence.pressure_drop_pa` and the accuracy
range check still warns about it. A developed inlet has no such field.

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
VTU or FRD produced by the connector as `source_sha256`. For CalculiX it also
covers `beam.dat`, the source of the equilibrium residual. Its digest is in
`supporting_sha256` in the report identity and in the result provenance, and
the result `id` is derived from both digests. A change to either file changes
the identity.

CalculiX solver reports stored before this digest was recorded are not
treated as current. `isogaze verify` and `verify_report` refuse them, name the
missing file and ask for a new solve. The project summary leaves out their
verdict.

`isogaze solve` and `isogaze run` print their summary and store the report
before they exit. They exit with 7 when the verdict is `fail`, and with 0 for
`pass` and `warn`.

`isogaze solve` prints an attached verification report and verdict. Its
optional `--out` artifact carries both, and `isogaze verify` reads the
report from that artifact. With `--project`, the CLI stores the latest
solver report in the manifest. MCP `solve_run` stores it in the active
project as `latest_solve_verification`. The project report readers return
the stored solver report when present. A later `verify_run` clears it, so
the readers return the most recently stored report. A pipeline run that does
not finish leaves [no current report](../projects/persistence.md#stage-store). The manual `verification_report`
extension remains bound to the active VTU source fingerprint.

### Named inlet and outlet results

A flow result with named inlet and outlet patches reports the inlet
area-weighted mean pressure minus the outlet area-weighted mean pressure.
OpenFOAM measures each mean on the boundary faces and supplies the outward
volumetric flux through each patch. A negative inlet flux indicates inflow.
The net outward flow sums those two fluxes. Relative imbalance divides the
magnitude of the net flux by the larger of the two flux magnitudes. A zero
flow through both openings has zero net flux and no relative imbalance.
A result without both named pressure measurements has no pressure drop.

In the fully developed pipe demo, the radius is 5 mm, the length is 0.1 m,
the mean velocity is 0.002 m/s, and the dynamic viscosity is 0.001 Pa·s.
Hagen–Poiseuille gives 0.064 Pa. The measured boundary drop is
0.06398097025 Pa, or 0.030% below theory. The inlet and outlet fluxes are
−1.567502665e−7 and +1.567502665e−7 m³/s. Their sum is zero at the precision
of the solver output.

A uniform inlet adds a developing-flow region. Its boundary drop includes
the entrance loss, and the pressure at the corner where the uniform inlet
meets a no-slip wall is sensitive to the mesh and boundary condition.
In the [version 1 wedge study](held-out-accuracy.md#version-1-wedge), the
gradient from mid-pipe to 90% of its length was 0.10% above the developed
theory. The full inlet-to-outlet drop was 1.07% higher with the uniform
inlet and its original pressure condition. The interior drop, when
available, is a separate measurement.
