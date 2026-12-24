# Fully developed square duct migration

This case measures **pressure loss** over a 20 mm length of 20 mm square duct. Both engines receive a fully developed 1 mm/s mean inlet, stationary no-slip walls, and zero gauge pressure at the opposite end. No boundary sets the inlet pressure. The case checks the difference in area-weighted mean pressure between those two sections. The 5% threshold was fixed before any study run.

For side length $a$, length $L$, dynamic viscosity $\\mu=0.1$ Pa s and mean speed $U$, the exact square-duct solution is

$$
\\Delta p = \\frac{12\\mu U L}{a^2}
\\left(1-\\frac{192}{\\pi^5}\\sum_{n=1,3,5,\\ldots}\\frac{\\tanh(n\\pi/2)}{n^5}\\right)^{-1}.
$$

Integrating the separated sine modes of the no-slip Poisson equation for axial velocity gives this relation. The first 200 odd modes give **0.142270768847 Pa**. The velocity calculation uses the mesh section and the prescribed mean speed. It never reads the reference pressure.

## Reproduce the comparison

Copy this folder to a writable location. Follow the [engine store drill](../../../../docs/pipeline/engine-store.md) with the project’s OpenFOAM digest, change only the digest to the Elmer receipt, and write the second output to a different file. Repeat in fresh copies with each maximum mesh size in [the measurements](refinement.json). The receipt digests and the mesh hashes identify each pair. Both consume the same Gmsh linear tetrahedra. OpenFOAM forms control volumes around the nodes, while Elmer uses linear nodal finite elements.

## Outlet diagnosis

All 12 perimeter inlet nodes in the previous uniform Elmer run carried the full 1 mm/s at the junction with the no-slip walls. Its outlet flow was set by continuity, so that check could not establish pressure accuracy. In the new case the developed profile vanishes at the rim. Piecewise linear triangles integrate the average of their three nodal speeds exactly. Elmer normalizes this integral to the requested mean.

A free tangential velocity at a normal traction outlet allowed transverse motion in the developed solution. On the 8,395 tetrahedron mesh its maximum was 0.318 mm/s, nearly one third of the mean speed. Setting only the two transverse outlet components to zero for a developed inlet reduced the pressure error from 10.22% to 5.03% at fixed mesh, solver settings and normal traction. Further refinement is necessary to meet the 5% limit.

The [migration record](comparison.json) includes mass balance, convergence and the independent pressure check. The intermediate failures are retained in the refinement data. This experiment covers the straight developed duct and leaves the developing entrance problem outside the pressure comparison.

## Shared mesh results

| Maximum edge request | Tetrahedra | OpenFOAM loss (Pa) | OpenFOAM error | Elmer loss (Pa) | Elmer error |
| --- | ---: | ---: | ---: | ---: | ---: |
| 2.500 mm | 2,945 | 0.13716842 | 3.59% | 0.13258159 | 6.81% |
| 1.667 mm | 8,395 | 0.13896775 | 2.32% | 0.13511165 | 5.03% |
| 1.250 mm | 18,365 | 0.14022441 | 1.44% | 0.13680539 | 3.84% |
| 1.111 mm | 25,502 | 0.14054838 | 1.21% | 0.13733949 | 3.47% |

OpenFOAM was closer on all four meshes. Both underestimated the pressure loss. On the shipped mesh the difference was 0.00320889 Pa and the sum of their absolute errors was 0.00665366 Pa. Both passed the independent 5% check. The finest OpenFOAM solve took 28.3 seconds and the Elmer solve took 10.9 seconds. Elmer reused the geometry, mesh and physical case and ran the solve and checks again. The Elmer run used linear tetrahedra. The comparison does not isolate spatial order from the inlet representation or stabilization.
