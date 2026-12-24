# Capability: `laminar-flow-general`

Steady incompressible Newtonian laminar flow with velocity inlets, gauge pressure outlets, and stationary or moving walls. The known cases include branching ducts and an annulus.

## Declared valid range

- **Physics:** Steady incompressible Newtonian Navier-Stokes equations, constant $\rho$ and $\mu$, no turbulence model, isothermal.
- **Reynolds number:** The duct examples cover laminar inlet flow. The annular Couette case covers a closed rotating flow.
- **Fluids:** One Newtonian liquid or gas per case.
- **Boundary conditions:** Uniform or fully developed velocity inlets, fixed gauge pressure outlets, and stationary no-slip, slip, translating or rotating walls.

## Not covered by these cases

- Curved bends, sudden expansions and contractions, external bodies in open flow, translating-wall Couette–Poiseuille benchmarks, compressibility, turbulence, and non-Newtonian rheology.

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
| `planar-poiseuille-channel-oil` | Planar channel (slip sides) | Hydraulic oil | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `circular-pipe-water` | Circular pipe (`pipe_wedge`) | Water | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `circular-pipe-glycerin` | Circular pipe (`pipe_wedge`) | Glycerin-water | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `rectangular-duct-air-aspect2` | 2:1 rectangular duct (`polyMesh`) | Air | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `circular-pipe-light-oil` | Circular pipe (`pipe_wedge`) | Light oil | US customary -> SI | Pressure drop, volume flow rate |
| `developed-rectangular-duct-aspect1`, `aspect2` and `aspect3` | Three rectangular aspect ratios | Model Newtonian fluid | SI | Pressure drop |
| `symmetric-three-port-tee` and `symmetric-four-port-cross` | Branching closed volumes | Model Newtonian fluid | SI | Flow at each outlet |
| `rotating-annular-couette` | Built-in annulus with a rotating inner wall | Model Newtonian fluid | SI | Radial pressure rise |

## Declared kind

- **Equations:** `steady-incompressible-laminar-navier-stokes`
- **Step type:** `steady-laminar-flow`
- **Element family:** `fv-hexahedra-2nd-order`
- **Mesh study cases:** `circular-pipe-water` and `developed-rectangular-duct-aspect2`.
- **Seeded mistake folders:** `mistake-turbulent-reynolds-laminar-model`, `mistake-viscosity-dynamic-vs-kinematic`, `mistake-mass-imbalance-outlet`, `mistake-wall-flow-normal`
