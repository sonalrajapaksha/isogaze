# Capability: `harmonic-response`

Steady-state frequency-response (harmonic) analysis of damped linear elastic structures under sinusoidal excitation $F(t) = F_0 \cos(\Omega t)$.

## Declared valid range

- **Physics:** Modal-superposition steady-state harmonic response of linear elastic solids under sinusoidal face forces and harmonic base acceleration, small displacements.
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 210]\text{ GPa}$, $\nu \in [0.30, 0.34]$, $\rho \in [2700, 8530]\text{ kg/m}^3$.
- **Damping:** Uniform modal damping ratio $\zeta \in [0.02, 0.05]$.
- **Frequency range:** $11\text{ Hz}$ to $1.65\text{ kHz}$ across off-resonant and resonant sweeps.

## Not covered by these cases

- **Shapes:** Lumped mass-spring-damper oscillators, tuned 2-DOF absorbers, plates, and shells (lumped springs and masses are explicitly out of scope).
- **Loads & physics:** Structural loss factor $\eta$ / Rayleigh damping, direct-solution harmonic sweeps, and acoustic-structural coupling.
- **Materials:** Viscoelastic polymers, composites, and metals outside $E \in [68.9, 210]\text{ GPa}$.
- **Ranges:** Very light damping ($\zeta < 0.02$), heavy damping ($\zeta > 0.05$), and frequencies outside $[11\text{ Hz}, 1.65\text{ kHz}]$.

## Mesh and modal-basis study specification

`axial-bar-harmonic-tip-force-aluminum` uses 8, 16 and 32 quadratic elements along the bar. The study compares the differences between the meshes, because all three keep ten modes and so miss the same part of the response. The expected order of 2 was set before the first run and is a lower limit.

The finest mesh is 1.24 % below the reference value, which is the exact sum of 199 modes. The same sum with only ten modes is 5.53942e-05 m, and the finest mesh differs from it by 0.004 %. The remaining difference therefore comes from the missing modes and not from the mesh.

`harmonic.missing-modes` measures that missing part with a static step. `harmonic.modes-cover-range` compares the highest mode with the highest frequency.

## Seeded mistakes that checks must flag

1. **Too few modes** (`mistake-insufficient-retained-modes`): the only mode lies below the range. `harmonic.modes-cover-range` and `harmonic.missing-modes` fail.
2. **No damping at a resonance** (`mistake-zero-damping-at-resonance`): the case is refused.
3. **No frequency step before the harmonic step** (`mistake-rad-s-vs-hz-frequency-error`): the case is refused. The folder name is older than its content.

No check finds a frequency in rad/s that was entered in Hz, or a loss factor that was entered as a damping ratio. The report warns when the case gives no source for the damping.

## Known reference cases

| Case | Shape | Material / System | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `axial-bar-harmonic-steel-resonant` | Fixed-free bar | Structural steel ($\zeta=0.05$) | SI (m, Pa, N, Hz) | Resonant tip amplitude |
| `axial-bar-harmonic-tip-force-aluminum` | Fixed-free bar | Al 6061-T6 ($\zeta=0.02$) | SI (m, Pa, N, Hz) | Tip amplitude at $800\text{ Hz}$ |
| `cantilever-steel-beam-harmonic-subres` | Cantilever beam | Steel ($\zeta=0.02$) | mm-MPa-N-Hz | Sub-resonant tip amplitude at $0.8 f_1$ |
| `cantilever-titanium-beam-base-excitation` | Cantilever beam (`base_acceleration`) | Ti-6Al-4V ($\zeta=0.03$) | SI (m, Pa, Hz) | Resonant relative tip amplitude |
| `axial-bar-harmonic-brass-offres` | Fixed-free bar | Cartridge brass ($\zeta=0.04$) | SI (m, Pa, N, Hz) | Off-resonant tip amplitude at $500\text{ Hz}$ |

## Declared kind

- **Equations:** `linear-steady-state-harmonic-dynamics`
- **Step type:** `steady-state-dynamics`
- **Element family:** `C3D20R` (`hexahedron20`)
- **Mesh study case:** `axial-bar-harmonic-tip-force-aluminum` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-zero-damping-at-resonance`, `mistake-insufficient-retained-modes`, `mistake-rad-s-vs-hz-frequency-error`
