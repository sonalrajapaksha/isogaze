# General laminar flow and natural convection

[Version 3 case model](case-model.md) · [Add an analysis](add-an-analysis.md)

General laminar flow uses OpenFOAM 2412 `simpleFoam`. It reads a closed mesh, sets velocity on the named inlet patches and gauge pressure on the named outlets, and applies the declared conditions on the walls. It reads every patch's signed volume flow and mean pressure. Positive flux is outward. The report compares total resolved inflow with the prescribed inlet flow, sums signed fluxes over all patches, checks the direction at each opening, and checks pressure and velocity convergence.

The Boussinesq natural convection connector uses `buoyantBoussinesqSimpleFoam` with constant kinematic viscosity, Prandtl number and volume expansion. Gravity is a vector in m/s². Each wall has a velocity condition and either a fixed temperature or zero heat flux. The connector refuses an expansion coefficient times the modeled temperature range above 0.1. For each isothermal wall it evaluates the integrated temperature gradient from adjacent cell centres and reports the hot-wall Nusselt number for the declared reference length and temperature difference. This wall gradient estimate requires a mesh study.

The [four-port cross](../../fixtures/capabilities/laminar-flow-general/symmetric-four-port-cross/README.md) connects both inlets and outlets in one volume. It checks the flow split using conservation and reflection symmetry. The [de Vahl Davis cases](../../fixtures/capabilities/natural-convection/README.md) include version 3 input at Rayleigh numbers 1,000 and 10,000. The benchmark cases at Rayleigh numbers 100,000 and 1,000,000 and the stably stratified conduction case also have version 3 inputs and reference values. The fixture also retains the published velocity references for future quantity checks.

Generate an OpenFOAM mesh with `isogaze mesh <fixture>/mesh.json --export <new-directory>`. Then solve with `isogaze solve <fixture>/case.json --mesh <new-directory>/constant/polyMesh --out <new-result>`. A structured comparison can instead build `constant/polyMesh` by placing the fixture's `blockMeshDict` and the [mesh control dictionary](../../fixtures/phase12/flow-block-controlDict) in `system/` and running `blockMesh` from OpenFOAM 2412, then run the same Isogaze solve command. The front and back of the cavity use slip and adiabatic conditions to represent the two-dimensional benchmark in an extruded domain.

The connector accepts a single homogeneous fluid body. Steady flow supports stationary, slip, translating and rotating walls. Translating and rotating wall velocities must be tangent to the mesh faces. The built-in annulus can be solved directly from its version 1 mesh document. The natural convection connector reports Nusselt number and heat flow. The independent reference runs and mesh studies determine the supported range.

## First reference runs

The OpenFOAM 2412 Docker route passed the four-port cross. Each outlet gave 4.999999999 × 10⁻⁷ m³/s against 5 × 10⁻⁷ m³/s.

The first 40 × 40 cavity runs gave Nusselt numbers 1.118680 and 2.257024 at Rayleigh numbers 1,000 and 10,000. Both met their fixed reference tolerances and heat-balance checks. Their convergence reports flagged the normalized transverse velocity residual. The largest transverse velocity was below 1.5 × 10⁻¹⁹ m/s, with in-plane peaks above 0.0038 m/s.

The convergence check now exempts a transverse component only when the mesh has exactly one layer between two adiabatic slip planes, gravity is tangent to those planes, and the measured ratio of transverse to peak velocity is at most 64 times double-precision machine epsilon. The active equations still use the 10⁻⁵ residual limit, and the reference Nusselt tolerance is 2%.

Both cavity cases passed after applying that check. The Nusselt values and heat imbalances were reproduced. The relative heat imbalances were 1.80 × 10⁻⁴ at Rayleigh number 1,000 and 3.49 × 10⁻⁵ at Rayleigh number 10,000. The verified runs used the 40 × 40 one-layer hexahedral meshes.

## General laminar flow results

All five version 3 references passed using the pinned Docker route and their `blockMeshDict` files. The three rectangular ducts gave pressure drops of 0.662995 Pa, 0.411361 Pa and 0.357897 Pa for width-to-height ratios of one, two and three. Each tee outlet gave 2.5 × 10⁻⁷ m³/s. The large-Reynolds-number inlet was refused, the viscosity-unit mistake failed the pressure reference, and the missing-pressure-outlet case was refused before launch.

For the aspect-ratio-two duct, the analytic pressure drop is 0.41979751594341896 Pa. Change the cell count in the same block dictionary and hold the case and boundary conditions fixed. The coarse and intermediate runs exceeded the 3% reference tolerance. The errors approached the reference with the expected second-order trend.

| Cells | Pressure drop (Pa) | Absolute error (Pa) | Order from previous mesh |
| --- | --- | --- | --- |
| 12 × 12 × 6 | 0.38963291160 | 0.03016460434 | |
| 18 × 18 × 9 | 0.40533034352 | 0.01446717242 | 1.81 |
| 24 × 24 × 12 | 0.41136112736 | 0.00843638858 | 1.87 |

The 36 × 36 × 18 run reached the 30-second limit. These results are for the structured meshes.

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

The pinned Docker route passed the [rotating annular Couette case](../../fixtures/capabilities/laminar-flow-general/rotating-annular-couette/README.md). The radial pressure rise was 0.082070 Pa against 0.086881 Pa from the analytic velocity profile, a 5.54% difference against the fixed 10% tolerance. The one-layer mesh had slip end faces. The connector checks the pressure and in-plane velocity residuals. It exempts the transverse residual only with zero prescribed transverse velocity and a measured component within 64 times double-precision machine epsilon of the peak velocity. The seeded wall motion across its fixed mesh faces was refused before launching OpenFOAM.

## Extended cavity verification

The graded Rayleigh 100,000 and 1,000,000 cavities passed both the reference and convergence checks. Their Nusselt numbers were 4.521775 and 8.838850, within 0.062% and 0.442% of the published values. The runs took 184 and 143 seconds. The 120 × 120 conjugate-gradient trial at Rayleigh 1,000,000 reached the five-minute limit. The passing 96 × 96 mesh used wall grading and GAMG. The equation and verification tolerances stayed fixed.

The stably stratified cavity passed with a Nusselt number of 0.999756. For a verified enclosure with uniform hot and cold plates perpendicular to gravity, hot above cold and all remaining walls adiabatic and aligned with gravity, the velocity convergence check uses the peak component bound divided by the buoyancy speed `sqrt(g β ΔT H)`. Pressure and temperature still use their reported residuals. The three dimensionless results use the same 10⁻⁵ limits. The water correlation case at Prandtl number 7 gave 2.3252 against 2.5806 and exceeded its 8% reference tolerance.
