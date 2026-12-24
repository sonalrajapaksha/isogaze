# Capability: `steady-conduction`

Linear isotropic steady-state heat conduction in solids ($\nabla \cdot (k \nabla T) + q''' = 0$).

## Declared valid range

- **Physics:** Steady-state heat conduction with constant isotropic thermal conductivity per region and optional uniform volumetric heat generation $q'''$.
- **Materials:** Isotropic solids within $k \in [0.2, 385]\text{ W/(m·K)}$ (insulation, alumina, titanium, steel, aluminum, copper).
- **Temperatures:** $T \in [293, 600]\text{ K}$ (radiation omitted).
- **Boundary conditions:** Uniform fixed temperature or uniform heat flux on a face, adiabatic faces, and linear convection ($h > 0$).

## Not covered by these cases

- **Shapes:** Solid cylinders ($r_i = 0$) in the known set and non-axisymmetric 3D castings.
- **Loads & physics:** Spatially varying face temperatures (e.g. sinusoidal Dirichlet profiles), surface radiation, phase change, and temperature-dependent conductivity $k(T)$.
- **Materials:** Anisotropic/orthotropic solids and conductivities outside $k \in [0.2, 385]\text{ W/(m·K)}$.
- **Ranges:** Temperatures below $293\text{ K}$ or above $600\text{ K}$ where thermal radiation becomes significant.

## Mesh study specification

Refine characteristic element size $h$ across three levels ($h_0, h_0/2, h_0/4$).
- Linear elements: $O(h^2)$ in $L^2$ temperature error, $O(h)$ in heat flux.
- Quadratic elements: $O(h^3)$ in $L^2$ temperature error, $O(h^2)$ in heat flux.

## Seeded mistakes that checks must flag

1. **Energy imbalance:** Boundary net heat rate fails to balance integrated internal heat generation beyond tolerance.
2. **Conductivity unit mismatch:** $k$ in $\text{W/(m·K)}$ applied on a millimeter mesh without scaling (off by $10^3$).
3. **Under-constrained thermal problem:** All-Neumann boundaries with no Dirichlet or convective boundary condition (singular system).
4. **Omitted high-temperature radiation warning:** Surface temperature above $600\text{ K}$ with convection only and no radiation warning emitted.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `composite-wall-series` | Two-layer slab | Steel + insulation | SI (m, W, K) | Heat flux, interface $T$ |
| `hollow-cylinder-radial` | Thick pipe | Copper | mm, W, K | Quarter-sector heat rate, mid-radius $T$ |
| `slab-uniform-heat-generation` | Planar wall | Al 6061 | SI (m, W, K) | Max $T$, surface heat flux |
| `hollow-sphere-convection` | Hollow sphere (`hollow_sphere`) | Alumina ceramic | SI (m, W, K) | Heat rate, outer $T$ |
| `convective-fin-titanium` | Rectangular fin | Titanium | SI (m, W, K) | Tip $T$, base heat rate |

## Builder cases

The known reference cases above were written by the examiner. These builder cases add coverage.

- `specified-flux-wall`. A prescribed face heat flux with an opposite temperature constraint.

## Declared kind

- **Equations:** `linear-steady-heat-conduction`
- **Step type:** `heat-transfer-steady`
- **Element family:** `DC3D20`
- **Mesh study cases:** `hollow-cylinder-radial` for heat flow and `hollow-sphere-convection` for temperature (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-all-neumann-unbounded`, `mistake-conductivity-unit-mismatch`, `mistake-negative-conductivity`
