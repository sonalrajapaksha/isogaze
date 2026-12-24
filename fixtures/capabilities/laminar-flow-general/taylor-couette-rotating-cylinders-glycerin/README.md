# Circular Couette flow between concentric rotating cylinders

## Problem

Glycerin-water mixture ($\rho = 1200\text{ kg/m}^3$, $\mu = 0.15\text{ Pa·s}$) fills the gap between concentric cylinders of height $H = 0.1\text{ m}$, inner radius $r_i = 0.04\text{ m}$ rotating at $\omega_i = 5\text{ rad/s}$, and stationary outer radius $r_o = 0.06\text{ m}$.

## Derivation

Exact azimuthal Navier-Stokes solution for steady laminar circular Couette flow:
$$u_\theta(r) = \frac{\omega_i r_i^2}{r_o^2 - r_i^2} \left(\frac{r_o^2}{r} - r\right), \qquad T = \frac{4\pi \mu H \omega_i r_i^2 r_o^2}{r_o^2 - r_i^2}$$

## Second-way verification

`compute_reference.py` independently computes the shear stress $\tau_{r\theta}(r) = \mu r \frac{d}{dr}(u_\theta / r)$ at both $r_i$ and $r_o$, verifying angular momentum conservation $T_i = T_o$, and confirms Taylor number is well below the Taylor-vortex instability threshold.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
