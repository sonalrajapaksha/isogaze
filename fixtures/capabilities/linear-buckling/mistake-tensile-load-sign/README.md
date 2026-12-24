# Seeded mistake: `mistake-tensile-load-sign`

- **Capability:** `linear-buckling`
- **Kind:** `linear-eigenvalue-buckling` / `buckle` / `C3D20`
- **Mistake:** Reference axial load applied in tension instead of compression, producing a negative buckling eigenvalue.
- **Expected check:** `buckling.load-direction`
