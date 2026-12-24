# Seeded mistake: `mistake-wrong-number-of-free-motions`

- **Capability:** `natural-frequencies`
- **Kind:** `linear-elastodynamics-modal` / `frequency` / `C3D20`
- **Mistake:** The case declares three free motions, but the shaft has no support and six free motions.
- **Expected check:** `frequency.rigid-body-modes`
