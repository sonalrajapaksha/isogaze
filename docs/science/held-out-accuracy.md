# Held-out accuracy check

This page covers pipes and beams. [Hidden problems of Phase 12](phase12-held-out.md) covers the ten later capabilities.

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

Two more tetrahedral runs, made later for the [accuracy range check](verification.md#accuracy-range), were used for the range in which tetrahedra are accurate. They solved on the tetrahedra themselves, so they do not describe the present method. They had no prediction, and the settings and density are the frozen ones. The reports passed.

| Case | Cells | Error | Developed gradient |
| --- | ---: | ---: | ---: |
| Viscous pipe, Re 1, tetrahedra | 38,001 | −1.155% | −1.241% |
| Reference pipe, Re 20, tetrahedra | 19,238 | −0.700% | −0.674% |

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

## Second round results

Each case ran once. Up to three solves ran side by side with other work, so the times are not a benchmark. Every case passed `cfd.residuals`.

| Case | Cells in the source mesh | Error | Predicted range | Inside | Container peak |
| --- | ---: | ---: | --- | --- | ---: |
| Thin oil pipe, Re 60 | 111,615 tetrahedra | −1.10% | −1.4 to −0.6% | Yes | 130 MiB |
| Wide air pipe, Re 500 | 137,290 tetrahedra | −1.16% | −2.2 to −0.8% | Yes | 158 MiB |
| Narrow water pipe, Re 1200 | 165,779 tetrahedra | −1.92% | −3.0 to −1.0% | Yes | 189 MiB |
| Swept fast pipe, Re 1000 | 16,308 prisms | −0.28% | −0.5 to 0% | Yes | 48 MiB |
| Swept long pipe, Re 300 | 41,208 prisms | −0.05% | −0.2 to +0.05% | Yes | 104 MiB |

In the narrow water pipe the gradient between 70% and 95% of the length is +1.32%, and in the wide air pipe +0.73%. The total is negative because the ends pull the other way. Part of the agreement in the total is therefore cancellation, and a long unswept pipe at high Reynolds number can read high.

| U-bend mesh | Tetrahedra | Total drop | Bend gradient against Ito | Container peak |
| --- | ---: | ---: | ---: | ---: |
| `D/10` | 46,900 | 1.6763 Pa | +5.39% | 63 MiB |
| `D/12.8` | 95,015 | 1.6968 Pa | +5.02% | 121 MiB |
| `D/16` | 176,513 | 1.7141 Pa | +5.22% | 196 MiB |

The gradient is inside its range. The total rises with each mesh and by less each time, 1.2% and then 1.0%, as predicted. The prediction for the extrapolated value holds in form only. A second-order fit to the three meshes gives an error of −1.3% at `D/16`, inside the range of −3 to 0%. The observed order is 0.3, so these meshes do not show second-order convergence and that fit is not reliable. First-order extrapolation from the two finest meshes gives −3.9%. Use 4% as the discretisation uncertainty of the bend. A finer mesh does not fit in the 256 MiB limit.

### First-round cases with the new settings

These cases are no longer held out, because the misses led to the new settings.

| Case | First round | Now |
| --- | ---: | ---: |
| Viscous pipe | +0.066% | −0.007% |
| Short air pipe | +0.587% | −0.216% |
| Fast water pipe | +1.001% | −0.285% |
| Short air pipe, tetrahedra | +6.878% | −1.812% |
| Fast water pipe, tetrahedra | +29.70% | Not converged, report Fail |

The last case has L/D 15 and Re 1500. After 600 iterations it reads −1.11%, but `cfd.residuals` fails, so the number is not a result. The disturbance from the start has to leave the pipe before the residuals fall, so a longer pipe needs more iterations. The rule of 600 iterations above Re 400 was enough up to L/D 12 at Re 1200 and L/D 10 at Re 1500. Raise the count when the residual check fails. The number needed at L/D 15 was not measured. This case used 232 MiB of the 256 MiB limit and took 422 s beside other work.

### After the fixes to the median dual

A review of the dual led to [new checks and one cell for each part of the fluid at a shared node](../pipeline/connectors.md#limits-of-the-median-dual). Meshes without those faults solve as before. The two cases ran once with each build.

| Case | Before | After |
| --- | ---: | ---: |
| Reference pipe, 0.8 mm, Re 20 | 6.3015088100 Pa, −1.539% | 6.3015088100 Pa, −1.539% |
| Thin oil pipe, held out | 4.2162244722 Pa, −1.102% | 4.2162244689 Pa, −1.102% |

The two ducts of [`shared-node`](../../fixtures/phase07/dual/README.md) carry 2.0 × 10⁻⁷ and 5.0 × 10⁻⁸ m³/s. Before the fix, 2.154 × 10⁻⁷ and 3.461 × 10⁻⁸ m³/s left them. Now each outlet matches its inlet.

## Diagnosis of the uniform inlet

The first results above stay as they are. The uniform inlet pipe and the square duct are no longer held out, because the work below used them.

**Result.** The solve inside the pipe is right and the correlation is close. The +15.4% comes from the pressure read on the inlet plane. That pressure has no mesh-independent value beside a uniform profile, and the inlet pressure condition multiplies the error when the first layer is thick.

Pressures below are in dynamic heads, `ρU²/2`, relative to the outlet. The correlation gives 10.80 for the whole pipe and the held-out solve gave 12.47.

### The inlet corner

At the edge of the inlet the fluid enters at speed U and the wall holds it still. Close to that corner the flow is Taylor's scraper flow, a Stokes solution with pressure `2.14 μU/r` on the inlet plane at a distance r from the wall. The mean of `1/r` over the inlet grows without limit as the cells shrink. The solution predicts a rise of `17.1/Re × ln 2` dynamic heads for every halving of the corner cells, which is 0.119 at Re 100. No constant is fitted.

An independent axisymmetric solve with cells graded towards the corner shows this rise. The column "copied" sets the inlet pressure from the first cell. "Extrapolated" is the condition that external meshes use.

| Corner cell / R | Drop, copied | Rise | Drop, extrapolated | Rise | Drop from 0.25 D | Drop from 1 D |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0.05 | 11.187 | | 11.242 | | 10.328 | 9.382 |
| 0.025 | 11.320 | 0.133 | 11.380 | 0.138 | 10.337 | 9.391 |
| 0.0125 | 11.440 | 0.120 | 11.505 | 0.124 | 10.341 | 9.393 |
| 0.00625 | 11.558 | 0.119 | 11.625 | 0.121 | 10.342 | 9.394 |

The drop from the inlet plane does not converge. The drop from any section a quarter of a diameter or more inside does.

Ray, Durst and Ray report the same problem in [their study of entrance flow](https://arxiv.org/pdf/1707.04947): without wall slip they found no grid-independent pressure drop increment as the Reynolds number goes to zero, and they name the singular inlet condition as the cause.

### The first layer

The held-out mesh has 34 layers, so its first layer is 0.44 diameters thick. `fixedFluxExtrapolatedPressure` carries the pressure gradient at the inlet across half of that layer. Beside the wall the gradient includes the corner, so the extrapolated value is far too high. An axisymmetric mesh with the same cell sizes reproduces the held-out number.

| Axial cells | Radial cells | Drop, copied | Drop, extrapolated |
| ---: | ---: | ---: | ---: |
| 34 | 10 | 10.860 | 11.493 |
| 34 | 20 | 10.949 | **12.488** |
| 34 | 40 | 10.972 | 14.385 |
| 136 | 10 | 10.948 | 11.072 |
| 136 | 40 | 11.125 | 11.851 |
| 544 | 10 | 11.011 | 11.036 |

With thick layers, refining the section makes the extrapolated value worse. Thinner layers bring the two conditions together. The first-cell pressure in the held-out solve is 10.99, so the extrapolation adds 1.48 of the 1.67 dynamic heads by which the result exceeds the correlation.

### The correlation

The held-out test uses the form of R. K. Shah, "A Correlation for Laminar Hydrodynamic Entry Length Solutions for Circular and Noncircular Ducts", Journal of Fluids Engineering 100 (1978), pages 177 to 179, [doi:10.1115/1.3448626](https://doi.org/10.1115/1.3448626). The paper itself was not available to read. Its abstract states an accuracy of ±2.4%. The equation was checked in [Muzychka and Yovanovich, 2009](https://fluidi.mas.bg.ac.rs/mfPhD/jupyter/lesson-1/links/JFG111105.pdf), equation 3.

What such a correlation leaves out was read in the source report by [Shah and London, 1971](https://archive.org/details/DTIC_AD0736260), Stanford Technical Report 75. The entry length solutions for the circular tube use the boundary layer equations: diffusion along the axis is dropped and the pressure depends on x only (section on the hydrodynamic entry length, and page 73). They describe the limit of a large Reynolds number, and they have no corner. The variable `x/(D Re)` covers every length, but at a finite Reynolds number the first diameters differ. Table 6 of the report gives full Navier–Stokes results by Schmidt and Zeldin. At `x/(D Re)` = 0.0455 the pressure drop increment is 1.314 for Re 10,000, 1.346 for Re 500 and 1.397 for Re 100. At Re 100 that is 0.08 dynamic heads, or 0.8% of this drop.

The fit also differs from the equations it represents. [`entrance_flow_reference.py`](../../tools/entrance_flow_reference.py) marches the boundary layer equations down the tube. At `x/(D Re)` = 0.048025 it gives an increment of 1.220, and Table 5 of the report gives 1.205. Against that solution the correlation is 0.5% low in total drop at the end of this pipe, and up to 1.9% low near `x/(D Re)` = 0.033. Both are inside its stated ±2.4%.

Away from the inlet all three agree. Each row is the drop from a section to the outlet.

| Section | Held-out solve | Axisymmetric reference | Correlation | Solve against reference | Reference against correlation |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0.5 D | 10.235 | 9.951 | 9.763 | +2.86% | +1.93% |
| 1 D | 9.453 | 9.394 | 9.257 | +0.63% | +1.48% |
| 2 D | 8.539 | 8.538 | 8.470 | +0.01% | +0.80% |
| 3 D | 7.792 | 7.798 | 7.778 | −0.07% | +0.25% |
| 5 D | 6.431 | 6.440 | 6.455 | −0.13% | −0.25% |

### Proposed rule

The first proposal had two parts. The [first duct round](#results-of-the-first-duct-round) refuted one of them.

- **Kept:** behind a uniform inlet, report the drop from a section inside the pipe, at least two diameters from the inlet. State that the inlet-plane value depends on the mesh.
- **Withdrawn:** copying the inlet pressure from the first cell (`zeroGradient`). It brings the inlet-plane number closer to the correlation, but it makes the pressure inside the pipe worse. The present condition should stay.
- The [accuracy range](verification.md#accuracy-range) warning for the inlet-plane drop should stay too. No mesh can remove its cause.

The connector now [reports the interior drop](verification.md#behind-a-uniform-inlet) next to the inlet-plane drop. The solver settings for a uniform inlet have not changed.

## Diagnosis of the square duct

**Result.** This is a density problem. The error falls at about second order, and the number of layers does not matter.

| Maximum size | Layers | Cells | Faces in the section | Edges around the section | Error of the developed gradient |
| --- | ---: | ---: | ---: | ---: | ---: |
| `4πR/56`, as held out | 34 | 6,732 | 198 | 36 | −1.897% |
| 1/1.5 of it | 51 | 23,766 | 466 | 56 | −0.839% |
| 1/2 of it | 34 | 26,112 | 768 | 72 | −0.534% |
| 1/2 of it | 68 | 52,224 | 768 | 72 | −0.534% |

The observed order, from the number of faces, is 1.91 between the first two densities and 1.81 between the last two.

The size `4πR/56` is twice the wall edge of the circle. On a circle, `edges_per_turn` brings the wall edges down to `2πR/56`. A flat side has no curvature, so on the square the wall edges stay at the maximum size. The square therefore had 36 edges around it instead of 56, each twice as long as on the circle, and 198 faces instead of about 604.

### Proposed rule for sections with corners

Give every section the wall edge of the circle, scaled with the hydraulic diameter `D_h = 4A/P`:

- maximum size `π D_h / 56` on sections with flat sides
- `ceil(56 (L/D_h) / 25)` layers, as before

The length comes from the circle rule and not from a fit to the square. For the square it is the third row above, where the error is −0.53%.

## First duct round

### Predictions, written before any case ran

The two ducts test the proposed density rule. Both have a uniform inlet, and the developed gradient is fitted between 70% and 95% of the length. The exact values of `f Re` are 13.333 for the triangle and the series value for the rectangle. The pipe tests the two readings of the drop behind a uniform inlet on the frozen density. Its reference is an axisymmetric solve with a corner cell of 0.00625 R.

| Case | Section | L/D | Re | Density, viscosity | Quantity | Predicted error | Range |
| --- | --- | ---: | ---: | --- | --- | ---: | --- |
| Flat duct | 9 mm by 3 mm | 15 | 80 | 1100, 4e-6 | Developed gradient | −0.6% | −1.2 to 0% |
| Triangular duct | Equilateral, side 6 mm | 10 | 20 | 900, 1e-4 | Developed gradient | −0.6% | −1.2 to 0% |
| Uniform inlet pipe 2 | Radius 2.5 mm | 10 | 300 | 750, 2e-6 | Drop from 1 D, against the reference | +1.0% | −0.5 to +2.5% |
| | | | | | Drop from 2 D, against the reference | +0.3% | −0.5 to +1.0% |
| | | | | | Inlet-plane drop, copied, against the correlation | +1.5% | −2 to +4% |
| | | | | | Inlet-plane drop, extrapolated, against the correlation | +16% | +8 to +25% |

### Results of the first duct round

Each case ran once.

| Case | Cells | Quantity | Error | Predicted range | Inside |
| --- | ---: | --- | ---: | --- | --- |
| Flat duct | 34,612 | Developed gradient | −0.575% | −1.2 to 0% | Yes |
| Triangular duct | 22,103 | Developed gradient | −0.509% | −1.2 to 0% | Yes |
| Uniform inlet pipe 2 | 13,846 | Drop from 1 D, against the reference | +1.62% | −0.5 to +2.5% | Yes |
| | | Drop from 2 D, against the reference | +0.16% | −0.5 to +1.0% | Yes |
| | | Inlet-plane drop, copied, against the correlation | +2.67% | −2 to +4% | Yes |
| | | Inlet-plane drop, extrapolated, against the correlation | +17.39% | +8 to +25% | Yes |

All residuals met the limit of 10⁻⁵. The density rule holds on both unseen sections, with errors close to the −0.53% of the square.

The round also showed something that was not predicted. The copied inlet pressure damages the flow inside the pipe, which is why that proposal is withdrawn.

| Section | Reference | Extrapolated | Copied | Boundary layer solution | Correlation |
| --- | ---: | ---: | ---: | ---: | ---: |
| 1 D | 2.552 | +1.62% | −3.54% | 2.486 | 2.417 |
| 2 D | 2.141 | +0.16% | −2.31% | 2.097 | 2.025 |
| 3 D | 1.805 | −0.09% | −1.73% | 1.773 | 1.703 |
| 5 D | 1.228 | −0.26% | −1.30% | 1.212 | 1.161 |

The reference is 5.6% to 6.0% above the correlation in these rows, and 1.3% to 2.7% above the boundary layer solution. The correlation is a fit to the drop from the inlet, so subtracting two of its values magnifies its error. It should not be used to judge the drop between two sections.

The axisymmetric reference solves used the pinned OpenFOAM image with a 5° wedge, `Gauss linear` gradients and the version 1 schemes. Cells grew from the corner size to 0.05 D over the first diameter, then to 0.25 D at the outlet, and from the corner size at the wall to 0.04 R at the axis. The two smallest corner cells agree within 0.05% on every drop from 0.25 D onward.

## Second duct round

### The rule as it will be built

The [density rule](#proposed-rule-for-sections-with-corners) names flat sides. The mesher applies it from the geometry and not from the name of a shape. `edges_per_turn` = N gives a wall curve of radius r an edge of `2πr/N`. That equals `π D_h/N` only on a circle, where `r = D_h/2`. A wall that is flatter than that circle at any point gets longer edges, and a flat side gets no limit at all. So a swept section with such a wall gets the maximum size `π D_h/N`. A circle keeps the size that the request gives.

### Predictions, written before any case ran

Both sections are new. The half circle has a flat and a curved side. The ellipse has no flat side, but its long sides are flatter than the circle, so the rule refines it too. Both cases use N = 56, a uniform inlet and layers from the rule. The developed gradient is fitted between 70% and 95% of the length. The exact values of `f Re` are 15.767 for the half circle and 16.823 for the ellipse.

| Case | Section | L/D_h | Re | Density, viscosity | Predicted error of the developed gradient | Range |
| --- | --- | ---: | ---: | --- | ---: | --- |
| Half-circle duct | Radius 4 mm | 12 | 60 | 950, 5e-6 | −0.55% | −1.2 to 0% |
| Elliptic duct | Half axes 5 mm and 2.5 mm | 12 | 40 | 1050, 8e-6 | −0.55% | −1.2 to 0% |

### Results of the second duct round

Each case ran once, through `isogaze mesh` and `isogaze solve`. The request gave no useful size, 1 m, so the rule set both the size and the layers.

| Case | Size set by the rule | Layers | Cells | Error of the developed gradient | Inside the range |
| --- | ---: | ---: | ---: | ---: | --- |
| Half-circle duct | 0.274 mm | 27 | 21,978 | −0.320% | Yes |
| Elliptic duct | 0.363 mm | 27 | 23,868 | −0.251% | Yes |

Both errors are smaller than predicted. The flow runs through a faceted section that is 0.08% and 0.11% smaller than the exact one, which is part of the error.

The connector also reports the drop from [two hydraulic diameters inside](verification.md#behind-a-uniform-inlet). On the first uniform inlet pipe it gives 8.540 dynamic heads, and the axisymmetric reference gives 8.538. That pipe has the same 20,536 cells as before, so the rule leaves a circle alone. Its inlet-plane drop is 12.40 instead of 12.47, because the convection scheme has changed since the first round.

## Supported range

- **Straight round pipes, swept.** Within 0.4% from Re 1 to 1500 and L/D 5 to 30 at the default density.
- **Straight round pipes, tetrahedra at `D/16`.** Within 2% up to Re 1200 on the held-out cases, and 2.5% at Re 1500 on the reference pipe.
- **A bend.** One case, Re 200 and bend radius 5 R: 5% from a published correlation, with a discretisation uncertainty of about 4%. This does not show accuracy at other Reynolds numbers or tighter bends.
- **Junctions, branches, sudden changes of section and other complex parts.** No evidence. Results on straight pipes and beams do not transfer to them.
- **Beams.** Within 0.4% of a three-dimensional solution. Comparison with Euler-Bernoulli theory also includes the error of that theory.

## Which mesh to use

| Part | Default | Quick test |
| --- | --- | --- |
| Straight pipe | Sweep, 56 edges per turn | Sweep, 40 edges per turn: 5,024 cells, at most 0.6% on the reference pipe |
| Flow in a part that cannot be swept | Tetrahedra at `D/16` | `D/12.5`: 1.5% to Re 200 and 3.2% at Re 1500 on the reference pipe |
| Beam | Half of the thinnest side | The same mesh, which solves in under a second |

## Tolerances

Proposed and committed before the final confirming run. Both are tighter than before.

| Template | Before | Now | Reason |
| --- | ---: | ---: | --- |
| Laminar pipe | 8% | 4% | The largest error at the default density is 2.5%, at Re 1500 on tetrahedra. The coarse generated test meshes give −3.7% and −2.0% |
| Linear cantilever | 3% | 1.5% | The largest held-out difference from Euler-Bernoulli inside the range of that theory is 1.35%, at L/h 5 |

The flat beam (−3.4%) must fail against Euler-Bernoulli, because the theory does not hold for it. The version 1 cases keep their own tolerances.

## Version 1 wedge

The version 1 result stays at 0.323424 Pa, 1.07% above theory. Four runs on its own mesh, changing only the inlet, show where that comes from:

| Inlet velocity | Inlet pressure | Total against theory |
| --- | --- | ---: |
| Uniform (version 1) | `zeroGradient` (version 1) | +1.07% |
| Uniform | `fixedFluxExtrapolatedPressure` | +8.63% |
| Developed | `zeroGradient` | +0.08% |
| Developed | `fixedFluxExtrapolatedPressure` | +0.09% |

The gradient between the middle and 90% of the length is +0.10% in all four. The rest of the 1.07% is the loss of a uniform inlet flow that has to develop, which the Hagen-Poiseuille formula leaves out. A developed inlet removes it. The pressure condition alone makes the total worse, because it exposes the pressure peak where the uniform inlet meets the wall. A new version of the wedge case should use a developed inlet. Version 1 does not change.

## Related work

- Cortellessa, Giacomini and Huerta ([arXiv 2501.00450](https://arxiv.org/abs/2501.00450)) report that the cell-centred solver of OpenFOAM stops improving on triangular meshes, and reaches second order only on structured orthogonal quadrilaterals. Their cases and settings differ from ours, and they did not test pipes, prisms or polyhedra.
- Domino, Sakievich and Barone (2018, [doi 10.1016/j.compfluid.2018.12.002](https://doi.org/10.1016/j.compfluid.2018.12.002)) report, in the abstract, that hexahedra are better for aligned laminar flow and that prisms are nearly the same.
