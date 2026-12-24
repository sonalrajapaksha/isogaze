# Seeded mistake: `mistake-hot-cold-energy-imbalance`

- **Capability:** `natural-convection`
- **Kind:** `steady-laminar-boussinesq-natural-convection` / `steady-buoyant-flow` / `fv-hexahedra-2nd-order`
- **Mistake:** Unconverged buoyancy run fails hot-wall to cold-wall heat balance and residual thresholds.
- **Expected check:** `cfd.residuals`
