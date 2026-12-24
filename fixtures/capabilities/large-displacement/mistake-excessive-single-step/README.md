# Seeded mistake: `mistake-excessive-single-step`

- **Capability:** `large-displacement`
- **Kind:** `nonlinear-static-elasticity-nlgeom` / `static-nlgeom` / `C3D20R`
- **Mistake:** Full nonlinear load applied in one increment without substepping on shallow truss, failing convergence.
- **Expected check:** `fea.convergence`
