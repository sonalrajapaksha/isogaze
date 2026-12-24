# Capability: `laminar-flow-general`

Steady incompressible Newtonian laminar flow with general boundary conditions (velocity inlets, pressure inlets/outlets, moving walls, and branched ducts).

## Declared valid range

- **Physics:** Steady incompressible Newtonian Navier-Stokes equations, constant $\rho$ and $\mu$, no turbulence model, isothermal.
- **Reynolds number:** $\text{Re} \le 1000$ (strictly laminar regime).
- **Boundary conditions:** Fixed velocity inlet, fixed pressure inlet/outlet, no-slip stationary wall, moving/rotating wall, multi-outlet manifolds.

## Mesh study specification

Refine mesh across three structured levels ($h_0, h_0/2, h_0/4$).
- Second-order finite-volume schemes (linearUpwind / linear): expected convergence order $p \approx 2$ in flow rate, pressure drop, and wall shear stress.

## Seeded mistakes that checks must flag

1. **Mass conservation failure:** Inlet mass flow differs from sum of outlet mass flows by more than $0.1\%$.
2. **Turbulent Reynolds number with laminar model:** Case with $\text{Re} > 2300$ run as laminar without flagging regime violation.
3. **Wrong dynamic vs. kinematic viscosity:** Entering $\mu$ where $\nu = \mu/\rho$ is expected (error by factor $\rho \approx 10^3$); hand-formula check must flag it.
4. **Reversed moving-wall velocity sign:** Flipping wall speed sign in Couette-Poiseuille flow flips shear and changes flow rate beyond tolerance.

## Known reference cases

| Case | Shape | Fluid | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `couette-poiseuille-channel-oil` | Planar channel (moving top wall) | Hydraulic oil | SI (m, Pa, s) | Flow rate/width, bottom wall shear |
| `concentric-annulus-water` | Concentric circular annulus | Water | mm, Pa, s | Volume flow rate, peak velocity |
| `taylor-couette-rotating-cylinders-glycerin` | Rotating concentric cylinders | Glycerin-water | SI (m, Pa, s) | Inner cylinder torque, mid-gap speed |
| `rectangular-duct-air-aspect2` | 2:1 rectangular duct | Air | SI (m, Pa, s) | Volume flow rate, $f\text{Re}$ |
| `two-branch-parallel-pipes-manifold` | 2-branch parallel pipe manifold | Light oil | US customary -> SI | Branch flow rates, pressure drop |

## Declared kind

- **Equations:** `steady-incompressible-laminar-navier-stokes`
- **Step type:** `steady-laminar-flow`
- **Element family:** `fv-hexahedra-2nd-order`
- **Mesh study case:** `concentric-annulus-water` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-turbulent-reynolds-laminar-model`, `mistake-viscosity-dynamic-vs-kinematic`, `mistake-mass-imbalance-outlet`
