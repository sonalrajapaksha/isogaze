# Seeded mistake: `mistake-boussinesq-range-exceeded`

- **Capability:** `natural-convection`
- **Kind:** `steady-laminar-boussinesq-natural-convection` / `steady-buoyant-flow` / `fv-hexahedra-2nd-order`
- **Mistake:** Temperature difference gives beta * delta_T = 0.5, outside declared Boussinesq range (<= 0.1).
- **Expected check:** `refusal`
