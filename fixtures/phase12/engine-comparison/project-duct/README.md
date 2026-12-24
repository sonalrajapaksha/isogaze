# Laminar duct project migration

The 20 mm square duct has a uniform 1 mm/s inlet and stationary walls. Incompressibility requires 0.001 × 0.02 × 0.02 = 4 × 10⁻⁷ m³/s at the outlet. The fixed outlet tolerance is 0.5%. Each solver must also meet the independent 10⁻⁵ mass-balance and convergence thresholds.

Copy the directory to a writable location. Follow the [engine store drill](../../../../docs/pipeline/engine-store.md) to run OpenFOAM, set the Elmer digest and repeat the solve. Both solvers use the same tetrahedral geometry. OpenFOAM evaluates face fluxes and Elmer integrates nodal velocities over the boundary triangles.

The [comparison](comparison.json) records the two verified flow rates and the pressure losses. The latter differ by 17% relative to OpenFOAM on this coarse mesh. Only flow rate has an independent analytic reference here. A pressure prediction needs its own refinement and inlet study. The two discretizations impose the uniform inlet differently at the no-slip edges.
