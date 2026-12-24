# Capability: `metal-plasticity`

Rate-independent J2 (von Mises) elastoplasticity with elastic-perfectly-plastic or linear isotropic hardening behavior under quasi-static loading and elastic unloading.

## Declared valid range

- **Physics:** Small-strain associative J2 plasticity, von Mises yield criterion, isotropic hardening modulus $H \ge 0$, quasi-static monotonic loading and elastic unloading.
- **Materials:** Ductile metals within $E \in [68.9, 200]\text{ GPa}$, $\nu \in [0.30, 0.34]$, $\sigma_y \in [140, 880]\text{ MPa}$.
- **Strain range:** Equivalent plastic strain $\bar{\varepsilon}^p \le 0.02$.

## Not covered by these cases

- **Shapes:** Solid circular shafts, hollow spheres, notched specimens, and thin shells (pending `solid_cylinder` and `hollow_sphere` meshes).
- **Loads & physics:** Elastoplastic beam bending and shaft torsion (pending `moment` condition), cyclic kinematic/Bauschinger hardening, rate-dependent viscoplasticity, and ductile fracture/damage.
- **Materials:** Anisotropic plasticity (Hill), pressure-dependent soils/concrete (Drucker-Prager), and metals outside $\sigma_y \in [140, 880]\text{ MPa}$.
- **Ranges:** Finite plastic strains ($\bar{\varepsilon}^p > 0.02$), necking, and thermal softening.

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
| `thick-walled-cylinder-internal-pressure-al` | Hollow cylinder (plane strain) | Al 6061-T6 | mm-MPa | Peak equivalent plastic strain |
| `uniaxial-tension-hardening-titanium` | Prismatic bar | Ti-6Al-4V | mm-MPa-N | Peak axial stress, plastic strain |
| `uniaxial-compression-brass` | Prismatic block | Cartridge brass | SI (m, Pa) | Peak axial stress, plastic strain |
| `thick-walled-cylinder-copper-pressure` | Hollow cylinder (plane strain) | Copper C11000 | US customary -> SI | Peak equivalent plastic strain |

## Declared kind

- **Equations:** `small-strain-j2-elastoplasticity`
- **Step type:** `static-plasticity`
- **Element family:** `C3D20R`
- **Mesh study case:** `thick-walled-cylinder-internal-pressure-al` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-plasticity-disabled-elastic-only`, `mistake-strain-beyond-material-curve`, `mistake-negative-hardening-modulus`
