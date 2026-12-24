# Capability: `metal-plasticity`

Rate-independent J2 (von Mises) elastoplasticity with elastic-perfectly-plastic or linear isotropic hardening behavior under quasi-static loading and elastic unloading.

## Declared valid range

- **Physics:** Small-strain associative J2 plasticity, von Mises yield criterion, isotropic hardening modulus $H \ge 0$, quasi-static monotonic loading and elastic unloading.
- **Materials:** Ductile metals with $E \in [50, 300]\text{ GPa}$, $\nu \in [0.25, 0.36]$, $\sigma_y \in [50, 1200]\text{ MPa}$.
- **Strain range:** Equivalent plastic strain $\bar{\varepsilon}^p \le 0.05$ (within measured material curve range).

## Mesh study specification

Refine mesh across three levels ($h_0, h_0/2, h_0/4$) and verify load-increment convergence (halving load step size).
- Expected convergence order: $p \approx 1\text{--}2$ near moving elastic-plastic boundaries, $p \approx 2$ for global limit loads.

## Seeded mistakes that checks must flag

1. **Engineering stress-strain curve used as true stress-strain:** Misinterpreting engineering strain as plastic strain shifts hardening stress beyond tolerance.
2. **Strain beyond last measured curve point:** Plastic strain exceeding the declared material data range without raising a warning/refusal.
3. **Purely elastic solve (plasticity disabled):** Stresses exceed yield without plastic strain or residual deformation on unloading.
4. **Excessive load step causing plastic drift:** Single large increment misses yield onset and violates equilibrium/energy balance.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `uniaxial-tension-unload-steel` | Prismatic bar | Structural steel | SI (m, Pa) | Peak stress, residual plastic strain |
| `thick-walled-cylinder-internal-pressure-al` | Hollow cylinder (plane strain) | Al 6061-T6 | mm-MPa | First yield & collapse pressure |
| `elastoplastic-bending-rectangular-titanium-beam` | Rectangular beam | Ti-6Al-4V | mm-MPa-N | Partial-yield & fully plastic moment |
| `elastoplastic-torsion-circular-brass-shaft` | Solid circular shaft | Cartridge brass | SI (m, Pa, N·m) | Partial-yield & fully plastic torque |
| `pressurized-hollow-sphere-copper` | Hollow sphere | Copper C11000 | US customary -> SI | Yield, partial-yield & collapse pressure |

## Declared kind

- **Equations:** `small-strain-j2-elastoplasticity`
- **Step type:** `static-plasticity`
- **Element family:** `C3D20R`
- **Mesh study case:** `thick-walled-cylinder-internal-pressure-al` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-plasticity-disabled-elastic-only`, `mistake-strain-beyond-material-curve`, `mistake-negative-hardening-modulus`
