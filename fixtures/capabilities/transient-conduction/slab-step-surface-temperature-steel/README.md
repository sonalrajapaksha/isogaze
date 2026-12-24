# Transient cooling of a steel slab with step surface temperature

## Problem

A planar steel slab of thickness $2L = 0.10\text{ m}$ ($L = 0.05\text{ m}$, $k = 50\text{ W/(m·K)}$, $\rho = 7850\text{ kg/m}^3$, $c_p = 490\text{ J/(kg·K)}$) initially at $T_i = 400\text{ K}$ has both faces suddenly held at $T_s = 300\text{ K}$ for $t > 0$. Evaluate centerline temperature $T(0, t)$ at $t = 100\text{ s}$ ($\text{Fo} = 0.5200$).

## Derivation

Exact Fourier series solution:
$$\frac{T(0, t) - T_s}{T_i - T_s} = \frac{4}{\pi} \sum_{n=0}^\infty \frac{(-1)^n}{2n+1} \exp\left(-\left(\frac{(2n+1)\pi}{2}\right)^2 \text{Fo}\right)$$

## Second-way verification

`compute_reference.py` integrates the 1D heat equation with Crank-Nicolson ($N = 80, M = 400$) and confirms agreement with the exact Fourier series to $<10^{-4}$.

The three spatial grids share a 0.5 s time step. The study uses successive centerline differences so the common time-integration error cancels. The smaller time step also resolves the initial surface heat pulse for the energy integral.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
