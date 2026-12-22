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

Two more tetrahedral runs, made later for the [accuracy range check](verification.md#accuracy-range), set the range in which tetrahedra are accurate. They had no prediction, and the settings and density are the frozen ones. The reports passed.

| Case | Cells | Error | Developed gradient |
| --- | ---: | ---: | ---: |
| Viscous pipe, Re 1, tetrahedra | 38,001 | −1.155% | −1.241% |
| Reference pipe, Re 20, tetrahedra | 19,238 | −0.700% | −0.674% |

| Case | Elements | Against 3D | Predicted range | Inside | Against Euler-Bernoulli | Report |
| --- | ---: | ---: | --- | --- | ---: | --- |
| Deep beam, L/h 5 | 381 | −0.395% | −0.8 to 0% | Yes | +1.345% | Pass |
| Upright section, L/h 10 | 2,552 | −0.048% | −0.4 to 0% | Yes | +0.404% | Pass |
| Flat beam, L/h 20 | 4,521 | −0.314% | −0.6 to 0% | Yes | −3.440% | Fail |
| Slender beam, L/h 40 | 2,382 | −0.005% | −0.2 to 0% | Yes | +0.018% | Pass |

The beam settings hold on every case. The flat beam fails its report because Euler-Bernoulli theory is 3.1% away from the three-dimensional solution there, not because of the mesh.

The flow settings do not hold in general. The reference pipe has a Reynolds number of 20, where convection errors are too small to see.
