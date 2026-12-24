# Seeded mistake: `mistake-density-unit-mismatch`

- **Capability:** `natural-frequencies`
- **Kind:** `linear-elastodynamics-modal` / `frequency` / `C3D20`
- **Mistake:** Density entered in kg/m^3 inside a mm-MPa-tonne model, shifting natural frequencies by 1e6.
- **Expected check:** `fea.reference-comparison`
