# Resonant base excitation of a titanium cantilever beam

## Problem

A Ti-6Al-4V cantilever beam ($L = 0.4\text{ m}$, $b = 0.015\text{ m}$, $h = 0.008\text{ m}$, $E = 113.8\text{ GPa}$, $\rho = 4430\text{ kg/m}^3$, modal damping $\zeta = 0.03$) is driven by harmonic base acceleration $a_b = 10\text{ m/s}^2$ at its fundamental bending frequency $f_1 = 40.9373\text{ Hz}$.

## Derivation

With tip-normalized fundamental cantilever mode shape $\tilde{\phi}_1(x) = \phi_1(x)/\phi_1(L)$, the modal participation factor is $\Gamma_1 = \frac{\int_0^L \tilde{\phi}_1 dx}{\int_0^L \tilde{\phi}_1^2 dx} = 1.565984$, giving resonant relative tip displacement amplitude:
$$|w_{\text{rel}}(L)| = \frac{\Gamma_1 a_b}{2 \zeta \omega_1^2}$$

## Second-way verification

`compute_reference.py` computes $\lambda_1$ by bisection, integrates $\Gamma_1$ via Simpson's rule, and checks the well-known exact analytical value $\Gamma_1 = \frac{2 \sigma_1}{\lambda_1 \cdot \frac{1}{2} \phi_1(L)} \approx 1.56598$.

## Tolerance and license

- Relative tolerance: `0.025` (2.5%).
- License: CC0-1.0.
