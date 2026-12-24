# Euler buckling of a pinned-pinned rectangular steel column

## Problem

A slender rectangular column of structural steel ($E = 210\text{ GPa}$, $\nu = 0.30$, $L = 1.5\text{ m}$, $b = 0.03\text{ m}$, $h = 0.015\text{ m}$) is pinned at both ends and loaded in uniaxial compression.

## Derivation

With minor-axis second moment of area $I = b h^3 / 12$, Euler's buckling equation $E I w'''' + P w'' = 0$ with $w(0)=w''(0)=w(L)=w''(L)=0$ yields:
$$P_{\text{cr},n} = \frac{n^2 \pi^2 E I}{L^2}, \quad n = 1, 2, \dots$$

## Second-way verification

`compute_reference.py` independently computes the Rayleigh energy quotient $P_{\text{cr},n} = \frac{\int_0^L EI(w_n'')^2 dx}{\int_0^L (w_n')^2 dx}$ via Simpson's rule and checks $P_{\text{cr},2}/P_{\text{cr},1} = 4$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
