# Transient convective cooling of an aluminum slab

## Problem

An Aluminum 6061 slab ($2L = 80\text{ mm}$, $L = 40\text{ mm}$, $k = 167\text{ W/(m·K)}$, $\rho = 2700\text{ kg/m}^3$, $c_p = 896\text{ J/(kg·K)}$) initially at $T_i = 450\text{ K}$ is cooled on both faces by convection ($h = 2000\text{ W/(m}^2\text{·K)}$, $T_\infty = 300\text{ K}$, $\text{Bi} = 0.4790$). Evaluate centerline and surface temperatures at $t = 20\text{ s}$ ($\text{Fo} = 0.8629$).

## Derivation

Exact Sturm-Liouville eigenfunction series with roots $\zeta_n \tan\zeta_n = \text{Bi}$:
$$\frac{T(x, t) - T_\infty}{T_i - T_\infty} = \sum_{n=1}^\infty \frac{4\sin\zeta_n}{2\zeta_n + \sin(2\zeta_n)} e^{-\zeta_n^2 \text{Fo}} \cos\left(\frac{\zeta_n x}{L}\right)$$

## Second-way verification

`compute_reference.py` independently solves the 1D transient heat equation with a ghost-node Robin boundary condition using Crank-Nicolson ($N = 60, M = 300$) and confirms agreement at both $x=0$ and $x=L$ to $<2\times 10^{-4}$.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0.
