# Seeded mistake: `mistake-zero-gravity-buoyancy`

- **Capability:** `natural-convection`
- **Kind:** `steady-laminar-boussinesq-natural-convection` / `steady-buoyant-flow` / `fv-hexahedra-2nd-order`
- **Mistake:** Gravity vector set to zero in Ra = 1e4 cavity, suppressing buoyancy and yielding Nu = 1.
- **Expected check:** `cfd.reference-comparison`
