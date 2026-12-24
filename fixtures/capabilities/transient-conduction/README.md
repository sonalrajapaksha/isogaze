# Capability: `transient-conduction`

Linear isotropic transient heat conduction ($\rho c_p \frac{\partial T}{\partial t} = \nabla \cdot (k \nabla T)$) in solids.

## Declared valid range

- **Physics:** Transient heat conduction with constant isotropic $k, \rho, c_p$ ($\alpha = k / (\rho c_p)$), uniform initial temperature, fixed-temperature, adiabatic, and convective boundary conditions.
- **Materials:** Solids within $k \in [1.4, 385]\text{ W/(m·K)}$, $\rho \in [2300, 8960]\text{ kg/m}^3$, $c_p \in [385, 896]\text{ J/(kg·K)}$ (concrete, titanium, steel, aluminum, copper).
- **Fourier and Biot numbers:** $\text{Fo} \in [0.02, 2.0]$, $\text{Bi} \in [0.001, \infty)$.

## Not covered by these cases

- **Shapes:** Solid cylinders (pending `solid_cylinder` mesh), solid spheres, hollow spheres, and multi-material assemblies.
- **Loads & physics:** Time-varying boundary temperatures/fluxes, internal heat generation pulses, surface radiation, and phase change (Stefan problems).
- **Materials:** Temperature-dependent $k(T)$ or $c_p(T)$ and anisotropic solids.
- **Ranges:** Ultra-short thermal shock ($\text{Fo} < 0.02$) and long-time steady limits ($\text{Fo} > 2.0$).

## Mesh and time-step study specification

Refine spatial element size $h$ and time step $\Delta t$ across three levels ($h_0, h_0/2, h_0/4$; $\Delta t_0, \Delta t_0/2, \Delta t_0/4$).
- Backward Euler: $O(\Delta t)$ in time, $O(h^2)$ in space.
- Crank-Nicolson / generalized-alpha: $O(\Delta t^2)$ in time, $O(h^2)$ in space.

## Seeded mistakes that checks must flag

1. **Missing or wrong specific heat / density (thermal diffusivity off by $10^3$):** Transient time constant $\tau$ off by $10^3$; hand-formula Fourier number check must flag it.
2. **Coarse time step violating early-time oscillation limit:** Single huge step $\Delta t \gg \Delta x^2 / (6\alpha)$ yields unphysical spatial undershoot/overshoot below $T_s$.
3. **Energy storage imbalance:** Integrated boundary heat removed fails to match $\int \rho c_p (T_i - T(t))\,dV$.
4. **Steady-state solver invoked on transient case:** Returns steady temperature instead of transient profile at $t$.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `lumped-capacitance-copper-cube` | Small cube | Copper | SI (m, W, K, s) | $T(300\text{ s})$, $T(900\text{ s})$ |
| `slab-step-surface-temperature-steel` | Planar slab | Steel | SI (m, W, K, s) | Centerline $T(100\text{ s})$ |
| `semi-infinite-concrete-wall-step` | Thick wall | Concrete | SI (m, W, K, s) | $T(0.05\text{ m}, 1800\text{ s})$, surface flux |
| `slab-convective-cooling-aluminum` | Planar slab | Al 6061 | mm, W, K, s | Centerline & surface $T(20\text{ s})$ |
| `slab-step-surface-titanium` | Planar slab | Ti-6Al-4V | US customary -> SI | Centerline $T(60\text{ s})$ |

## Builder cases

The known reference cases above were written by the examiner. These builder cases add coverage.

- `adiabatic-source-ramp`. A time-varying internal heat source.
- `cold-faces-step`. An independent time-step refinement study with fixed mesh.
- `slab-with-two-films`. Equal film coefficients with different ambient temperatures on opposing faces.

## Declared kind

- **Equations:** `linear-transient-heat-conduction`
- **Step type:** `heat-transfer-transient`
- **Element family:** `DC3D20`
- **Mesh study case:** `slab-step-surface-temperature-steel` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-zero-specific-heat`, `mistake-diffusivity-unit-mismatch`, `mistake-coarse-time-step-oscillation`
