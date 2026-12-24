# Seeded mistake: `mistake-coarse-time-step-oscillation`

- **Capability:** `transient-conduction`
- **Kind:** `linear-transient-heat-conduction` / `heat-transfer-transient` / `DC3D20`
- **Mistake:** Single large time step violates stability/accuracy bounds and produces unphysical temperature undershoot.
- **Expected check:** `fea.physical-bounds`
