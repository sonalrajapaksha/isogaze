# Continuous aluminum bar under axial harmonic tip force

## Problem

An Aluminum 6061-T6 bar ($L = 1.0\text{ m}$, $A = 4\times 10^{-4}\text{ m}^2$, $E = 68.9\text{ GPa}$, $\rho = 2700\text{ kg/m}^3$, structural loss factor $\eta = 0.04$) is fixed at $x=0$ and driven axially at $x=L$ by $F_0 = 1000\text{ N}$ at $f = 800\text{ Hz}$.

## Derivation

With complex modulus $E^* = E(1 + i\eta)$ and complex wavenumber $k^* = \Omega \sqrt{\rho / E^*}$, the exact 1D harmonic wave solution at $x=L$ is:
$$u(L) = \frac{F_0}{E^* A k^*} \tan(k^* L)$$

## Second-way verification

`compute_reference.py` independently sums the first 500 axial eigenmodes $\sum_{n=1}^{60} \frac{2 F_0 / (\rho A L)}{\omega_n^2 (1 + i\eta) - \Omega^2}$ and confirms agreement with the exact closed-form wave solution to $< 5\times 10^{-4}$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
