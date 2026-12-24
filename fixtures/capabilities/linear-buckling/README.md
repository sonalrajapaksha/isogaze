# Capability: `linear-buckling`

Linearized eigenvalue buckling analysis ($[K_E + \lambda K_G(P_0)]\phi = 0$) of linear elastic isotropic columns and thin plates.

## Declared valid range

- **Physics:** Linear elastic pre-buckling stress state followed by geometric-stiffness eigenvalue extraction; small pre-buckling displacements, stress below yield.
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 210]\text{ GPa}$, $\nu \in [0.30, 0.342]$.
- **Geometry:** Slender prismatic columns ($L/h \ge 40$), hollow circular tubes (`cylinder_sector`), and thin square plates ($a/t = 100$) under uniaxial compression.
- **Mandatory warning:** Every linear buckling report must warn that linear bifurcation overestimates real collapse loads in imperfection-sensitive structures (such as thin shells) and does not replace nonlinear post-buckling analysis.

## Not covered by these cases

- **Shapes:** Solid circular rods, thin curved shells, stiffened panels, and open thin-walled sections (I-beams, channels).
- **Loads & physics:** Lateral-torsional buckling, bending-moment buckling, follower loads, geometric imperfections, and post-buckling collapse.
- **Materials:** Composites, orthotropic plates, inelastic/tangent-modulus buckling, and materials outside $E \in [68.9, 210]\text{ GPa}$.
- **Ranges:** Stocky columns ($L/h < 40$) that yield before elastic bifurcation.

## Mesh study specification

The steel column study halves the axial element length twice and estimates the order from successive differences in the first buckling factor. The Euler formula also supplies the independent reference comparison for the fine mesh.

## Seeded mistakes

- Tension in place of compression triggers `buckling.load-direction`.
- The linear brick mesh is refused because buckling requires quadratic elements.
- The model without supports is refused because rigid-body motions are free.
- The applied moment is refused during case validation.

## Known reference cases

| Case | Shape | Material | Unit system | Quantities |
| --- | --- | --- | --- | --- |
| `clamped-free-steel-column` | Rectangular column | Structural steel | SI (m, Pa, N) | First two weak-axis factors (solver modes 1 and 3) |
| `clamped-free-aluminum-column` | Square bar | Al 6061-T6 | mm-MPa-N | Critical load mode 1 |
| `clamped-pinned-titanium-column` | Rectangular column | Ti-6Al-4V | SI (m, Pa, N) | Critical load mode 1 |
| `uniaxially-compressed-brass-square-plate` | Square thin plate | Cartridge brass | SI (m, Pa, N) | First buckling factor |
| `clamped-clamped-copper-tube` | Hollow circular tube | Copper C11000 | US customary -> SI | Critical load mode 1 |

## Declared kind

- **Equations:** `linear-eigenvalue-buckling`
- **Step type:** `buckle`
- **Element family:** `C3D20R`
- **Mesh study case:** `clamped-free-steel-column` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-tensile-load-sign`, `mistake-coarse-single-element-locking`, `mistake-missing-buckling-constraint`, `mistake-applied-moment`
