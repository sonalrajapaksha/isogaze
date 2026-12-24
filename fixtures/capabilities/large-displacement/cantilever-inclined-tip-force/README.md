# Large deflection of a copper cantilever under an inclined 45-degree tip force

## Problem

A slender Copper C11000 strip ($E = 117\text{ GPa}$, $\nu = 0.34$, $L = 20\text{ in} = 0.508\text{ m}$, $b = 0.5\text{ in}$, $h = 0.1\text{ in}$) is clamped at $x=0$ and loaded at the tip by a dead force $P = 2.0 \frac{EI}{L^2} = 15.725775\text{ N}$ inclined at $\gamma = 45^\circ$ from the vertical (components $P_x = -P\sin 45^\circ$, $P_y = P\cos 45^\circ$).

## Derivation

With dead force $(P_x, P_y) = (-P\sin\gamma, P\cos\gamma)$, the exact elastica equation is:
$$\frac{d^2 \theta}{ds^2} + \frac{P}{EI} \cos(\theta - \gamma) = 0, \qquad \theta(0) = 0, \quad \theta'(L) = 0$$

## Second-way verification

`compute_reference.py` solves the BVP via RK4 shooting at $N=400$ and independently verifies the first integral $\frac{1}{2} (\theta'(0))^2 = \frac{P}{EI} (\sin(\theta_L - \gamma) + \sin\gamma)$ and convergence against $N=800$ ($<10^{-10}$).

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
