# Capability: `steady-conduction`

Linear isotropic steady-state heat conduction in solids ($\nabla \cdot (k \nabla T) + q''' = 0$).

## Declared valid range

- **Physics:** Steady-state heat conduction with constant isotropic thermal conductivity $k > 0$ per region, optional uniform volumetric heat generation $q'''$.
- **Materials:** $k \in [0.02, 500]\text{ W/(m·K)}$.
- **Temperatures:** $T \in [200, 1200]\text{ K}$ (radiation omitted; warning required above $600\text{ K}$ when exposed to surroundings).
- **Boundary conditions:** Fixed temperature (Dirichlet), prescribed heat flux / adiabatic (Neumann), and linear convection (Robin, $h > 0$).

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
| `hollow-cylinder-radial` | Thick pipe | Copper | mm, W, K | Total heat rate, mid-radius $T$ |
| `slab-uniform-heat-generation` | Planar wall | Al 6061 | SI (m, W, K) | Max $T$, surface heat flux |
| `hollow-sphere-convection` | Hollow sphere | Alumina ceramic | SI (m, W, K) | Heat rate, outer $T$ |
| `rectangular-plate-laplace-2d` | 2D rectangle | Titanium | SI (m, W, K) | Center $T$, top heat rate per thickness |

## Declared kind

- **Equations:** `linear-steady-heat-conduction`
- **Step type:** `heat-transfer-steady`
- **Element family:** `DC3D20`
- **Mesh study case:** `hollow-cylinder-radial` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-all-neumann-unbounded`, `mistake-conductivity-unit-mismatch`, `mistake-negative-conductivity`
