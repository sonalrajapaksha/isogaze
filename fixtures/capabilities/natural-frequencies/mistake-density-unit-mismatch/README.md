# Seeded mistake: `mistake-density-unit-mismatch`

- **Capability:** `natural-frequencies`
- **Kind:** `linear-elastodynamics-modal` / `frequency` / `C3D20`
- **Mistake:** Density entered in g/cm³ in the field for kg/m³, which makes every frequency about 32 times too high.
- **Expected check:** `frequency.effective-mass`
