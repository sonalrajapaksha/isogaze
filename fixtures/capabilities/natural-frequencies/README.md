# Capability: `natural-frequencies`

Undamped free-vibration modal analysis of linear elastic isotropic solids.

## Declared valid range

- **Physics:** Linear elastodynamics, small displacements and strains, undamped free vibration ($K \phi = \omega^2 M \phi$).
- **Materials:** Isotropic linear elastic metals within $E \in [68.9, 210]\text{ GPa}$, $\nu \in [0.30, 0.34]$, $\rho \in [2700, 8960]\text{ kg/m}^3$.
- **Frequency range:** $20\text{ Hz}$ to $6.5\text{ kHz}$ across the checked modes.
- **Geometry:** Slender prismatic bars and beams ($L/h \ge 20$) and thin square plates ($a/t = 100$) meshed with built-in blocks.
- **Boundary conditions:** Clamped, simply supported, and free boundaries.

## Not covered by these cases

- **Shapes:** Solid circular shafts, hollow cylinders, curved shells, and multi-part assemblies (no `solid_cylinder` mesh on `origin/feat/phase-12` yet).
- **Loads & physics:** Prestressed modal analysis, gyroscopic/rotordynamic effects, fluid-structure interaction, and damped complex eigenmodes.
- **Materials:** Polymers, elastomers, composites, orthotropic materials, and materials outside $E \in [68.9, 210]\text{ GPa}$ or $\nu \in [0.30, 0.34]$.
- **Ranges:** Frequencies below $20\text{ Hz}$ or above $6.5\text{ kHz}$, and thick/short members ($L/h < 20$) where shear deformation dominates.

## Mesh study specification

Refine the characteristic element size $h$ across at least three structured levels ($h_0, h_0/2, h_0/4$). For smooth eigenmodes of linear elastic solids:
- Linear hexahedra/tetrahedra (C3D8/C3D4): expected eigenvalue convergence order $p \approx 2$.
- Quadratic hexahedra/tetrahedra (C3D20/C3D10): expected eigenvalue convergence order $p \approx 4$.

The study runs on `simply-supported-aluminum-beam`, whose solution is smooth. It uses `"against": "differences"`, because the beam formula differs from three-dimensional elasticity by about 0.03%, which is more than the error of these meshes.

## Seeded mistakes that checks must flag

| Folder | Flagged by |
| --- | --- |
| `mistake-unconstrained-rigid-modes` | Refusal before the solve |
| `mistake-wrong-number-of-free-motions` | `frequency.rigid-body-modes` |
| `mistake-density-unit-mismatch` | `frequency.effective-mass` |
| `mistake-mesh-too-coarse` | `frequency.mesh-resolution` |
| `mistake-invalid-poisson-ratio` | Refusal before the solve |

Elements without middle nodes, which lock in bending, are refused for every frequency step.

## Known reference cases

| Case | Shape | Material | Unit system | Modes checked |
| --- | --- | --- | --- | --- |
| `cantilever-steel-bar-axial` | Circular rod | Structural steel | SI (m, Pa, kg/m³) | Axial 1, 2, 3 |
| `simply-supported-aluminum-beam` | Rectangular beam | Al 6061-T6 | mm-MPa-tonne | Bending 1, 2 |
| `clamped-free-titanium-beam` | Rectangular cantilever | Ti-6Al-4V | SI (m, Pa, kg/m³) | Bending 1, 2 |
| `simply-supported-brass-square-plate` | Square thin plate | Cartridge brass | SI (m, Pa, kg/m³) | Flexural (1,1), (1,2) |
| `free-free-copper-bar-torsional` | Circular shaft | Copper C11000 | US customary -> SI | Torsional 1, 2 |
| `free-free-copper-bar-axial` | Circular shaft | Copper C11000 | SI (m, Pa, kg/m³) | Axial 1, 2 |

## Declared kind

- **Equations:** `linear-elastodynamics-modal`
- **Step type:** `frequency`
- **Element family:** `C3D20`
- **Mesh study case:** `simply-supported-aluminum-beam` (`mesh-study.json`)

## How the cases model the problem

These choices were made before the first run. The reference values and tolerances did not change.

- The axial rod is held only along its axis at the root. A root that is also held sideways stops the lateral contraction, which the one-dimensional formula does not include. Three free motions remain and are declared.
- The free copper bar has no side guides. Guides on the side faces stop the lateral contraction and raise the axial frequencies by about 16%.
- The simply supported beam and plate hold the transverse movement over the thickness of the supported faces, not only on the middle line. The remaining free motions are declared.
- A mode number counts all modes, also the free motions and modes of other kinds between the wanted ones. The effective mass and the mode shape identify each wanted mode.
- The mesh study moved from the axial rod to the simply supported beam, and its expected order rose from 2 to 4, which is right for quadratic elements.
- The aluminium case is given in mm, MPa and tonnes in its source. A case file uses SI, so `case.json` holds the converted values.
