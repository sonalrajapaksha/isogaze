# Timoshenko bimetallic cantilever strip (Invar + Brass)

## Problem

A bimetallic cantilever strip of length $L = 100\text{ mm}$ and width $b = 10\text{ mm}$ consists of bonded layers of Invar ($t_1 = 1\text{ mm}, E_1 = 141000\text{ MPa}, \alpha_1 = 1.2\times 10^{-6}\text{ K}^{-1}$) and Brass ($t_2 = 1\text{ mm}, E_2 = 110000\text{ MPa}, \alpha_2 = 1.9\times 10^{-5}\text{ K}^{-1}$), with brass below invar to bend in the positive z direction, heated uniformly by $\Delta T = +50\text{ K}$.

## Derivation

Timoshenko's (1925) exact bimetallic beam theory with $m = t_1/t_2$, $n = E_1/E_2$, $h = t_1 + t_2$:
$$\kappa = \frac{6(\alpha_2 - \alpha_1)\Delta T (1 + m)^2}{h\left[3(1+m)^2 + (1+mn)(m^2 + 1/(mn))\right]}, \qquad w(L) = \frac{1}{2}\kappa L^2$$

## Second-way verification

`compute_reference.py` independently enforces axial force and bending moment equilibrium $\int \sigma(y)\,dy = 0$ and $\int y\sigma(y)\,dy = 0$ by solving the $2\times 2$ section linear system for $(\varepsilon_0, \kappa)$ and confirms agreement to $10^{-13}$.

## Tolerance and license

- Relative tolerance: `0.025` (2.5%, allowing for 3D anticlastic curvature at free edges).
- License: CC0-1.0.
