# Capability: `metal-plasticity`

Rate-independent J2 (von Mises) elastoplasticity with elastic-perfectly-plastic or linear isotropic hardening behavior under quasi-static loading and elastic unloading.

## Declared valid range

- **Physics:** Small-strain associative J2 plasticity, von Mises yield criterion, isotropic hardening modulus $H \ge 0$, quasi-static monotonic loading and elastic unloading.
- **Materials:** Ductile metals within $E \in [68.9, 200]\text{ GPa}$, $\nu \in [0.30, 0.34]$, $\sigma_y \in [140, 880]\text{ MPa}$.
- **Strain range:** Equivalent plastic strain $\bar{\varepsilon}^p \le 0.02$.

## Not covered by these cases

- **Shapes:** Notched specimens, thin shells, and multi-part assemblies.
- **Loads & physics:** Fully plastic limit loads, collapse, cyclic kinematic/Bauschinger hardening, rate-dependent viscoplasticity, and ductile fracture/damage.
- **Materials:** Anisotropic plasticity (Hill), pressure-dependent soils/concrete (Drucker-Prager), and metals outside $\sigma_y \in [140, 880]\text{ MPa}$.
- **Ranges:** Finite plastic strains ($\bar{\varepsilon}^p > 0.02$), necking, and thermal softening.

## Mesh study specification

Refine mesh across three levels ($h_0, h_0/2, h_0/4$) and verify load-increment convergence (halving load step size).
- Expected convergence order: $p \approx 1\text{--}2$ near moving elastic-plastic boundaries, $p \approx 2$ for global limit loads.

## Seeded mistakes that checks must flag

1. **Plasticity switched off** (`mistake-plasticity-disabled-elastic-only`): the stress of an elastic step is above the declared strength in more than 1 % of the volume. `statics.elastic-yield` fails.
2. **Strain beyond the material curve** (`mistake-strain-beyond-material-curve`): the plastic strain leaves the measured range. `plasticity.curve-range` fails.
3. **Falling curve** (`mistake-negative-hardening-modulus`): the stress falls along the curve. The case is refused.

No check finds an engineering curve that was entered as a true curve, because both look like valid data. The case format asks for `true_stress_pa` by name.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `uniaxial-tension-unload-steel` | Prismatic bar | Structural steel | SI (m, Pa) | Peak stress, residual plastic strain |
| `uniaxial-tension-hardening-titanium` | Prismatic bar | Ti-6Al-4V | SI | Uniaxial hardening response |
| `thick-walled-cylinder-internal-pressure-al` | Hollow cylinder (plane strain) | Al 6061-T6 | mm-MPa | Peak equivalent plastic strain |
| `elastoplastic-bending-rectangular-titanium-beam` | Rectangular beam with prescribed end rotation | Ti-6Al-4V | mm-MPa-N | Midspan outer-fiber axial stress and plastic strain |
| `elastoplastic-torsion-circular-brass-shaft` | Solid circular shaft (`solid_cylinder`, `moment`) | Cartridge brass | SI (m, Pa, N·m) | Midspan tangential displacement |
| `pressurized-hollow-sphere-copper` | Hollow sphere (`hollow_sphere`) | Copper C11000 | US customary -> SI | Outer-surface von Mises stress and bore plastic strain |

## Declared kind

- **Equations:** `small-strain-j2-elastoplasticity`
- **Step type:** `static-plasticity`
- **Element family:** `C3D20R`
- **Mesh study case:** `thick-walled-cylinder-internal-pressure-al` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-plasticity-disabled-elastic-only`, `mistake-strain-beyond-material-curve`, `mistake-negative-hardening-modulus`
