# Seeded mistake: `mistake-viscosity-dynamic-vs-kinematic`

- **Capability:** `laminar-flow-general`
- **Kind:** `steady-incompressible-laminar-navier-stokes` / `steady-laminar-flow` / `fv-hexahedra-2nd-order`
- **Mistake:** Dynamic viscosity mu entered where kinematic viscosity nu = mu/rho is required (off by factor rho).
- **Expected check:** `cfd.reference-comparison`
