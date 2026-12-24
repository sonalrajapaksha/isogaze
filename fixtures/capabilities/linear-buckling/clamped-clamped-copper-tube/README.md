# Euler buckling of a clamped-clamped hollow copper tube

## Problem

A hollow circular tube of Copper C11000 ($E = 117\text{ GPa}$, $\nu = 0.34$) with length $L = 40\text{ in}$ ($1.016\text{ m}$), outer diameter $d_o = 1.0\text{ in}$, and inner diameter $d_i = 0.8\text{ in}$ is clamped at both ends (one end free to translate axially) under uniaxial compression.

The loaded end is fixed laterally. All its nodes share the same axial displacement, so the end translates along the tube axis without rotating.

## Derivation

With $I = \frac{\pi}{64}(d_o^4 - d_i^4)$ and effective length $L_e = L/2$:
$$P_{\text{cr}} = \frac{4 \pi^2 E I}{L^2}$$

## Second-way verification

`compute_reference.py` independently computes the Rayleigh quotient for $w(x) = 1 - \cos(2\pi x / L)$ via Simpson's rule and verifies exact agreement.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
