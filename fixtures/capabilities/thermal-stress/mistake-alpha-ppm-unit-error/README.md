# Seeded mistake: `mistake-alpha-ppm-unit-error`

- **Capability:** `thermal-stress`
- **Kind:** `one-way-linear-thermoelasticity` / `static-thermal-stress` / `C3D20`
- **Mistake:** Thermal expansion coefficient entered in ppm/K (12.0) instead of 1/K (1.2e-5).
- **Expected check:** `fea.physical-bounds`
