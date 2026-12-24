# Seeded mistake: `mistake-diffusivity-unit-mismatch`

- **Capability:** `transient-conduction`
- **Kind:** `linear-transient-heat-conduction` / `heat-transfer-transient` / `DC3D20`
- **Mistake:** Density and specific heat units mismatched on a mm mesh, shifting Fourier time scale by 1e6.
- **Expected check:** `fea.reference-comparison`
