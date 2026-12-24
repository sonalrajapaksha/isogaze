# Seeded mistake: `mistake-strain-beyond-material-curve`

- **Capability:** `metal-plasticity`
- **Kind:** `small-strain-j2-elastoplasticity` / `static-plasticity` / `C3D20R`
- **Mistake:** Applied load drives equivalent plastic strain past the last measured data point on the hardening curve.
- **Expected check:** `fea.physical-bounds`
