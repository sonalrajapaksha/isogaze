# Capability: `natural-convection`

Steady laminar buoyancy-driven natural convection under the Boussinesq approximation.

## Declared valid range

- **Physics:** Steady incompressible laminar Navier-Stokes coupled with energy equation, Boussinesq buoyancy $\mathbf{f}_b = -\rho_0 \beta (T - T_0) \mathbf{g}$ with $\beta \Delta T \le 0.1$.
- **Rayleigh number:** $\text{Ra} \in [10^2, 10^6]$ (steady laminar regime).
- **Prandtl number:** $\text{Pr} \in [0.7, 10.0]$.
- **Geometry:** Vertical slots, differentially heated square cavities, and isothermal vertical plates.

## Mesh study specification

Refine mesh across three structured levels ($h_0, h_0/2, h_0/4$) with boundary-layer clustering near isothermal walls for $\text{Ra} \ge 10^4$.
- Expected convergence order: $p \approx 2$ in mean Nusselt number and peak buoyancy velocities.

## Seeded mistakes that checks must flag

1. **Gravity sign reversed or zeroed:** Zero gravity suppresses buoyancy ($v = 0$, $\text{Nu} = 1$ at $\text{Ra} = 10^4$); reversed gravity flips circulation direction.
2. **Boussinesq validity violation ($\beta \Delta T > 0.2$):** Large density variation run with Boussinesq model without warning/refusal.
3. **Energy imbalance between hot and cold walls:** Heat entering hot wall differs from heat leaving cold wall by $> 0.5\%$.
4. **Wrong thermal expansion coefficient $\beta$:** Entering ideal-gas $1/T_0$ in $^\circ\text{C}^{-1}$ instead of $\text{K}^{-1}$ shifts $\text{Ra}$ by an order of magnitude.

## Known reference cases

| Case | Shape | Fluid | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `tall-vertical-slot-air-conduction-regime` | Tall vertical slot ($H/W=20$) | Air ($\text{Pr}=0.71$) | SI (m, K, s) | Peak buoyancy velocity, $\text{Nu}_W$ |
| `de-vahl-davis-cavity-ra1e3` | Square cavity ($\text{Ra}=10^3$) | Air ($\text{Pr}=0.71$) | SI (m, K, s) | $\overline{\text{Nu}}$, $u_{\max}^*$, $v_{\max}^*$ |
| `de-vahl-davis-cavity-ra1e4` | Square cavity ($\text{Ra}=10^4$) | Air ($\text{Pr}=0.71$) | SI (m, K, s) | $\overline{\text{Nu}}$, $u_{\max}^*$, $v_{\max}^*$ |
| `vertical-isothermal-plate-water-similarity` | Vertical plate ($\text{Ra}_L=10^6$) | Water ($\text{Pr}=7.0$) | mm, K, s | Average $\overline{\text{Nu}}_L$, $-\theta'(0)$ |
| `tall-vertical-slot-water-pr7` | Tall vertical slot ($H/W=20$) | Water ($\text{Pr}=7.0$) | US customary -> SI | Peak velocity, wall shear stress |

## Declared kind

- **Equations:** `steady-laminar-boussinesq-natural-convection`
- **Step type:** `steady-buoyant-flow`
- **Element family:** `fv-hexahedra-2nd-order`
- **Mesh study case:** `de-vahl-davis-cavity-ra1e4` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-zero-gravity-buoyancy`, `mistake-boussinesq-range-exceeded`, `mistake-hot-cold-energy-imbalance`
