# Seeded mistake: `mistake-unconstrained-rigid-modes`

- **Capability:** `natural-frequencies`
- **Kind:** `linear-elastodynamics-modal` / `frequency` / `C3D20`
- **Mistake:** All displacement constraints removed on a clamped cantilever, producing six near-zero rigid-body modes.
- **Expected check:** `fea.boundary-consistency`
