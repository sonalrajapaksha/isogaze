# Capability: `laminar-flow-general`

Steady incompressible Newtonian laminar flow with velocity inlets, gauge pressure outlets, and stationary or moving walls. The known cases include branching ducts and an annulus.

## Declared valid range

- **Physics:** Steady incompressible Newtonian Navier-Stokes equations, constant $\rho$ and $\mu$, no turbulence model, isothermal.
- **Reynolds number:** The duct examples cover laminar inlet flow. The annular Couette case covers a closed rotating flow.
- **Fluids:** One Newtonian liquid or gas per case.
- **Boundary conditions:** Uniform or fully developed velocity inlets, fixed gauge pressure outlets, and stationary no-slip, slip, translating or rotating walls.

## Not covered by these cases

- Curved bends, sudden expansions and contractions, external bodies in open flow, compressibility, turbulence, and non-Newtonian rheology.

## Mesh study specification

Refine the cross section across three structured levels. The second-order finite-volume scheme targets $p \approx 2$ in pressure drop. See the [recorded mesh study](../../../docs/pipeline/phase12-flow.md).

## Seeded mistakes that checks must flag

1. **Missing outlet:** A case with a prescribed inlet needs a pressure outlet. The solved cases also check signed flow across the whole boundary.
2. **Excessive inlet Reynolds number:** A case requests an inlet speed outside the laminar range.
3. **Wrong dynamic vs. kinematic viscosity:** Entering $\mu$ where $\nu = \mu/\rho$ is expected (error by a factor of approximately $10^3$ for water).
4. **Non-tangential motion:** A wall velocity crosses its fixed boundary faces.

## Known reference cases

| Case | Shape | Fluid | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `circular-pipe-water` | Circular pipe (`pipe_wedge`) | Water | SI (m, Pa, s) | Pressure drop, volume flow rate |
| Developed rectangular ducts at width-to-height ratios 1, 1.5, 2, 2.5 and 4 | Straight duct with fixed walls and a fully developed inlet | Newtonian fluid | SI | Pressure loss |
| `concentric-annulus-water` | Axially driven annulus | Water | SI | Pressure drop and outlet volume flow |
| `couette-poiseuille-channel-oil` | Planar channel with a translating wall | Hydraulic oil | SI | Pressure drop and outlet volume flow |
| `symmetric-four-port-cross` | Four-port cross | Model Newtonian fluid | SI | Flow at each outlet |
| `rotating-annular-couette` | Built-in annulus with a rotating inner wall | Model Newtonian fluid | SI | Radial pressure rise |

The translating-wall case matches both analytical values. The flow-convergence check still flags its residuals. The asymmetric manifold is outside the comparison set because its junction and branch mesh change the conductance from the parallel-pipe reference.

## Declared kind

- **Equations:** `steady-incompressible-laminar-navier-stokes`
- **Step type:** `steady-laminar-flow`
- **Element family:** `fv-hexahedra-2nd-order`
- **Mesh study cases:** `developed-rectangular-duct-aspect2`. The study of `circular-pipe-water` fails, because its [reference is wrong for its inlet](circular-pipe-water/README.md#known-problem-with-the-reference).
- **Seeded mistake folders:** `mistake-turbulent-reynolds-laminar-model`, `mistake-viscosity-dynamic-vs-kinematic`, `mistake-mass-imbalance-outlet`, `mistake-wall-flow-normal`


The [recorded duct checks](evidence.json) cover the five developed inlet cases and the 12, 24 and 48 cell pressure-loss study. The outlet imbalance, excessive multiport Reynolds number and normal wall velocity were all caught. The duct study gave pressure-loss orders of 1.84 and 1.91 and a finest-grid error of 0.534% at a fixed 3% tolerance. The registry assigns this range to straight, stationary-wall rectangular ducts. Branch junctions and rotating walls need their own comparisons.

The Phase 13 repeat of the 17 public checks passed 15, including the corrected circular inlet at 0.6680876149642 Pa. The aspect-2 duct and rotating annulus reached the 120 s wall limit on this machine. Both did so again when run individually. The aspect-2 mesh study timed out too. The previous pressure order quoted above belongs to the earlier run. A timeout supplies no measured pressure and the current evidence records both failures. The reference values and comparison tolerances are unchanged.
