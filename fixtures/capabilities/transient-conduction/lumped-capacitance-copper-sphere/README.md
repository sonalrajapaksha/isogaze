# Lumped-capacitance convective cooling of a copper sphere

## Problem

A Copper sphere ($r = 0.01\text{ m}$, $\rho = 8960\text{ kg/m}^3$, $c_p = 385\text{ J/(kg·K)}$, $k = 385\text{ W/(m·K)}$) initially at $T_i = 500\text{ K}$ cools in air ($T_\infty = 300\text{ K}$, $h = 20\text{ W/(m}^2\text{·K)}$). The Biot number is $\text{Bi} = h(r/3)/k = 1.73\times 10^{-4} \ll 0.1$.

## Derivation

With time constant $\tau = \frac{\rho c_p r}{3 h} = 574.9333\text{ s}$:
$$T(t) = T_\infty + (T_i - T_\infty) e^{-t / \tau}$$

## Second-way verification

`compute_reference.py` solves the exact 1D spherical Sturm-Liouville transcendental equation $1 - \zeta_1 \cot\zeta_1 = \text{Bi}_r$ for the first eigenmode and confirms the exact 3D conduction center temperature agrees with lumped capacitance to $<0.02\%$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
