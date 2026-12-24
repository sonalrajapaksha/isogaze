# General laminar flow and natural convection

[Version 3 case model](case-model.md) · [Add an analysis](add-an-analysis.md)

General laminar flow uses OpenFOAM 2412 `simpleFoam`. It reads a closed mesh, sets velocity on the named inlet patches and gauge pressure on the named outlets, and uses no slip on the walls. It reads every patch's signed volume flow and mean pressure. Positive flux is outward. The report compares total resolved inflow with the prescribed inlet flow, sums signed fluxes over all patches, checks the direction at each opening, and checks pressure and velocity convergence.

The Boussinesq natural convection connector uses `buoyantBoussinesqSimpleFoam` with constant kinematic viscosity, Prandtl number and volume expansion. Gravity is a vector in m/s². Each wall has a velocity condition and either a fixed temperature or zero heat flux. The connector refuses an expansion coefficient times the modeled temperature range above 0.1. For each isothermal wall it evaluates the integrated temperature gradient from adjacent cell centres and reports the hot-wall Nusselt number for the declared reference length and temperature difference. This wall gradient estimate requires a mesh study.

The [four-port cross](../../fixtures/capabilities/laminar-flow-general/symmetric-four-port-cross/README.md) connects both inlets and outlets in one volume. It checks the flow split using conservation and reflection symmetry. The [de Vahl Davis cases](../../fixtures/capabilities/natural-convection/README.md) include version 3 input at Rayleigh numbers 1,000 and 10,000. The benchmark cases at Rayleigh numbers 100,000 and 1,000,000 and the stably stratified conduction case also have version 3 inputs and reference values. The fixture also retains the published velocity references for future quantity checks.

Generate an OpenFOAM mesh with `isogaze mesh <fixture>/mesh.json --export <new-directory>`. Then solve with `isogaze solve <fixture>/case.json --mesh <new-directory>/constant/polyMesh --out <new-result>`. A structured comparison can instead build `constant/polyMesh` by placing the fixture's `blockMeshDict` and the [mesh control dictionary](../../fixtures/phase12/flow-block-controlDict) in `system/` and running `blockMesh` from OpenFOAM 2412, then run the same Isogaze solve command. The front and back of the cavity use slip and adiabatic conditions to represent the two-dimensional benchmark in an extruded domain.

The connector accepts a single homogeneous fluid body. The steady-flow scope covers stationary walls and boundary-driven flow. The natural convection connector reports Nusselt number and heat flow. The independent reference runs and mesh studies determine the supported range.

## First reference runs

The OpenFOAM 2412 Docker route passed the four-port cross. Each outlet gave 4.999999999 × 10⁻⁷ m³/s against 5 × 10⁻⁷ m³/s.

The first 40 × 40 cavity runs gave Nusselt numbers 1.118680 and 2.257024 at Rayleigh numbers 1,000 and 10,000. Both met their fixed reference tolerances and heat-balance checks. Their convergence reports flagged the normalized transverse velocity residual. The largest transverse velocity was below 1.5 × 10⁻¹⁹ m/s, with in-plane peaks above 0.0038 m/s.

The convergence check now exempts a transverse component only when the mesh has exactly one layer between two adiabatic slip planes, gravity is tangent to those planes, and the measured ratio of transverse to peak velocity is at most 64 times double-precision machine epsilon. The active equations still use the 10⁻⁵ residual limit, and the reference Nusselt tolerance is 2%.

Both cavity cases passed after applying that check. The Nusselt values and heat imbalances were reproduced. The relative heat imbalances were 1.80 × 10⁻⁴ at Rayleigh number 1,000 and 3.49 × 10⁻⁵ at Rayleigh number 10,000. The verified runs used the 40 × 40 one-layer hexahedral meshes.
