# Radial conduction in a hollow ceramic sphere with outer convection

## Problem

A hollow ceramic sphere ($k = 2.5\text{ W/(m·K)}$, $r_i = 0.05\text{ m}$, $r_o = 0.10\text{ m}$) has its inner surface fixed at $T_i = 500\text{ K}$ and its outer surface convecting to ambient fluid at $T_\infty = 300\text{ K}$ with $h = 25\text{ W/(m}^2\text{·K)}$.

## Derivation

Spherical conduction and outer convection resistances in series:
$$R_{\text{cond}} = \frac{1/r_i - 1/r_o}{4\pi k}, \qquad R_{\text{conv}} = \frac{1}{4\pi r_o^2 h}$$
$$Q = \frac{T_i - T_\infty}{R_{\text{cond}} + R_{\text{conv}}}, \qquad T_o = T_\infty + Q R_{\text{conv}}$$

The solver runs one octant and reports the outward rate with eight symmetry copies, yielding the whole-sphere heat rate of 314.159265 W.

## Second-way verification

`compute_reference.py` independently solves the general ODE solution $T(r) = C_1/r + C_2$ as a $2\times 2$ linear system enforcing $T(r_i)=T_i$ and $-k T'(r_o) = h(T(r_o)-T_\infty)$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
