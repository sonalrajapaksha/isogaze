# Transient cooling of a long circular titanium rod

## Problem

A long solid circular Ti-6Al-4V rod ($R = 1.0\text{ in} = 0.0254\text{ m}$, $k = 6.7\text{ W/(m·K)}$, $\rho = 4430\text{ kg/m}^3$, $c_p = 526\text{ J/(kg·K)}$) initially at $T_i = 500\text{ K}$ has its outer cylindrical surface suddenly held at $T_s = 300\text{ K}$. Evaluate centerline temperature $T(0, t)$ at $t = 60\text{ s}$ ($\text{Fo} = 0.2674$).

## Derivation

Exact cylindrical Bessel series using the positive zeros $\lambda_n$ of $J_0(\lambda) = 0$:
$$\frac{T(0, t) - T_s}{T_i - T_s} = \sum_{n=1}^\infty \frac{2}{\lambda_n J_1(\lambda_n)} e^{-\lambda_n^2 \text{Fo}}$$

## Second-way verification

`compute_reference.py` independently solves the 1D axisymmetric cylindrical heat equation via Crank-Nicolson ($N = 60, M = 300$, with L'Hopital $2\partial_{rr} T$ at $r=0$) and confirms agreement to $<5\times 10^{-4}$.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0.
