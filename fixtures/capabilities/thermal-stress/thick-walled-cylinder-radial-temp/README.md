# Plane-strain thermal stress in a hollow titanium cylinder

## Problem

A long hollow Ti-6Al-4V cylinder ($r_i = 0.02\text{ m}$, $r_o = 0.05\text{ m}$, $E = 113.8\text{ GPa}$, $\nu = 0.342$, $\alpha = 8.6\times 10^{-6}\text{ K}^{-1}$) under plane strain with traction-free inner and outer walls carries the steady radial logarithmic temperature profile $T(r) = T_o + \Delta T \frac{\ln(r_o/r)}{\ln(r_o/r_i)}$ with $\Delta T = +100\text{ K}$.

## Derivation

From Timoshenko & Goodier's axisymmetric plane-strain thermoelastic solution:
$$\sigma_{\theta\theta}(r) = \frac{\alpha E \Delta T}{2(1-\nu)\ln(r_o/r_i)}\left[1 - \ln\frac{r_o}{r} - \frac{r_i^2}{r_o^2 - r_i^2}\left(1 + \frac{r_o^2}{r^2}\right)\ln\frac{r_o}{r_i}\right]$$
Evaluating at $r = r_i$ (compressive) and $r = r_o$ (tensile):
$$\sigma_{\theta\theta}(r_i) = \frac{\alpha E \Delta T}{2(1-\nu)}\left(\frac{1}{\ln(r_o/r_i)} - \frac{2 r_o^2}{r_o^2 - r_i^2}\right), \qquad \sigma_{\theta\theta}(r_o) = \frac{\alpha E \Delta T}{2(1-\nu)}\left(\frac{1}{\ln(r_o/r_i)} - \frac{2 r_i^2}{r_o^2 - r_i^2}\right)$$

## Second-way verification

`compute_reference.py` integrates $\int_{r_i}^{r_o} \sigma_{\theta\theta}(r)\,dr$ via Simpson's rule and confirms zero net hoop force (required by traction-free radial boundaries).

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
