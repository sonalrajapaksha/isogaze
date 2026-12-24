# Capability: `large-displacement`

Geometrically nonlinear static elasticity (large displacements and finite rotations, small strains).

## Declared valid range

- **Physics:** Static equilibrium in the deformed configuration (`NLGEOM`), finite rotations up to $\pi\text{ rad}$, engineering strains below $2\%$, isotropic linear elastic constitutive law.
- **Materials:** $E \in [1\text{ GPa}, 500\text{ GPa}]$, $\nu \in [0.0, 0.45]$.
- **Geometry:** Slender strips/beams ($L/h \ge 100$), shallow trusses, and axially restrained tension members/cables where geometric nonlinearity changes deflections by $>20\%$ relative to small-displacement linear theory.

## Mesh study specification

Refine mesh across three levels ($h_0, h_0/2, h_0/4$) and verify load-step convergence (halving maximum load increment $\Delta \lambda$).
- Expected spatial convergence order: $p \approx 2$ for linear elements, $p \approx 4$ for quadratic elements.

## Seeded mistakes that checks must flag

1. **Geometric nonlinearity disabled (`NLGEOM` off):** Linear static solve predicts wildly incorrect arc length and tip deflection (e.g. $u_x = 0$ on cantilever elastica); verification must flag the mismatch and length-conservation violation.
2. **Follower vs. dead load mismatch:** Applying a follower force instead of a dead vertical force on the cantilever elastica changes tip deflection by $>15\%$.
3. **Excessive load step causing non-convergence or wrong branch:** Single full-load increment without arc-length/substepping diverges or misses equilibrium on the two-bar truss.
4. **Element inversion / severe distortion:** Distorted elements with negative Jacobian must be flagged and refused.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `cantilever-elastica-tip-moment` | Slender strip | Steel | SI (m, Pa, N·m) | Tip $u_x$, $u_y$, $\theta$ (quarter-circle) |
| `cantilever-elastica-tip-force` | Slender beam | Al 6061-T6 | SI (m, Pa, N) | Tip $u_x$, $u_y$, $\theta$ ($\alpha=3$) |
| `two-bar-von-mises-truss` | Shallow 2-bar truss | Titanium | mm-MPa-N | Vertical deflection at $0.5 P_{\text{snap}}$ |
| `axially-restrained-cable-uniform-load` | Taut slender rod/cable | Steel | SI (m, Pa, N/m) | Midspan sag and axial tension |
| `cantilever-inclined-tip-force` | Slender strip | Copper | US customary -> SI | Tip $u_x$, $u_y$ ($45^\circ$ load, $\alpha=2$) |

## Declared kind

- **Equations:** `nonlinear-static-elasticity-nlgeom`
- **Step type:** `static-nlgeom`
- **Element family:** `C3D20R`
- **Mesh study case:** `cantilever-elastica-tip-force` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-nlgeom-disabled`, `mistake-excessive-single-step`, `mistake-follower-load-mismatch`
