# Held-out accuracy check

All solver settings were chosen on one pipe and one beam. This check applies them, unchanged, to parts that were not used to choose them.

## Frozen settings

| Item | Pipe | Beam |
| --- | --- | --- |
| Elements | Prisms swept from inlet to outlet, or tetrahedra where a part cannot be swept | Second-order tetrahedra (C3D10) |
| Section density | 56 edges per turn. Maximum size `4πR/56`, twice the rim edge | Maximum size: half of the thinnest side |
| Axial density | `ceil(56 (L/D) / 25)` layers | Follows the maximum size |
| Tetrahedra | Maximum size `D/8` | |
| Gradients and interpolation | `pointCellsLeastSquares`, `skewCorrected linear` | |
| Convection | `linearUpwind` | |
| Inlet pressure | `fixedFluxExtrapolatedPressure` | |
| Solver | SIMPLE, 400 iterations, relaxation 0.3 for pressure and 0.7 for velocity, one non-orthogonal corrector | Direct (SPOOLES) |

For the square duct, `R` is half of the side.

## Predictions, written before any case ran

On the reference pipe (L/D 10, Re 20) the frozen mesh gives +0.140%: +0.015% in the pressure gradient, and the rest a loss at the inlet worth 0.0126 diameters. The prediction for a developed pipe is therefore `0.015% + 1.26% / (L/D)`. The size of any added inertial loss at high Reynolds number is unknown, so the range is wider there. Tetrahedra gave −0.8% on the reference pipe at this density.

| Case | R | L/D | Re | Density, viscosity | Axis | Predicted error | Range |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Viscous pipe | 2 mm | 20 | 1 | 1260, 1.1e-3 | (1, 2, 2) | +0.08% | 0 to +0.2% |
| Short air pipe | 20 mm | 5 | 200 | 1.2, 1.5e-5 | y | +0.27% | +0.1 to +0.6% |
| Fast water pipe | 3 mm | 15 | 1500 | 998, 1e-6 | (3, 0, 4) | +0.10% | 0 to +0.6% |
| Uniform inlet pipe, developed gradient | 4 mm | 15 | 100 | 870, 1e-5 | z | +0.05% | 0 to +0.3% |
| Uniform inlet pipe, total drop against Shah and London | | | | | | 0% | −3 to +3% |
| Square duct, uniform inlet, developed gradient | side 8 mm | 15 | 50 | 870, 1e-5 | z | +0.3% | 0 to +0.8% |
| Short air pipe, tetrahedra | | | | | | −0.8% | −1.5 to −0.3% |
| Fast water pipe, tetrahedra | | | | | | −0.8% | −1.5 to 0%, and it may not reach the residual limit |

The developed gradient is fitted between 70% and 95% of the length. The square duct is compared with the exact series value, `28.454 μU/a²`.

On the reference beam the frozen mesh is 0.08% below the independent three-dimensional solution from `tools/clamped_beam_reference.py`. Part of that error sits at the fixed end, so it grows as the beam gets shorter.

| Case | L, w, h (m) | L/h | Poisson ratio | Orientation | 3D against Euler-Bernoulli | Predicted against 3D | Range |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Deep beam | 0.25, 0.05, 0.05 | 5 | 0.3 | turned 0.7 rad about (1, 1, 0) | +1.746% | −0.3% | −0.8 to 0% |
| Upright section | 0.6, 0.03, 0.06 | 10 | 0.25 | load along y | +0.452% | −0.1% | −0.4 to 0% |
| Flat beam | 0.4, 0.08, 0.02 | 20 | 0.45 | axis along −z, load along x | −3.136% | −0.2% | −0.6 to 0% |
| Slender beam | 0.8, 0.02, 0.02 | 40 | 0.1 | turned 1.1 rad about (1, 2, 3) | +0.023% | −0.05% | −0.2 to 0% |

The flat beam is expected to differ from Euler-Bernoulli by more than the present 3% tolerance, because the wide fixed end stops the section from bending sideways.

## First round results

Each case ran once with the frozen settings. "Residuals" is the verdict of `cfd.residuals`.

| Case | Cells | Error | Predicted range | Inside | Developed gradient | Residuals |
| --- | ---: | ---: | --- | --- | ---: | --- |
| Viscous pipe, Re 1 | 27,090 | +0.066% | 0 to +0.2% | Yes | +0.009% | Pass |
| Short air pipe, Re 200 | 7,248 | +0.587% | +0.1 to +0.6% | Yes | +0.036% | Pass |
| Fast water pipe, Re 1500 | 20,604 | +1.001% | 0 to +0.6% | **No** | +0.137% | Pass |
| Uniform inlet pipe, developed gradient | 20,536 | +0.046% | 0 to +0.3% | Yes | +0.046% | Pass |
| Uniform inlet pipe, total drop against Shah and London | | +15.4% | −3 to +3% | **No** | | |
| Square duct | 6,732 | −1.896% | 0 to +0.8% | **No** | −1.896% | Pass |
| Short air pipe, tetrahedra | 9,808 | +6.878% | −1.5 to −0.3% | **No** | +6.391% | Pass |
| Fast water pipe, tetrahedra | 28,712 | +29.70% | −1.5 to 0% | **No** | +40.96% | Pass |

| Case | Elements | Against 3D | Predicted range | Inside | Against Euler-Bernoulli | Report |
| --- | ---: | ---: | --- | --- | ---: | --- |
| Deep beam, L/h 5 | 381 | −0.395% | −0.8 to 0% | Yes | +1.345% | Pass |
| Upright section, L/h 10 | 2,552 | −0.048% | −0.4 to 0% | Yes | +0.404% | Pass |
| Flat beam, L/h 20 | 4,521 | −0.314% | −0.6 to 0% | Yes | −3.440% | Fail |
| Slender beam, L/h 40 | 2,382 | −0.005% | −0.2 to 0% | Yes | +0.018% | Pass |

The beam settings hold on every case. The flat beam fails its report because Euler-Bernoulli theory is 3.1% away from the three-dimensional solution there, not because of the mesh.

The flow settings do not hold in general. The reference pipe has a Reynolds number of 20, where convection errors are too small to see.

## What changed after the first round

The misses had three causes. Each was found on the reference pipe (R 5 mm, L/D 10), never on a held-out case.

**Convection on tetrahedra.** Interpolation to the faces of a tetrahedron leaves an error of 13 to 21% of the pressure gradient in each cell at Re 20, and it grows with the Reynolds number. The connector now solves on the median dual of the tetrahedra: one polyhedral cell around each mesh node. There the same term is about 5%. Convection uses `LUST`. Pure central interpolation is more accurate at Re 200 but diverges at Re 1500.

**The inlet.** The parabola was exact for a circle, not for the flow that the mesh can carry, so the flow had to adjust near the inlet. The velocity profile now comes from solving fully developed flow on the meshed inlet section. It uses no pipe formula and works for any section shape.

**The face-normal gradient, which remains.** A dual cell around a wall node is half a cell, so its centre moves inward and the first interior face is about 18% off the middle between two centres. This lowers the drop. It is a second-order error. A direct check of the diffusion term predicts 5.3, 3.4 and 1.65% at 1.6, 1.2 and 0.8 mm. The solves give 4.6, 3.0 and 1.35% in the interior. Moving the dual points by solid-angle weights gained only a tenth of it, so that change was dropped.

The OpenFOAM tool `polyDualMesh` was tried first and gives +0.05% at 1.2 mm and Re 20. That number is a cancellation and was not used. The tool cuts the curved wall, which reduces the volume by 1.3% and raises the drop by 2.7%, and this hides the error above. The connector's dual keeps the volume and all patch areas of the tetrahedra to rounding.

`snappyHexMesh` (8,270 and 23,006 cells) did not converge steadily: +30.8% and then −2.5% at Re 1500 with upwind-biased interpolation, where inlet and outlet errors of 27 mm of pipe length cancelled.

### Reference pipe, new settings

Swept prisms:

| Edges per turn | Cells | Re 20 | Re 200 | Re 1500 |
| ---: | ---: | ---: | ---: | ---: |
| 20 | 688 | +0.203% | −0.235% | −1.456% |
| 40 | 5,024 | −0.054% | −0.210% | −0.563% |
| 56 | 13,892 | −0.030% | −0.115% | −0.379% |

The Re 20 and Re 200 columns are not a clean order: the flat facets of the wall raise the drop and the discretisation lowers it, so the sum can pass through zero.

Tetrahedra, solved on the dual:

| Maximum size | D/size | Tetrahedra | Dual cells | Re 20 | Re 200 | Re 1500 |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1.6 mm | 6 | 10,050 | 2,665 | −5.09% | −3.39% | diverges |
| 1.2 mm | 8 | 22,305 | 5,484 | −3.23% | −2.79% | −9.63% |
| 0.8 mm | 12.5 | 67,430 | 14,950 | −1.54% | −1.52% | −3.21% |
| 0.6 mm | 17 | 155,035 | 32,435 | −0.86% | −1.06% | −2.51% |
| 0.55 mm | 18 | 198,197 | | −0.75% | | |

Re 1500 is still outside 2% at 0.6 mm. The 0.55 mm mesh uses 211 MiB of the 256 MiB limit. The 0.5 mm mesh (259,295 tetrahedra) fits in memory but did not finish 600 iterations in 590 s while other work ran. The curve at Re 1500 is the best general result inside the limits.

At Re 1500 a fine mesh needs about 600 iterations. After 300 iterations the 0.6 mm mesh has velocity residuals of 4e-2 and reads −6.8%. The limit in `cfd.residuals` is 1e-5, so such a run fails the report.

## Frozen settings, second round

The beam settings did not change. For flow:

| Item | Value |
| --- | --- |
| Swept prisms | 56 edges per turn, `ceil(56 (L/D) / 25)` layers, as before |
| Tetrahedra | Maximum size `D/16`, solved on the median dual |
| Gradients and interpolation | `pointCellsLeastSquares`, `skewCorrected linear` |
| Convection | `LUST` |
| Inlet | Developed profile from the meshed section, `fixedFluxExtrapolatedPressure` |
| Iterations | 400 up to Re 400, 600 above. Relaxation 0.3 and 0.7, one non-orthogonal corrector |

## Second round predictions, written before any case ran

For tetrahedra the diffusion error scales with `(size/D)²`, which gives −0.94% at `D/16`. End effects grow with the Reynolds number and shrink with L/D: about −0.2% at Re 200 and −1.6% at Re 1500 for L/D 10.

| Case | Mesh | R | L/D | Re | Density, viscosity | Axis | Predicted error | Range |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Thin oil pipe | Tetrahedra | 3.5 mm | 8 | 60 | 850, 4e-6 | (2, −1, 2) | −1.0% | −1.4 to −0.6% |
| Wide air pipe | Tetrahedra | 12 mm | 10 | 500 | 1.2, 1.5e-5 | −z | −1.5% | −2.2 to −0.8% |
| Narrow water pipe | Tetrahedra | 1.5 mm | 12 | 1200 | 998, 1e-6 | (1, 1, 1) | −2.1% | −3.0 to −1.0% |
| Swept fast pipe | Prisms | 2.5 mm | 12 | 1000 | 998, 1e-6 | (1, −1, 0) | −0.25% | −0.5 to 0% |
| Swept long pipe | Prisms | 10 mm | 30 | 300 | 1.2, 1.5e-5 | (0, −3, 1) | −0.06% | −0.2 to +0.05% |

The U-bend cannot be swept along one direction. It has R 4 mm, a bend radius of 20 mm over 180°, a straight inlet leg of 2 D, a straight outlet leg of 3 D, Re 200, density 998 and viscosity 1e-6. The Dean number is 89.4. It runs at `D/10`, `D/12.8` and the default `D/16`.

| Quantity | Prediction | Range |
| --- | --- | --- |
| Total drop at `D/16` against the value extrapolated from the three meshes at second order | −1.5% | −3 to 0% |
| Change of the total drop from mesh to mesh | Steady rise, smaller each time | |
| Gradient between 120° and 165° against Ito (1959), `21.5 De / (1.56 + log₁₀ De)^5.73` times the straight-pipe gradient | 0% | −8 to +8% |

Ito's formula is for fully developed flow in a coil and holds for 13.5 < De < 2000. The flow here may not be fully developed at 120°, and scaling with the Dean number alone is approximate when the bend is tight. The range allows for both.
