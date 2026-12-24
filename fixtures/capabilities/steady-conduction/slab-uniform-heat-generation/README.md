# Planar aluminum slab with uniform volumetric heat generation

## Problem

An Aluminum 6061 slab ($k = 167\text{ W/(m·K)}$) of total thickness $2L = 0.08\text{ m}$ generates uniform volumetric heat $q''' = 5\times 10^5\text{ W/m}^3$. Both faces ($x = \pm L$) are held at $T_s = 320\text{ K}$.

## Derivation

Integrating $k \frac{d^2 T}{dx^2} + q''' = 0$ with symmetry $T'(0) = 0$ and $T(\pm L) = T_s$:
$$T(x) = T_s + \frac{q'''}{2k}(L^2 - x^2), \qquad T_{\max} = T(0) = T_s + \frac{q''' L^2}{2k}, \qquad q''_s = q''' L$$

## Second-way verification

`compute_reference.py` solves the 1D finite-difference Poisson equation on $N=200$ intervals using Thomas's tridiagonal algorithm and verifies global energy conservation $2 q''_s = q''' (2L)$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
