# Elastoplastic pure torsion of a solid circular brass shaft

## Problem

A solid circular shaft of Cartridge Brass ($R = 0.025\text{ m}$, $L = 0.5\text{ m}$, $E = 110\text{ GPa}$, $\nu = 0.34$, elastic-perfectly-plastic $\sigma_y = 200\text{ MPa}$, von Mises shear yield $\tau_y = \sigma_y / \sqrt{3}$) is twisted until the elastic core radius reaches $r_e = R/2$, and up to the fully plastic limit torque.

## Derivation

With $\tau(r) = \tau_y (r/r_e)$ for $r \le r_e$ and $\tau(r) = \tau_y$ for $r_e < r \le R$:
$$T_p = \frac{2\pi}{3} \tau_y R^3, \qquad T(r_e) = T_p \left(1 - \frac{1}{4}\left(\frac{r_e}{R}\right)^3\right)$$
At $r_e = R/2$, $T(R/2) = \frac{31}{32} T_p$.

## Second-way verification

`compute_reference.py` integrates $T = \int_0^R 2\pi r^2 \tau(r)\,dr$ via Simpson's rule across $[0, r_e]$ and $[r_e, R]$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
