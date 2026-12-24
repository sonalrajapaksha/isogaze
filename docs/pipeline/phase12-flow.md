# General laminar flow and natural convection

[Version 3 case model](case-model.md) · [Add an analysis](add-an-analysis.md)

General laminar flow uses OpenFOAM 2412 `simpleFoam`. It reads a closed mesh, sets velocity on the named inlet patches and gauge pressure on the named outlets, and uses no slip on the walls. It reads every patch's signed volume flow and mean pressure. Positive flux is outward. The report compares total resolved inflow with the prescribed inlet flow, sums signed fluxes over all patches, checks the direction at each opening, and checks pressure and velocity convergence.

The Boussinesq natural convection connector uses `buoyantBoussinesqSimpleFoam` with constant kinematic viscosity, Prandtl number and volume expansion. Gravity is a vector in m/s². Each wall has a velocity condition and either a fixed temperature or zero heat flux. The connector refuses an expansion coefficient times the modeled temperature range above 0.1. For each isothermal wall it evaluates the integrated temperature gradient from adjacent cell centres and reports the hot-wall Nusselt number for the declared reference length and temperature difference. This wall gradient estimate requires a mesh study.

The [four-port cross](../../fixtures/capabilities/laminar-flow-general/symmetric-four-port-cross/README.md) connects both inlets and outlets in one volume. It checks the flow split using conservation and reflection symmetry. The [de Vahl Davis cases](../../fixtures/capabilities/natural-convection/README.md) include version 3 input at Rayleigh numbers 1,000 and 10,000. Their hot-wall Nusselt numbers have published reference values. The fixture also retains the published velocity references for future quantity checks.

Generate an OpenFOAM mesh with `isogaze mesh <fixture>/mesh.json --export <new-directory>`. Then solve with `isogaze solve <fixture>/case.json --mesh <new-directory>/constant/polyMesh --out <new-result>`. A structured comparison can instead build `constant/polyMesh` from the fixture's `blockMeshDict` using OpenFOAM 2412, then run the same Isogaze solve command. The front and back of the cavity use slip and adiabatic conditions to represent the two-dimensional benchmark in an extruded domain.

The connector accepts a single homogeneous fluid body. The steady-flow scope excludes moving walls and body forces. The natural convection connector reports Nusselt number and heat flow. The independent reference runs and mesh studies determine the supported range.
