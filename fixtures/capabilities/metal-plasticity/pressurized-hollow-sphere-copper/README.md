# Elastoplastic expansion of a pressurized hollow copper sphere

## Problem

A hollow Copper C11000 sphere ($r_i = 1.0\text{ in}$, $r_o = 2.0\text{ in}$, $E = 117\text{ GPa}$, $\nu = 0.34$, elastic-perfectly-plastic $\sigma_y = 140\text{ MPa}$) is loaded by internal pressure $p$ with traction-free outer surface.

## Derivation

By spherical symmetry ($\sigma_\theta = \sigma_\phi$), von Mises and Tresca coincide exactly ($\sigma_\theta - \sigma_r = \sigma_y$) independently of $\nu$ (Hill 1950):
$$p_y = \frac{2\sigma_y}{3}\left(1 - \frac{r_i^3}{r_o^3}\right), \qquad p(c) = 2\sigma_y \ln\frac{c}{r_i} + \frac{2\sigma_y}{3}\left(1 - \frac{c^3}{r_o^3}\right), \qquad p_{\text{collapse}} = 2\sigma_y \ln\frac{r_o}{r_i}$$

## Second-way verification

`compute_reference.py` integrates spherical equilibrium $\frac{d\sigma_r}{dr} = \frac{2\sigma_y}{r}$ over $[r_i, c]$ via Simpson's rule and matches continuity of $\sigma_r(c)$ with the outer elastic shell on $[c, r_o]$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
