# Capability: `linear-buckling`

Linearized eigenvalue buckling analysis ($[K_E + \lambda K_G(P_0)]\phi = 0$) of linear elastic isotropic columns and thin plates.

## Declared valid range

- **Physics:** Linear elastic pre-buckling stress state followed by geometric-stiffness eigenvalue extraction; small pre-buckling displacements, stress below yield.
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 210]\text{ GPa}$, $\nu \in [0.30, 0.34]$.
- **Geometry:** Slender prismatic columns ($L/h \ge 40$), hollow circular tubes (`cylinder_sector`), and thin square plates ($a/t = 100$) under uniaxial compression.
- **Mandatory warning:** Every linear buckling report must warn that linear bifurcation overestimates real collapse loads in imperfection-sensitive structures (such as thin shells) and does not replace nonlinear post-buckling analysis.

## Not covered by these cases

- **Shapes:** Solid circular rods (`solid_cylinder` not yet merged), thin curved shells, stiffened panels, and open thin-walled sections (I-beams, channels).
- **Loads & physics:** Lateral-torsional buckling, bending-moment buckling, follower loads, geometric imperfections, and post-buckling collapse.
- **Materials:** Composites, orthotropic plates, inelastic/tangent-modulus buckling, and materials outside $E \in [68.9, 210]\text{ GPa}$.
- **Ranges:** Stocky columns ($L/h < 40$) that yield before elastic bifurcation.

## Mesh study specification

Refine characteristic element size $h$ across three levels ($h_0, h_0/2, h_0/4$).
- Linear elements (C3D8/S4): expected buckling load convergence order $p \approx 2$.
- Quadratic elements (C3D20/S8): expected buckling load convergence order $p \approx 4$.

## Seeded mistakes that checks must flag

1. **Load sign reversed (tension instead of compression):** Apply tensile reference load; verification must flag negative buckling eigenvalue / wrong load direction.
2. **Missing linear-buckling warning:** Report omits the imperfection-sensitivity warning when linear buckling alone is used.
3. **Pre-buckling yield violation:** Reference critical stress $\sigma_{\text{cr}} = P_{\text{cr}}/A$ exceeds material yield strength without flagging inelastic buckling.
4. **Coarse single-element bending mesh:** One linear element across column thickness causes shear locking and over-predicts $P_{\text{cr}}$ by $>20\%$.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `clamped-free-steel-column` | Rectangular column | Structural steel | SI (m, Pa, N) | Critical load modes 1, 2 |
| `clamped-free-aluminum-column` | Square bar | Al 6061-T6 | mm-MPa-N | Critical load mode 1 |
| `clamped-pinned-titanium-column` | Rectangular column | Ti-6Al-4V | SI (m, Pa, N) | Critical load mode 1 |
| `uniaxially-compressed-brass-square-plate` | Square thin plate | Cartridge brass | SI (m, Pa, N) | Critical edge load per width & total load |
| `clamped-clamped-copper-tube` | Hollow circular tube | Copper C11000 | US customary -> SI | Critical load mode 1 |

## Declared kind

- **Equations:** `linear-eigenvalue-buckling`
- **Step type:** `buckle`
- **Element family:** `C3D20`
- **Mesh study case:** `clamped-free-steel-column` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-tensile-load-sign`, `mistake-coarse-single-element-locking`, `mistake-missing-buckling-constraint`
