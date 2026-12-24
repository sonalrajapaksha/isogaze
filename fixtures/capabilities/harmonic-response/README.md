# Capability: `harmonic-response`

Steady-state frequency-response (harmonic) analysis of damped linear elastic structures under sinusoidal excitation $F(t) = F_0 \cos(\Omega t)$.

## Declared valid range

- **Physics:** Linear elastodynamics in frequency domain ($(-\Omega^2 M + i \Omega C + K) X = F$, or complex structural damping $K(1 + i\eta)$), small displacements, steady-state harmonic amplitude and phase.
- **Damping:** Viscous modal damping $\zeta \in [0.005, 0.20]$ or structural loss factor $\eta \in [0.01, 0.40]$.
- **Frequency range:** $1\text{ Hz}$ to $20\text{ kHz}$, both off-resonance and at resonance.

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
| `sdof-mass-spring-damper-steel-rod` | SDOF mass-spring-damper | Steel spring | SI (m, N, Hz) | Amplitude & phase at $r=0.5, 1.0$ |
| `axial-bar-harmonic-tip-force-aluminum` | Fixed-free bar | Al 6061-T6 ($\eta=0.04$) | SI (m, Pa, N, Hz) | Tip amplitude & phase at $800\text{ Hz}$ |
| `simply-supported-steel-beam-midspan-harmonic` | Simply supported beam | Steel ($\zeta=0.02$) | mm-MPa-N-Hz | Midspan amplitude at $0.8 f_1$ & $f_1$ |
| `cantilever-titanium-beam-base-excitation` | Cantilever beam | Ti-6Al-4V ($\zeta=0.03$) | SI (m, Pa, Hz) | Resonant relative tip amplitude |
| `two-dof-coupled-oscillator-antiresonance` | 2-DOF vibration absorber | Tuned mass damper | SI (m, N, Hz) | Main mass & absorber amplitudes |

## Declared kind

- **Equations:** `linear-steady-state-harmonic-dynamics`
- **Step type:** `steady-state-dynamics`
- **Element family:** `C3D20`
- **Mesh study case:** `axial-bar-harmonic-tip-force-aluminum` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-zero-damping-at-resonance`, `mistake-insufficient-retained-modes`, `mistake-rad-s-vs-hz-frequency-error`
