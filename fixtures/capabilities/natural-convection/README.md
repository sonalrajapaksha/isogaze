# Capability: `natural-convection`

Steady laminar buoyancy-driven natural convection under the Boussinesq approximation.

## Declared valid range

- **Physics:** Steady incompressible laminar Navier-Stokes coupled with energy equation, Boussinesq buoyancy $\mathbf{f}_b = -\rho_0 \beta (T - T_0) \mathbf{g}$ with $\beta \Delta T \le 0.05$.
- **Rayleigh number:** Differentially heated square air cavities use $\text{Ra}$ from $10^3$ to $10^6$. Tall slots use the low-Rayleigh conduction limit based on gap width. The corresponding tests are geometry-specific.
- **Prandtl number:** $\text{Pr} \in [0.71, 7.0]$ (air and water, $\rho \in [1.2, 998]\text{ kg/m}^3$).
- **Geometry:** Closed tall vertical slots ($H/W = 20$) and differentially heated square cavities with isothermal and adiabatic walls.

## Not covered by these cases

- **Shapes:** External open vertical/horizontal plates, concentric annuli, tilted enclosures, and 3D plumes (open far-field boundaries are explicitly out of scope).
- **Loads & physics:** Unsteady/oscillatory natural convection, turbulent natural convection, surface radiation, conjugate solid-fluid walls, and non-Boussinesq variable-density compressible flow.
- **Materials:** Liquid metals ($\text{Pr} \ll 0.7$) and high-Prandtl oils ($\text{Pr} > 7.0$).
- **Ranges:** High Rayleigh numbers ($\text{Ra} > 10^6$) and large density variations ($\beta \Delta T > 0.05$).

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
| `de-vahl-davis-cavity-ra1e3` | Square cavity ($\text{Ra}=10^4$) | Air ($\text{Pr}=0.71$) | SI (m, K, s) | $\overline{\text{Nu}}$, $u_{\max}^*$, $v_{\max}^*$ |
| `tall-vertical-slot-water-pr7` | Tall vertical slot ($H/W=20$) | Water ($\text{Pr}=7.0$) | US customary -> SI | Peak velocity, wall shear stress |
| `de-vahl-davis-cavity-ra1e5` | Square cavity at Rayleigh 100,000 | Air | SI | Mean Nusselt number |
| `de-vahl-davis-cavity-ra1e6` | Square cavity at Rayleigh 1,000,000 | Air | SI | Mean Nusselt number |
| `stably-stratified-square-cavity` | Square cavity heated from above | Air | SI | Mean Nusselt number |

The suite also includes the square air cavity at $\text{Ra}=10^5$ and $10^6$, and a stably stratified cavity heated from above. The wall-graded meshes at these two Rayleigh numbers yielded mean Nusselt numbers of 4.522 and 8.839. The stable cavity yielded 0.99976 against a conduction limit of 1.

## Declared kind

- **Equations:** `steady-laminar-boussinesq-natural-convection`
- **Step type:** `steady-buoyant-flow`
- **Element family:** `fv-hexahedra-2nd-order`
- **Mesh study case:** `de-vahl-davis-cavity-ra1e3` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-zero-gravity-buoyancy`, `mistake-boussinesq-range-exceeded`, `mistake-hot-cold-energy-imbalance`
