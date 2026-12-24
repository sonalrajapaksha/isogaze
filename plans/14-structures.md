# Phase 14 — Structures

Requires Phase 13. Use the [physics build-out](../docs/product/full-platform/physics.md#structures).

1. Connect Code_Aster as the second route. Compare it with CalculiX on every capability that both have.
2. Solve assemblies: bonded, sliding and frictional contact, bolts with preload.
3. Add plasticity, large displacement, creep, rubber and temperature dependence, with fits from test data.
4. Add shells, beams, membranes and their connections to solids.
5. Add buckling, collapse, harmonic, random, spectrum and transient response.
6. Add thermal stress, then stress life, strain life, weld and vibration fatigue, then cracks.
7. Add the hand calculations and use them as a check on each solve.
8. Build the convergence assistant: show the cause, try allowed repairs, record each one.
9. Import Abaqus and Ansys structure models. Bridge to one commercial solver after legal review.

Exit with every structure row of the matrix at level 2, the daily ones at level 3, and contact, bolts, plasticity, modes and fatigue at level 4. 95% of the 50 assemblies solve without help, and B19, B21 and B27 pass for structures. If contact in the open engines stays below 80%, start the own solid engine of Phase 18 early.
