# General laminar flow and natural convection

[Version 3 case model](case-model.md) · [Add an analysis](add-an-analysis.md) · [Flat plate benchmark](flat-plate.md)

General laminar flow uses OpenFOAM 2412 `simpleFoam`. It reads a closed mesh, sets velocity on the named inlet patches and gauge pressure on the named outlets, and applies the declared conditions on the walls. It reads every patch's signed volume flow and mean pressure. Positive flux is outward. The report compares total resolved inflow with the prescribed inlet flow, sums signed fluxes over all patches, checks the direction at each opening, and checks pressure and velocity convergence.

The Boussinesq natural convection connector uses `buoyantBoussinesqSimpleFoam` with constant kinematic viscosity, Prandtl number and volume expansion. Gravity is a vector in m/s². Each wall has a velocity condition and either a fixed temperature or zero heat flux. The connector refuses an expansion coefficient times the modeled temperature range above 0.1. For each isothermal wall it evaluates the integrated temperature gradient from adjacent cell centres and reports the hot-wall Nusselt number for the declared reference length and temperature difference. This wall gradient estimate requires a mesh study.

The [four-port cross](../../fixtures/capabilities/laminar-flow-general/symmetric-four-port-cross/README.md) connects both inlets and outlets in one volume. It checks the flow split using conservation and reflection symmetry. The [de Vahl Davis cases](../../fixtures/capabilities/natural-convection/README.md) include version 3 input at Rayleigh numbers 1,000 and 10,000. The benchmark cases at Rayleigh numbers 100,000 and 1,000,000 and the stably stratified conduction case also have version 3 inputs and reference values. The fixture also retains the published velocity references for future quantity checks.

Generate an OpenFOAM mesh with `isogaze mesh <fixture>/mesh.json --export <new-directory>`. Then solve with `isogaze solve <fixture>/case.json --mesh <new-directory>/constant/polyMesh --out <new-result>`. A structured comparison can instead build `constant/polyMesh` by placing the fixture's `blockMeshDict` and the [mesh control dictionary](../../fixtures/phase12/flow-block-controlDict) in `system/` and running `blockMesh` from OpenFOAM 2412, then run the same Isogaze solve command. The front and back of the cavity use slip and adiabatic conditions to represent the two-dimensional benchmark in an extruded domain.

The connector accepts a single homogeneous fluid body. Steady flow supports stationary, slip, translating and rotating walls. Translating and rotating wall velocities must be tangent to the mesh faces. The built-in annulus can be solved directly from its version 1 mesh document. The natural convection connector reports Nusselt number and heat flow. The independent reference runs and mesh studies determine the supported range.

## First reference runs

The OpenFOAM 2412 Docker route passed the four-port cross. Each outlet gave 4.999999999 × 10⁻⁷ m³/s against 5 × 10⁻⁷ m³/s.

The first 40 × 40 cavity runs gave Nusselt numbers 1.118680 and 2.257024 at Rayleigh numbers 1,000 and 10,000. Both met their fixed reference tolerances and heat-balance checks. Their convergence reports flagged the normalized transverse velocity residual. The largest transverse velocity was below 1.5 × 10⁻¹⁹ m/s, with in-plane peaks above 0.0038 m/s.

Flow and convection use the same velocity test. The solver must finish the requested iterations and report a normal exit. Pressure and any temperature equation retain the 10⁻⁵ residual limit. Each velocity component reaching 0.1% of the imposed or buoyant velocity scale must meet the residual limit. For a smaller component the maximum cellwise change over the last two iterations must be within 10⁻⁵ of that scale. The comparison uses the physical speed even when the solution is stationary.

Both cavity cases passed after applying that check. The Nusselt values and heat imbalances were reproduced. The relative heat imbalances were 1.80 × 10⁻⁴ at Rayleigh number 1,000 and 3.49 × 10⁻⁵ at Rayleigh number 10,000. The verified runs used the 40 × 40 one-layer hexahedral meshes.

## General laminar flow results

All five version 3 references passed using the pinned Docker route and their `blockMeshDict` files. The three rectangular ducts gave pressure drops of 0.662995 Pa, 0.411361 Pa and 0.357897 Pa for width-to-height ratios of one, two and three. Each tee outlet gave 2.5 × 10⁻⁷ m³/s. The large-Reynolds-number inlet was refused, the viscosity-unit mistake failed the pressure reference, and the missing-pressure-outlet case was refused before launch.

For the aspect-ratio-two duct, the analytic pressure drop is 0.41979751594341896 Pa. The 12, 24 and 48 cell cross-section refinements use the same inlet and fluid. The coarsest misses the fixed 3% limit. The finest has 0.534% error.

| Cells | Pressure drop (Pa) | Absolute error (Pa) | Order from previous mesh |
| --- | --- | --- | --- |
| 12 × 12 × 6 | 0.38963291160 | 0.03016460434 | |
| 24 × 24 × 12 | 0.41136112736 | 0.00843638858 | 1.84 |
| 48 × 48 × 24 | 0.41755796464 | 0.00223955130 | 1.91 |

The finest solve took about 301 seconds under a ten-minute limit. The [refined circular pipe](../../fixtures/phase12/engine-comparison/pipe-refined.json) gave 0.323713 Pa against the Hagen–Poiseuille value of 0.32 Pa, an error of 1.16% at a 3% tolerance.

## Cavity resolution results

For the side-heated cavity at Rayleigh number 1,000, use the same block dictionary and change both in-plane cell counts. All three runs passed. Orders use the difference from the published Nusselt number 1.118.

| In-plane cells | Nusselt number | Absolute error | Order from previous mesh |
| --- | --- | --- | --- |
| 10 × 10 | 1.130380469 | 0.012380469 | |
| 20 × 20 | 1.121374570 | 0.003374570 | 1.88 |
| 40 × 40 | 1.118679544 | 0.000679544 | 2.31 |

The 80 × 80 resolution run reached the 30-second limit. The excessive temperature range, zero gravity and missing wall heat condition cases were all refused.

For Rayleigh numbers 100,000 and 1,000,000, the original 80 × 80 and 120 × 120 runs reached the 30-second limit. Runs on 40 × 40 completed with Nusselt numbers 4.610450 and 9.388375, outside the 2% reference tolerances. Shorter runs on meshes of 48 × 48 and 80 × 80 met the reference tolerances with Nusselt numbers 4.579411 and 8.671259, and failed the convergence checks. The stably stratified solution gave Nusselt number 0.999756 against 1 and also failed the convergence check. Its peak speed component was 2.76 × 10⁻¹⁰ m/s.

## Rotating annulus

The [rotating annular Couette case](../../fixtures/capabilities/laminar-flow-general/rotating-annular-couette/README.md) gave 0.08546534 Pa against 0.08688100 Pa, a 1.63% error at a fixed 3% tolerance. The 144 × 52 × 1 mesh took 195 seconds using relaxation factors of 0.2 for pressure and 0.82 for velocity. The 176 × 72 × 1 trial had an initial x-velocity residual of 1.32 × 10⁻⁵ after 6,700 iterations and failed. The translating-wall case gave 40.08843 Pa against 40 Pa. The symmetric tee sent 2.5 × 10⁻⁷ m³/s to each outlet. All three use the shared component check.

## Extended cavity verification

The graded Rayleigh 100,000 and 1,000,000 cavities passed both the reference and convergence checks. Their Nusselt numbers were 4.521775 and 8.838850, within 0.062% and 0.442% of the published values. The runs took 184 and 143 seconds. The 120 × 120 conjugate-gradient trial at Rayleigh 1,000,000 reached the five-minute limit. The passing 96 × 96 mesh used wall grading and GAMG. The equation and verification tolerances stayed fixed.

The stably stratified cavity passed with a Nusselt number of 0.999756. The maximum change in velocity divided by the buoyancy speed was about 5.95 × 10⁻¹¹. The water correlation case at Prandtl number 7 gave 2.3252 against 2.5806 and exceeded its 8% tolerance. The recorded Level 2 range covers the tested air enclosures.


## Published comparisons

The [natural convection ledger](../../fixtures/capabilities/natural-convection/evidence.json) covers the four air cavities and the stable conduction limit. The [duct ledger](../../fixtures/capabilities/laminar-flow-general/evidence.json) covers five rectangular sections. The registry found all three seeded errors in each suite. Both suites reached Level 2 in the documented ranges. The translating wall and symmetric cross also passed their direct checks.

The same velocity check also passed the previously authored 3:1 duct and three-port tee. These cases supplied additional runs outside the five-case duct series. The [square duct migration](../../fixtures/phase12/engine-comparison/project-duct/README.md) checks the pressure loss on two engines with the same tetrahedra at each resolution.

## Independent measurements

The five Level 2 duct cases each compare a solved inlet-to-outlet pressure loss with the integrated rectangular Poiseuille series. Each sets the inlet speed and one outlet pressure. The inlet pressure is free. The errors for width-to-height ratios 1, 1.5, 2, 2.5 and 4 were 2.915%, 2.197%, 0.533%, 1.803% and 1.753%, respectively, at a 3% limit.

The registry excludes flux at a prescribed velocity inlet and the total flux at the sole pressure outlet of a closed incompressible duct from reference and refinement credit. A split between two pressure outlets remains a prediction. Pressure differences between two prescribed pressures and regional temperatures or heat flows imposed at the measured boundary are also excluded. The solver retains the original boundary, continuity and expected-value checks.

## Built pipe wedge

A `pipe_wedge` mesh is a 5° sector that OpenFOAM's `blockMesh` builds from the sizes in the mesh request. The two sector faces meet on the axis, so the cells there have edges without length. Isogaze accepts this only for a mesh that it builds as a pipe wedge. `checkMesh` measures the cells during the run and `cfd.mesh-quality` judges them. A solid mesh with such an edge is refused as before. An exported flow mesh with such an edge is refused when it is read. Before this change it was accepted.

Pressure drops are read from the patches. Volume flows are scaled from the sector to the whole pipe. The report has the checks of a version 1 pipe, and also compares the expected values of the case and checks its materials.


## Small temperature differences and steady outputs

In the Ra = 1000 square cavity, multiplying all lengths by five and dividing the imposed temperature difference by 125 preserves Ra, Pr and the number of cells. The wall gradient is sensitive to rounding because it subtracts two near-equal temperatures. For the 0.1 m cavity the wall difference is 0.00969117457 K. At 300 K one binary32 step is 0.00003052 K. The first wall-to-centre difference is only about 0.000136 K.

Before changing the equations, I ran the public 40 × 40 cavity in OpenFOAM 2412 with the original 300 K reference and 14 significant digits written. These are hot-wall mean Nusselt numbers from the ASCII fields, the sum of local continuity errors in that SIMPLE step and the linear iteration counts. The two pressure columns correspond to the pressure solve and its nonorthogonal correction.

| Step | Mean Nu | Local continuity | Ux, Uy, Uz, T | Pressure iterations |
|---:|---:|---:|---|---|
| 200 | 1.12775344 | 2.653e-10 | 1, 1, 1, 1 | 47, 21 |
| 600 | 1.11013274 | 1.522e-11 | 1, 1, 1, 1 | 49, 17 |
| 1000 | 1.11861714 | 2.993e-13 | 1, 1, 1, 1 | 48, 20 |
| 1200 | 1.11870984 | 1.011e-13 | 1, 1, 1, 1 | 41, 17 |
| 1800 | 1.11872202 | 1.140e-13 | 1, 1, 1, 1 | 28, 30 |
| 2400 | 1.11872446 | 6.316e-14 | 1, 1, 1, 1 | 18, 1 |

At step 1000 the original read path rounded the field to binary32 before calculating wall flux, giving 1.109762. At steps 752, 814, 876, 938 and 1000 with 12 output digits that path gave 1.103464, 1.103464, 1.109762, 1.109762 and 1.109762. The range is 0.568%, exceeding the 0.5% stability allowance even though the last two values agree. The pressure and temperature equations solved for the same number of iterations to within a few pressure corrections with the reference removed. The larger long-run drift seen in another box did not reproduce in the double-precision fields here.

The reader keeps uniform and nonuniform temperature fields in binary64 through every sampled wall integral. OpenFOAM now advances T − Tref in kelvin, with zero buoyancy reference and each prescribed wall shifted by Tref. The wall integral uses the same offset. Only the displayed temperature field has Tref added back. Read both uniform and nonuniform OpenFOAM temperature fields as binary64 for every wall integral and each history sample. The stored display fields use binary32 after the heat calculation. The solver tolerances and relaxation factors are unchanged. A repeat with the same air properties, reference 300 K and 1200 iterations gave:

| Side (m) | Wall difference (K) | Mean Nu |
|---:|---:|---:|
| 0.02 | 1.2113968213 | 1.118709834412 |
| 0.05 | 0.0775293966 | 1.118709834420 |
| 0.1 | 0.0096911746 | 1.118709834412 |

The relative spread is below 0.000000001%, within the 0.2% similarity requirement. Reproduce the third size from the [small-difference case](../../fixtures/capabilities/natural-convection/small-temperature-difference-ra1e3/README.md) by scaling the mesh, output length and wall difference together.

For each requested OpenFOAM pressure drop, Nusselt number or wall heat flow, `flow.output-settled` samples the final iteration and four preceding iterations spaced by floor(iterations / 16). Divide the largest minus the smallest reading by the largest absolute reading. For pressure drops only, the denominator is at least one millionth of the difference between the highest and lowest final patch means. This keeps rounding on two equal inlets from dominating a zero drop and cancels the gauge pressure. Five zero readings have zero spread. The check fails when the spread exceeds one quarter of the requested relative accuracy, or the five samples are unavailable. It uses the pressure difference of simultaneous patch means, so a common pressure shift cancels. The five values are retained in `output_history`. The [600-iteration case](../../fixtures/capabilities/natural-convection/mistake-unsettled-heat-transfer/README.md) has no reference and fails this check. A steady bias still requires a mesh study or independent physical check.

## Pressure loss at a uniform inlet

A uniform velocity profile changes abruptly to zero at a shared no-slip edge. Pressure there is singular. OpenFOAM reports a warning for each pressure difference using that inlet plane. A capability mesh study covers only the output it refines. A standalone solve carries no study evidence. Elmer refuses that pressure output even with a study. Use a fully developed inlet or measure between sections away from the inlet. Flow-rate outputs and slip walls alone do not trigger this restriction.

### Precision of a pressure difference inside a duct

The uniform-inlet pipe reports a pressure difference from a section two hydraulic diameters downstream. The former calculation used the display field, which stores the pressure in binary32. In a linear-gradient test, shifting both ends by 100000 m²/s² moved the reported drop from 101.056 to 101.548 Pa. The reader now integrates the original OpenFOAM pressure in binary64 using the centres and volumes of the solver cells. The regression repeats the shift and requires agreement within 0.1%. The pressure at the outlet comes from the reported area mean. A missing field leaves the optional interior measurement unavailable.

On the version 1 pipe wedge, axial cells run fastest in the OpenFOAM block. The sample at axial index i is centred at (i + ½) Δx. Ring j has volume proportional to (j + 1)² − j² = 2j + 1, so the common wedge angle and cell length cancel in the weighted fit. The [phase 6 pipe](../../fixtures/phase06/pipe.json) measured 0.307266 Pa from 0.020 m inside the duct to its outlet.

The OpenFOAM patch pressure and the two successive velocity fields already parse as binary64. CalculiX temperature frames and Elmer heat-balance integration also use binary64 arithmetic. The accuracy of written solver data still bounds the precision of those measurements.

### Outlet pressure reference

OpenFOAM solves steady incompressible pressure relative to the first prescribed outlet. All other outlet values are shifted by that same kinematic pressure, preserving pressure differences. The reader restores the requested gauge on patch means and on the displayed pressure field. The five pressure-loss samples use differences of simultaneous means in the solver gauge. With a closed cavity the pressure reference remains zero.

A second test used the water-pipe fixture with a uniform inlet on 5024 prism cells. Changing the outlet gauge from 0 to 1000000 Pa previously produced a false initial pressure jump and failed continuity and residual checks. After subtracting the outlet reference, the two interior drops were both 0.05130358946 Pa. The two inlet-to-outlet differences were 0.08214190748 and 0.08214190742 Pa. The returned outlet mean was 1000000 Pa and both runs passed the residual and mass-balance checks.
