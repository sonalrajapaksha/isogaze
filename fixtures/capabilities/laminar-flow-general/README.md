# Capability: `laminar-flow-general`

Steady incompressible Newtonian laminar flow with general boundary conditions (velocity inlets, pressure inlets/outlets, moving walls, and branched ducts).

## Declared valid range

- **Physics:** Steady incompressible Newtonian Navier-Stokes equations, constant $\rho$ and $\mu$, no turbulence model, isothermal.
- **Reynolds number:** $\text{Re} \in [30, 500]$ (strictly laminar regime).
- **Fluids:** Newtonian liquids and gases within $\rho \in [1.0, 1200]\text{ kg/m}^3$.
- **Boundary conditions:** Uniform velocity inlet, zero-gauge pressure outlet, no-slip stationary wall, and slip symmetry wall.

## Not covered by these cases

- **Shapes:** Concentric annuli, curved bends, sudden expansions/contractions, and external bodies in open flow.
- **Loads & physics:** Moving walls (Couette-Poiseuille), rotating walls (Taylor-Couette), multi-outlet manifolds (pending `engines` additions), swirl, compressibility, turbulence, and non-Newtonian rheology.
- **Materials:** Non-Newtonian fluids and fluids outside $\rho \in [1.0, 1200]\text{ kg/m}^3$.
- **Ranges:** Transitional or turbulent flow ($\text{Re} > 500$) and creeping micro-flows ($\text{Re} \ll 1$).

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
| `planar-poiseuille-channel-oil` | Planar channel (slip sides) | Hydraulic oil | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `circular-pipe-water` | Circular pipe (`pipe_wedge`) | Water | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `circular-pipe-glycerin` | Circular pipe (`pipe_wedge`) | Glycerin-water | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `rectangular-duct-air-aspect2` | 2:1 rectangular duct (`polyMesh`) | Air | SI (m, Pa, s) | Pressure drop, volume flow rate |
| `circular-pipe-light-oil` | Circular pipe (`pipe_wedge`) | Light oil | US customary -> SI | Pressure drop, volume flow rate |

## Declared kind

- **Equations:** `steady-incompressible-laminar-navier-stokes`
- **Step type:** `steady-laminar-flow`
- **Element family:** `fv-hexahedra-2nd-order`
- **Mesh study case:** `circular-pipe-water` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-turbulent-reynolds-laminar-model`, `mistake-viscosity-dynamic-vs-kinematic`, `mistake-mass-imbalance-outlet`
