# Euler buckling of a clamped-free circular aluminum column

## Problem

A circular rod of Aluminum 6061-T6 ($E = 68900\text{ MPa}$, $\nu = 0.33$, $L = 1200\text{ mm}$, $d = 24\text{ mm}$) is clamped at $x=0$ and free at $x=L$ under a compressive axial tip load.

## Derivation

With $I = \pi d^4 / 64$ and effective length $L_e = 2L$:
$$P_{\text{cr}} = \frac{\pi^2 E I}{4 L^2}$$

## Second-way verification

`compute_reference.py` checks the Rayleigh quotient with $w(x) = 1 - \cos(\pi x / (2L))$ (exact) and verifies that the parabolic trial shape $w(x) = x^2$ produces the expected upper bound $3 E I / L^2 > P_{\text{cr}}$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
