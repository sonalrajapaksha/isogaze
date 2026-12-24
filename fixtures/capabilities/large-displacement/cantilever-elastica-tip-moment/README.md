# Pure bending of a slender steel cantilever into a quarter-circle

## Problem

A slender steel strip ($E = 200\text{ GPa}$, $\nu = 0.30$, $L = 1.0\text{ m}$, $b = 0.03\text{ m}$, $h = 0.006\text{ m}$, $I = b h^3 / 12$) is clamped at $x=0$ and loaded at the free tip by a pure bending moment $M = \frac{\pi E I}{2 L} = 169.646003\text{ N·m}$.

## Derivation

Under pure bending moment $M$, the curvature is uniform along the arc length $s \in [0, L]$: $\kappa = d\theta/ds = M / (EI) = \pi / (2L)$.
Thus the deformed centerline is an exact circular arc of radius $R = 2L/\pi$ spanning $\theta(L) = \pi/2$:
$$x(L) = R \sin(\pi/2) = \frac{2L}{\pi}, \qquad u_x = \frac{2L}{\pi} - L, \qquad u_z = R(1 - \cos(\pi/2)) = \frac{2L}{\pi}$$

The analytical tip rotation is 1.570796 rad. The comparison uses the two tip displacements. The mesh has two elements across the width and two through the thickness to resolve the pressure couple on the rotating tip.

## Second-way verification

`compute_reference.py` integrates the nonlinear elastica ODEs $dx/ds = \cos\theta$, $dz/ds = \sin\theta$, $d\theta/ds = M/(EI)$ by Simpson integration on each step ($N=400$) and verifies arc-length conservation and exact agreement to $10^{-10}$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
