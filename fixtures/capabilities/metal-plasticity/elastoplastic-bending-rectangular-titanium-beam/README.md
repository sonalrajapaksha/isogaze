# Elastoplastic pure bending of a rectangular titanium beam

## Problem

A rectangular Ti-6Al-4V beam ($b = 20\text{ mm}$, $h = 40\text{ mm}$, $E = 113800\text{ MPa}$, $\nu = 0.342$, elastic-perfectly-plastic $\sigma_y = 880\text{ MPa}$) is subjected to pure bending until the elastic core shrinks to $y_e = h/4$ (half the depth yielded), and up to the fully plastic limit moment.

## Derivation

With linear strain $\varepsilon(y) = \kappa y$ and elastic-perfectly-plastic stress $\sigma(y) = \min(E\kappa |y|, \sigma_y)\operatorname{sgn}(y)$:
$$M_p = \frac{\sigma_y b h^2}{4}, \qquad M(y_e) = M_p\left(1 - \frac{1}{3}\left(\frac{2 y_e}{h}\right)^2\right)$$
At $y_e = h/4$, $M(h/4) = \frac{11}{12} M_p$.

## Second-way verification

`compute_reference.py` integrates $M = 2 b \int_0^{h/2} y \sigma(y)\,dy$ numerically via Simpson's rule across the elastic and plastic sub-intervals.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
