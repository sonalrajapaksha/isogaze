# Capability: `harmonic-response`

Steady-state frequency-response (harmonic) analysis of damped linear elastic structures under sinusoidal excitation $F(t) = F_0 \cos(\Omega t)$.

## Declared valid range

- **Physics:** Modal-superposition steady-state harmonic response of linear elastic solids under sinusoidal face traction/force excitation, small displacements.
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 210]\text{ GPa}$, $\nu \in [0.30, 0.34]$, $\rho \in [2700, 8530]\text{ kg/m}^3$.
- **Damping:** Uniform modal damping ratio $\zeta \in [0.02, 0.03]$.
- **Frequency range:** $11\text{ Hz}$ to $1.65\text{ kHz}$ across off-resonant and resonant sweeps.

## Not covered by these cases

- **Shapes:** Lumped mass-spring-damper oscillators, tuned 2-DOF absorbers, plates, and shells (lumped springs and masses are explicitly out of scope).
- **Loads & physics:** Base acceleration / shaken support (pending `base_acceleration`), structural loss factor $\eta$ / Rayleigh damping, direct-solution harmonic sweeps, and acoustic-structural coupling.
- **Materials:** Viscoelastic polymers, composites, and metals outside $E \in [68.9, 210]\text{ GPa}$.
- **Ranges:** Very light damping ($\zeta < 0.02$), heavy damping ($\zeta > 0.03$), and frequencies outside $[11\text{ Hz}, 1.65\text{ kHz}]$.

## Mesh and modal-basis study specification

Refine mesh ($h_0, h_0/2, h_0/4$) and for modal-superposition harmonic analysis verify retained mode count (highest retained mode $\ge 2\times$ maximum excitation frequency).
- Expected convergence order: $p \approx 2$ (linear elements), $p \approx 4$ (quadratic elements).

## Seeded mistakes that checks must flag

1. **Zero damping at resonance:** Undamped harmonic solve at $\Omega = \omega_n$ yields singular/infinite response; verification must flag missing damping source.
2. **Insufficient modes in modal superposition:** Truncating modal basis below excitation frequency drops dynamic response; verification must flag missing high-frequency modes.
3. **Frequency unit confusion (rad/s vs. Hz):** Supplying $\omega$ in rad/s where Hz is expected shifts excitation by $2\pi$.
4. **Damping ratio vs. loss factor confusion ($\eta = 2\zeta$):** Using $\eta = \zeta$ halves damping at resonance and doubles peak amplitude.

## Known reference cases

| Case | Shape | Material / System | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `axial-bar-harmonic-steel-resonant` | Fixed-free bar | Structural steel ($\zeta=0.02$) | SI (m, Pa, N, Hz) | Resonant tip amplitude |
| `axial-bar-harmonic-tip-force-aluminum` | Fixed-free bar | Al 6061-T6 ($\zeta=0.02$) | SI (m, Pa, N, Hz) | Tip amplitude at $800\text{ Hz}$ |
| `cantilever-steel-beam-harmonic-subres` | Cantilever beam | Steel ($\zeta=0.02$) | mm-MPa-N-Hz | Sub-resonant tip amplitude at $0.8 f_1$ |
| `cantilever-titanium-beam-harmonic-resonant` | Cantilever beam | Ti-6Al-4V ($\zeta=0.03$) | SI (m, Pa, N, Hz) | Resonant tip amplitude |
| `axial-bar-harmonic-brass-offres` | Fixed-free bar | Cartridge brass ($\zeta=0.025$) | SI (m, Pa, N, Hz) | Off-resonant tip amplitude at $600\text{ Hz}$ |

## Declared kind

- **Equations:** `linear-steady-state-harmonic-dynamics`
- **Step type:** `steady-state-dynamics`
- **Element family:** `C3D20`
- **Mesh study case:** `axial-bar-harmonic-tip-force-aluminum` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-zero-damping-at-resonance`, `mistake-insufficient-retained-modes`, `mistake-rad-s-vs-hz-frequency-error`
