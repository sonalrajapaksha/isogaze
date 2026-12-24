# Large deflection of an aluminum cantilever under dead vertical tip load

## Problem

A slender Aluminum 6061-T6 beam ($E = 68.9\text{ GPa}$, $\nu = 0.33$, $L = 0.5\text{ m}$, $b = 0.015\text{ m}$, $h = 0.003\text{ m}$) is clamped at $x=0$ and loaded at the tip by a vertical dead force $P = 3.0 \frac{E I}{L^2} = 27.904500\text{ N}$.
(Linear small-displacement theory predicts $u_y = L = 0.5\text{ m}$ and $u_x = 0$, which is severely wrong.)

## Derivation

The inextensible Euler elastica satisfies $\frac{d^2 \theta}{ds^2} + \frac{P}{EI} \cos\theta = 0$ with $\theta(0)=0$ and $\theta'(L)=0$.
First integration gives $\theta'(s) = \sqrt{\frac{2P}{EI}(\sin\theta_L - \sin\theta)}$, linking the load parameter $\alpha = P L^2 / (EI)$ directly to the tip angle $\theta_L$ via elliptic integrals.

## Second-way verification

`compute_reference.py` solves the boundary-value problem by RK4 shooting AND independently evaluates the elliptic integral relation $\sqrt{2\alpha} = \int_0^{\theta_L} \frac{d\theta}{\sqrt{\sin\theta_L - \sin\theta}}$ (via substitution $\sin\theta_L - \sin\theta = 2 k^2 \cos^2\phi$ to remove the integrable endpoint singularity) and checks $x(L)/L = \sqrt{2\sin\theta_L / \alpha}$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
