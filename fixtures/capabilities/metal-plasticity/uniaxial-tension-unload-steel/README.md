# Uniaxial elastoplastic tension and elastic unloading of a steel bar

## Problem

A structural steel bar ($E = 200\text{ GPa}$, $\nu = 0.30$, $\sigma_y = 250\text{ MPa}$, linear isotropic hardening modulus $H = 2.0\text{ GPa}$) is stretched uniaxially to total strain $\varepsilon_{\max} = 0.01$ and unloaded to zero stress.

## Derivation

Yield onset occurs at $\varepsilon_y = \sigma_y / E = 0.00125$. For $\varepsilon > \varepsilon_y$:
$$\varepsilon_p = \frac{\varepsilon_{\max} - \varepsilon_y}{1 + H / E}, \qquad \sigma_{\max} = \sigma_y + H \varepsilon_p$$
Elastic unloading to $\sigma = 0$ leaves permanent residual strain $\varepsilon_{\text{res}} = \varepsilon_p$.

## Second-way verification

`compute_reference.py` runs an incremental 1D radial return-mapping algorithm over 100 steps (loading to $\varepsilon_{\max}$ then unloading to $\sigma = 0$) and verifies exact agreement to $10^{-12}$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
