# Seeded mistake: `mistake-plasticity-disabled-elastic-only`

- **Capability:** `metal-plasticity`
- **Kind:** `small-strain-j2-elastoplasticity` / `static-plasticity` / `C3D20R`
- **Mistake:** Purely linear elastic material used above yield, producing zero residual plastic strain on unload.
- **Expected check:** `fea.reference-comparison`
