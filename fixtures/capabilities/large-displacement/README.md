# Capability: `large-displacement`

Geometrically nonlinear static elasticity (large displacements and finite rotations, small strains).

## Declared valid range

- **Physics:** Static equilibrium in the deformed configuration (`NLGEOM`), finite rotations up to $\pi/2\text{ rad}$, small engineering strains ($< 1\%$), isotropic linear elastic constitutive law.
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 200]\text{ GPa}$, $\nu \in [0.30, 0.34]$.
- **Geometry:** Slender cantilever strips ($L/h \ge 100$) under uniformly distributed transverse dead loads and dead tip forces (vertical and inclined).

## Not covered by these cases

- **Shapes:** 1D truss bars, cables/membranes, thin shells, and arch/snap-through structures (truss and cable elements are explicitly out of scope).
- **Loads & physics:** Follower loads, end moments, contact, and snap-through/arc-length instability.
- **Materials:** Hyperelastic rubbers, finite-strain plasticity, and materials outside $E \in [68.9, 200]\text{ GPa}$.
- **Ranges:** Large strains ($> 1\%$) and rotations exceeding $\pi/2\text{ rad}$ in the known set.

## Mesh study specification

Refine mesh across three levels ($h_0, h_0/2, h_0/4$) and verify load-step convergence (halving maximum load increment $\Delta \lambda$).
- Expected spatial convergence order: $p \approx 2$ for linear elements, $p \approx 4$ for quadratic elements.

Quadratic elements with 10, 20 and 40 elements along the strip, two across the width and one through the thickness for the tip-force checks. The first version of the meshes had a single row of elements. CalculiX did not converge on it with reduced integration, and with full integration the deflection was up to 6 % too small. Isogaze now refuses such a mesh in a nonlinear step. The tolerances did not change.

The [preregistered mesh study](cantilever-opposing-dead-loads/README.md) refines all three dimensions of a strip under opposing loads. The decision uses the order of successive differences in vertical tip displacement.

## Seeded mistakes that checks must flag

1. **Geometric nonlinearity disabled (`NLGEOM` off):** Linear static solve predicts wildly incorrect arc length and tip deflection (e.g. $u_x = 0$ on cantilever elastica); verification must flag the mismatch and length-conservation violation.
2. **Follower vs. dead load mismatch:** Applying a follower force instead of a dead vertical force on the cantilever elastica changes tip deflection by $>15\%$.
3. **Full load in one increment:** A single increment does not show whether the path matters. Isogaze refuses a largest increment above 0.5.
4. **Element inversion / severe distortion:** Distorted elements with negative Jacobian must be flagged and refused.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `cantilever-uniform-dead-load` | Slender strip | Steel | SI (m, Pa, N·m) | Tip $u_x$, $u_y$ (uniform dead load) |
| `cantilever-elastica-tip-force` | Slender beam | Al 6061-T6 | SI (m, Pa, N) | Tip $u_x$, $u_y$ ($\alpha=3$) |
| `cantilever-elastica-titanium-alpha4` | Slender strip | Titanium | mm-MPa-N | Tip $u_x$, $u_y$ ($\alpha=4$) |
| `cantilever-elastica-brass-inclined30` | Slender strip | Brass | SI (m, Pa, N) | Tip $u_x$, $u_y$ ($30^\circ$ load, $\alpha=2.5$) |
| `cantilever-inclined-tip-force` | Slender strip | Copper | US customary -> SI | Tip $u_x$, $u_y$ ($45^\circ$ load, $\alpha=2$) |
| `cantilever-opposing-dead-loads` | Steel strip | Steel | SI (m, Pa, N) | Mean tip displacement with opposing uniform and end loads |

## Declared kind

- **Equations:** `nonlinear-static-elasticity-nlgeom`
- **Step type:** `static-nlgeom`
- **Element family:** `C3D20R`
- **Mesh study case:** `cantilever-opposing-dead-loads` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-nlgeom-disabled`, `mistake-excessive-single-step`, `mistake-follower-load-mismatch`

## Opposing loads trial record

The registry worker ran the entire folder at 2026-12-24T08:40:51Z before learning of the reservation. That is the single registered trial. Commit `bf2f5f44` fixed the inputs and commit `59d4b4c2` recorded them with no intervening change to the case. The first run used the previous solver defaults. The registration assumed a nonlinear residual target of 10⁻⁴, which became explicit only with the subsequent moment balance change.

The examiner repeated the same case once at 2026-12-24T09:06:40Z on build `24477987` with the 10⁻⁴ residual setting and moment checks. Both records have case digest `c82d7202a1a2abb866805b040f90565f0004a69c673ba246f8ed7d2b02dcea8f`. The registry retains the first record.

| Run | Mean vertical tip displacement at 80 mm, m | 40 mm, m | 20 mm, m | Fine horizontal displacement, m | Observed order |
| --- | ---: | ---: | ---: | ---: | ---: |
| First trial | -0.1273474166666666 | -0.12708212500000005 | -0.12703692708333322 | -0.026944846874999977 | 2.55325 |
| Repeat after solver change | -0.1273474166666666 | -0.12708212500000005 | -0.12703692708333322 | -0.026944846874999977 | 2.55325 |

The three vertical means and both fine-grid displacements agree exactly at reported precision. Successive differences decrease by a factor of 5.87, above the registered minimum of 2^1.5. Both fine-grid comparisons pass the original 2% bounds.
