# Capability: `thermal-stress`

One-way coupled linear thermoelasticity ($\boldsymbol{\sigma} = \mathbb{C} : (\boldsymbol{\varepsilon} - \alpha (T - T_{\text{ref}}) \mathbf{I})$) in isotropic solids.

## Declared valid range

- **Physics:** One-way linear small-strain thermoelasticity with constant $E, \nu, \alpha$ per body, uniform or steady-conduction-mapped temperature field $T(\mathbf{x})$ relative to stress-free reference temperature $T_{\text{ref}}$.
- **Materials:** Isotropic metals within $E \in [68.9, 210]\text{ GPa}$, $\nu \in [0.29, 0.34]$, $\alpha \in [1.2, 23.6]\times 10^{-6}\text{ K}^{-1}$, $k \in [6.7, 385]\text{ W/(m·K)}$.
- **Temperature excursion:** $|\Delta T| \le 120\text{ K}$, stresses below material yield strength.

## Not covered by these cases

- **Shapes:** Sharp notches, thin shells, and non-matching thermal/structural meshes.
- **Loads & physics:** Two-way thermomechanical coupling, transient thermal shock, creep, thermal buckling, and plastic yielding under thermal load.
- **Materials:** Temperature-dependent $E(T)$ or $\alpha(T)$, orthotropic laminates, and ceramics/polymers outside the listed metal range.
- **Ranges:** Temperature excursions $|\Delta T| > 120\text{ K}$ or stresses exceeding yield.

## Mesh study specification

Refine mesh across three levels ($h_0, h_0/2, h_0/4$).
- Linear elements: $O(h^2)$ in displacement, $O(h)$ in stress.
- Quadratic elements: $O(h^3)$ in displacement, $O(h^2)$ in stress.

## Seeded mistakes that checks must flag

1. **Wrong reference temperature ($T_{\text{ref}} = 0\text{ K}$ instead of $293.15\text{ K}$):** Introduces spurious $\sim 300\text{ K}$ thermal strain; verification must flag hand-formula mismatch.
2. **Spurious stress on free thermal expansion:** Over-constraining a freely expanding body produces non-zero von Mises stress when $\sigma = 0$ is exact.
3. **Thermal expansion coefficient unit mismatch:** Entering $\alpha$ in $\text{ppm/K}$ instead of $\text{K}^{-1}$ (factor of $10^6$).
4. **Non-conservative temperature map:** Mapping temperature from a thermal mesh to a structural mesh with unmapped nodes defaulting to $0\text{ K}$.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `fully-constrained-steel-bar` | Prismatic bar | Steel | SI (m, Pa, K) | Axial stress, lateral strain |
| `free-expanding-aluminum-cube` | Rectangular block | Al 6061-T6 | mm-MPa-K | Thermal expansion $\Delta L_x$, max stress (=0) |
| `bimetallic-cantilever-strip` | Two-layer strip | Invar + Brass | mm-MPa-K | Curvature, tip deflection |
| `thick-walled-cylinder-radial-temp` | Hollow cylinder | Ti-6Al-4V | SI (m, Pa, K) | Inner & outer hoop stress |
| `clamped-plate-through-thickness-gradient` | Clamped flat plate | Copper | US customary -> SI | Surface stress, bending moment/width |

## Builder cases

The known reference cases above were written by the examiner. These builder cases add coverage.

- `three-axis-thermal-restraints`. Uniform heating restrained in all three axes.
- `uni-axially-held-cooling`. Tensile stress from restrained cooling.
- `radial-quarter-thermal-stress`. Interior stress sampled at 45° in a thermally loaded quarter cylinder.

## Declared kind

- **Equations:** `one-way-linear-thermoelasticity`
- **Step type:** `static-thermal-stress`
- **Element family:** `C3D20`
- **Mesh study case:** `thick-walled-cylinder-radial-temp` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-wrong-reference-temperature`, `mistake-overconstrained-free-expansion`, `mistake-alpha-ppm-unit-error`
