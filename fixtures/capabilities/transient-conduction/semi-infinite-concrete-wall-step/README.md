# Transient step heating of a thick semi-infinite concrete wall

## Problem

A $1.0\text{ m}$ thick concrete wall ($k = 1.4\text{ W/(m·K)}$, $\rho = 2300\text{ kg/m}^3$, $c_p = 880\text{ J/(kg·K)}$) initially at $T_i = 290\text{ K}$ has its front face $x=0$ suddenly raised to $T_s = 390\text{ K}$. Evaluate $T(x = 0.05\text{ m}, t = 1800\text{ s})$ and surface heat flux $q''(0, 1800\text{ s})$.

## Derivation

With thermal penetration depth $\sqrt{4\alpha t} = 0.0706\text{ m} \ll 1.0\text{ m}$, the exact semi-infinite similarity solution holds:
$$T(x, t) = T_s + (T_i - T_s) \operatorname{erf}\left(\frac{x}{2\sqrt{\alpha t}}\right), \qquad q''(0, t) = \frac{k(T_s - T_i)}{\sqrt{\pi \alpha t}}$$

## Second-way verification

`compute_reference.py` integrates the finite $1.0\text{ m}$ slab via Crank-Nicolson ($N = 100, M = 300$) and verifies both agreement at $x = 0.05\text{ m}$ and that the back-wall temperature change is $< 10^{-8}\text{ K}$.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0.
