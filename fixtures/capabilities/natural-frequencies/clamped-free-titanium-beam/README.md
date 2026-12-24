# Flexural natural frequencies of a clamped-free titanium cantilever

## Problem

A rectangular cantilever beam of Ti-6Al-4V is clamped at $x=0$ and free at $x=L$.
- Length: $L = 0.5\text{ m}$, width: $b = 0.015\text{ m}$, height: $h = 0.008\text{ m}$ ($L/h = 62.5$)
- Material: Ti-6Al-4V, $E = 113.8\text{ GPa}$, $\nu = 0.342$, $\rho = 4430\text{ kg/m}^3$
- Unit system: SI (m, Pa, kg/m³, Hz)

## Derivation

Euler-Bernoulli clamped-free boundary conditions yield the transcendental frequency equation:
$$\cos(\lambda)\cosh(\lambda) + 1 = 0$$
The first two positive roots are $\lambda_1 = 1.8751040687$ and $\lambda_2 = 4.6940911330$, giving:
$$f_n = \frac{\lambda_n^2}{2\pi L^2} \sqrt{\frac{E I}{\rho A}}$$

## Second-way verification

`compute_reference.py` solves $\cos(\lambda)\cosh(\lambda) + 1 = 0$ from scratch using bisection and checks $f_1$ against the analytical Rayleigh upper bound using $\phi(x) = 1 - \cos(\pi x / (2L))$, which gives $\lambda_{\text{Rayleigh}}^2 = \frac{\pi^2}{4\sqrt{3 - 8/\pi}}$ (within $4.3\%$ above $\lambda_1^2$).

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0 (analytical derivation).
