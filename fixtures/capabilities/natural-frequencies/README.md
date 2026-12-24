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

## Seeded mistakes that checks must flag

1. **Unconstrained rigid-body modes:** Remove all displacement constraints on a clamped case; verification must flag unexpected near-zero rigid-body frequencies ($f < 10^{-3}\text{ Hz}$).
2. **Inconsistent mass density units:** Enter $\rho$ in $\text{kg/m}^3$ inside a $\text{mm}$–$\text{MPa}$–$\text{tonne}$ model (factor of $10^{12}$ or $10^3$ error); verification must flag the hand-formula mismatch.
3. **Shear-locking coarse bending mesh:** Use a single linear C3D8 element through the thickness of a slender beam in bending; verification must flag the excessive stiffness / failed mesh convergence.
4. **Invalid Poisson's ratio:** Supply $\nu \ge 0.5$ or $\nu < 0$; case validation must refuse before solving.

## Known reference cases

| Case | Shape | Material | Unit system | Modes checked |
| --- | --- | --- | --- | --- |
| `cantilever-steel-bar-axial` | Circular rod | Structural steel | SI (m, Pa, kg/m³) | Axial 1, 2, 3 |
| `simply-supported-aluminum-beam` | Rectangular beam | Al 6061-T6 | mm-MPa-tonne | Bending 1, 2 |
| `clamped-free-titanium-beam` | Rectangular cantilever | Ti-6Al-4V | SI (m, Pa, kg/m³) | Bending 1, 2 |
| `simply-supported-brass-square-plate` | Square thin plate | Cartridge brass | SI (m, Pa, kg/m³) | Flexural (1,1), (1,2) |
| `free-free-copper-bar-axial` | Square bar | Copper C11000 | US customary -> SI | Axial 1, 2 |

## Declared kind

- **Equations:** `linear-elastodynamics-modal`
- **Step type:** `frequency`
- **Element family:** `C3D20`
- **Mesh study case:** `cantilever-steel-bar-axial` (`mesh-study.json`)
- **Seeded mistake folders:** `mistake-unconstrained-rigid-modes`, `mistake-density-unit-mismatch`, `mistake-invalid-poisson-ratio`
