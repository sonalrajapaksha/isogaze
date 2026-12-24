# Seeded mistake: `mistake-conductivity-unit-mismatch`

- **Capability:** `steady-conduction`
- **Kind:** `linear-steady-heat-conduction` / `heat-transfer-steady` / `DC3D20`
- **Mistake:** Thermal conductivity entered in W/(m*K) on a millimeter mesh without unit conversion.
- **Expected check:** `fea.reference-comparison`
