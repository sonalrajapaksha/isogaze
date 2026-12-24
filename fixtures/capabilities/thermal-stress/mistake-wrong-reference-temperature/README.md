# Seeded mistake: `mistake-wrong-reference-temperature`

- **Capability:** `thermal-stress`
- **Kind:** `one-way-linear-thermoelasticity` / `static-thermal-stress` / `C3D20`
- **Mistake:** Stress-free reference temperature set to 0 K instead of 293.15 K, adding spurious 293 K thermal strain.
- **Expected check:** `fea.reference-comparison`
