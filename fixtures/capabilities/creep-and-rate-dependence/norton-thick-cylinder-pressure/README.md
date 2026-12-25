# Thick-walled cylinder under internal pressure with Norton creep (mesh study)

Bailey-Norton plane-strain steady-state creep plus elastic Lame radial displacement at ri=0.05 m: ~2.294e-4 m. Public domain analytical benchmark.

## Transient reference

The stored steady estimate differs from the independently integrated displacement by 1.71% of the stored reference, inside the original 8% limit. This bound applies to this pressure, geometry and time.

Use axisymmetric linear radial elements on [0.05, 0.10] m, plane strain, unit axial length and one radian. At midpoint r of an interval h, the rows of B are (−1/h, 1/h), (1/(2r), 1/(2r)) and (0, 0). With the three-dimensional isotropic normal stiffness C, assemble K = Σ rh Bᵀ C B. Solve K u = f + Σ rh Bᵀ C εᶜ with only f₀ = 50 MPa × 0.05 m. The initial elastic solution gives 23.833333 μm at the bore.

Starting at zero creep strain, evaluate σ = C (B u − εᶜ), s = σ − tr(σ) I / 3 and g = (3/2) A (3 s:s / 2) s. For each step Δt solve once at εᶜ, then solve again at εᶜ + Δt g/2 and use the midpoint rate for the full update. Keep pressure constant over 1,000 s. This integrates stress redistribution including the elastic transient.

| Radial intervals | Time steps | Inner displacement (μm) |
| --- | --- | --- |
| 32 | 1,000 | 233.330882 |
| 64 | 2,000 | 233.372355 |
| 128 | 4,000 | 233.382727 |
| 256 | 8,000 | 233.385320 |

The final successive change is 0.0026 μm. The observed factor of four gives a Richardson remainder estimate of 0.00087 μm. Allowing the full last change as a numerical margin puts the discrepancy from 229.4 μm below 1.74%. This is a numerical convergence estimate for this example.
