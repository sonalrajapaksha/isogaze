# Capability: `large-displacement`

Geometrically nonlinear static elasticity (large displacements and finite rotations, small strains).

## Declared valid range

- **Physics:** Static equilibrium in the deformed configuration (`NLGEOM`), finite rotations up to $\sim 1.2\text{ rad}$, small engineering strains ($< 1\%$), isotropic linear elastic constitutive law.
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 200]\text{ GPa}$, $\nu \in [0.30, 0.34]$.
- **Geometry:** Slender cantilever strips ($L/h \ge 100$) under dead tip forces (vertical and inclined).

## Not covered by these cases

- **Shapes:** 1D truss bars, cables/membranes, thin shells, and arch/snap-through structures (truss and cable elements are explicitly out of scope).
- **Loads & physics:** Concentrated end bending moments (pending `moment` condition), follower pressures/forces, contact, and snap-through/arc-length instability.
- **Materials:** Hyperelastic rubbers, finite-strain plasticity, and materials outside $E \in [68.9, 200]\text{ GPa}$.
- **Ranges:** Large strains ($> 1\%$) and rotations exceeding $1.2\text{ rad}$.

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
| `cantilever-elastica-steel-alpha1p5` | Slender strip | Steel | SI (m, Pa, N) | Tip $u_x$, $u_y$ ($\alpha=1.5$) |
| `cantilever-elastica-tip-force` | Slender beam | Al 6061-T6 | SI (m, Pa, N) | Tip $u_x$, $u_y$ ($\alpha=3$) |
| `cantilever-elastica-titanium-alpha4` | Slender strip | Titanium | mm-MPa-N | Tip $u_x$, $u_y$ ($\alpha=4$) |
| `cantilever-elastica-brass-inclined30` | Slender strip | Brass | SI (m, Pa, N) | Tip $u_x$, $u_y$ ($30^\circ$ load, $\alpha=2.5$) |
| `cantilever-inclined-tip-force` | Slender strip | Copper | US customary -> SI | Tip $u_x$, $u_y$ ($45^\circ$ load, $\alpha=2$) |

## Declared kind

- **Equations:** `nonlinear-static-elasticity-nlgeom`
- **Step type:** `static-nlgeom`
- **Element family:** `C3D20R`
- **Mesh study case:** `cantilever-elastica-tip-force` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-nlgeom-disabled`, `mistake-excessive-single-step`, `mistake-follower-load-mismatch`
