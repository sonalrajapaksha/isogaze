# Mesh study registered before the solve

A 480 mm cantilever has a 19.2 mm by 4.8 mm rectangular section, Young’s modulus 200 GPa and Poisson ratio 0.30. The entire root face is fixed. Each long horizontal face carries 614.4 N upward, distributed uniformly over its original area. A downward force of 614.4 N is spread over the tip face. All vectors stay fixed in the laboratory frame as the strip turns. The resultant at an internal cut changes sign along the strip, which gives a different curvature distribution from either load alone.

## Analytical comparison

Let s run from zero at the support to one at the tip. The strip rigidity EI uses I = bh³/12. The tip load times L²/(EI) is −4, and the distributed force per length times L³/(EI) is 8. Equilibrium gives θ″ = −[−4 + 8(1 − s)] cos θ, with θ(0) = 0 and θ′(1) = 0. Integrating L(cos θ − 1, sin θ) gives tip displacements of -0.0269335897459 m horizontally and -0.127002922383 m vertically. The analytical reference assumes a slender inextensible beam. Both displacement tolerances are 2%.

`compute_reference.py` uses fourth-order shooting from the free end and checks both coordinates independently by iterating the Green integral with kernel min(s,t) on 6,000 midpoint panels. The two answers must agree to 10⁻⁷ L.

## Registered convergence decision

The measured scalar is the mean vertical displacement on the tip face. Compare successive differences, since a three-dimensional strip has shear and clamp effects missing from the elastica. For the quadratic 20-node reduced-integration bricks the target is order 2 with order tolerance 0.5. On equal twofold refinements this requires decreasing successive differences and an observed order of at least 1.5. This is the only planned run.

The smooth centerline angle has a bounded second derivative, even at the sign change of the internal force. The free end takes a distributed face force with zero end moment. At the root the distributed force and the end force cancel each other’s bending moment to first order in the straight configuration. Three-dimensional clamping still interferes with transverse contraction at the edges. A quadratic interpolant reproduces constant curvature in the small-rotation bending limit. Its displacement derivative misses a smooth cubic term by order h². Integrating those strain and rotation errors along the span gives a second-order engineering target for the tip displacement. A fourth-order estimate from squared energy error requires a smooth dual solution and a work-conjugate functional. A tip-only average under this combination of loads does not guarantee that cancellation.

The structured grids have 6 × 2 × 1, 12 × 4 × 2 and 24 × 8 × 4 cells. The largest-to-smallest edge ratio is 16.67 on each, below the limit of 20. The two cells across the width on the first grid avoid a single unsupported row of reduced-integration bricks. Through-thickness refinement proceeds along with span and width. The force reversal makes the small-rotation dimensionless curvature −4s(1 − s), whose magnitude is at most one, so the leading relative edge sag is about 1/(8 × 6) on the first grid. The coarsest two squared span fractions are 0.0278 and 0.00694. These scales and their successive differences are comfortably above the 10⁻⁴ nonlinear residual target and six-digit result resolution if the leading coefficient is of order one. The residual measures force balance and does not directly bound displacement error. Cancellation or an unresolved boundary layer could still spoil the observed rate.

No solver values were used to choose the strip, loads, mesh sequence, measured quantity or criterion. A failed study is retained. License CC0-1.0.
