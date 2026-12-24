# Axial natural frequencies of a fixed-free steel rod

## Problem

A circular cylindrical rod of structural steel is clamped axially at $x = 0$ and free at $x = L$.
- Length: $L = 1.2\text{ m}$, diameter: $d = 0.04\text{ m}$ ($L/d = 30$)
- Material: Structural steel, $E = 210\text{ GPa}$, $\nu = 0.30$, $\rho = 7850\text{ kg/m}^3$
- Unit system: SI (m, Pa, kg/m³, Hz)

## Derivation

The 1D longitudinal wave equation is $\rho \frac{\partial^2 u}{\partial t^2} = E \frac{\partial^2 u}{\partial x^2}$ with $u(0,t)=0$ and $\frac{\partial u}{\partial x}(L,t)=0$.
Separating variables gives wave speed $c = \sqrt{E/\rho} = 5172.194153\text{ m/s}$ and standing-wave frequencies:
$$f_n = \frac{2n - 1}{4L} \sqrt{\frac{E}{\rho}}, \quad n = 1, 2, 3, \dots$$

## Second-way verification

`compute_reference.py` independently verifies $f_1, f_2, f_3$ by:
1. Evaluating the Rayleigh quotient for $\phi_n(x) = \sin\left(\frac{(2n-1)\pi x}{2L}\right)$ via Simpson's rule.
2. Checking the exact frequency ratios $f_2/f_1 = 3$ and $f_3/f_1 = 5$.

## Tolerance and license

- Relative tolerance: `0.01` (1%), accounting for minor 3D Poisson lateral inertia ($O((d/L)^2) \approx 0.1\%$) and finite-element discretization.
- License: CC0-1.0 (analytical derivation).
