# Flexural natural frequencies of a simply supported aluminum beam

## Problem

A slender rectangular beam of Aluminum 6061-T6 is simply supported at both ends ($x=0$ and $x=L$), vibrating in its weak bending plane ($h=10\text{ mm}$).
- Length: $L = 800\text{ mm}$, width: $b = 20\text{ mm}$, height: $h = 10\text{ mm}$ ($L/h = 80$)
- Material: Al 6061-T6, $E = 68900\text{ MPa}$, $\nu = 0.33$, $\rho = 2.70\times 10^{-9}\text{ tonne/mm}^3$ ($2700\text{ kg/m}^3$)
- Unit system: mm, MPa, tonne (reported frequency in Hz)

## Derivation

For an Euler-Bernoulli beam with $I = b h^3 / 12$ and $A = b h$, pinned-pinned boundary conditions yield $\phi_n(x) = \sin(n\pi x / L)$ and:
$$f_n = \frac{n^2 \pi}{2 L^2} \sqrt{\frac{E I}{\rho A}}, \quad n = 1, 2, \dots$$

## Second-way verification

`compute_reference.py` independently computes the Timoshenko shear-and-rotary-inertia corrected frequency:
$$\frac{f_{\text{Timo},n}}{f_{\text{EB},n}} \approx \left(1 + \frac{n^2 \pi^2 I}{A L^2}\left(1 + \frac{E}{k_s G}\right)\right)^{-1/2}, \quad k_s = \frac{5}{6}$$
and confirms the Euler-Bernoulli and Timoshenko values agree within $0.05\%$ for mode 1 and $0.2\%$ for mode 2, and checks $f_2/f_1 = 4$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0 (analytical derivation).
