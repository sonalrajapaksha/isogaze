# Elastoplastic expansion of a pressurized hollow copper sphere

## Problem

A hollow Copper C11000 sphere ($r_i = 1.0\text{ in}$, $r_o = 2.0\text{ in}$, $E = 117\text{ GPa}$, $\nu = 0.34$, elastic-perfectly-plastic $\sigma_y = 140\text{ MPa}$) is loaded by internal pressure $p$ with traction-free outer surface.

## Derivation

By spherical symmetry ($\sigma_\theta = \sigma_\phi$), von Mises and Tresca coincide exactly ($\sigma_\theta - \sigma_r = \sigma_y$) independently of $\nu$ (Hill 1950):
$$p_y = \frac{2\sigma_y}{3}\left(1 - \frac{r_i^3}{r_o^3}\right), \qquad p(c) = 2\sigma_y \ln\frac{c}{r_i} + \frac{2\sigma_y}{3}\left(1 - \frac{c^3}{r_o^3}\right), \qquad p_{\text{collapse}} = 2\sigma_y \ln\frac{r_o}{r_i}$$

The pressure of the case is $p(c)$ for a plastic front at $c = 1.5\text{ in}$. Plastic strain keeps the volume, so the change of volume is elastic everywhere. Its integral from the inner wall to the elastic shell gives the hoop strain, and from it the equivalent plastic strain at the inner wall:
$$\bar\varepsilon^p(r_i) = 2(1-\nu)\frac{\sigma_y}{E}\left(\frac{c^3}{r_i^3} - 1\right) = 3.751282e-03$$

## Second-way verification

`compute_reference.py` integrates the change of volume numerically from the elastic shell inwards and compares the plastic strain with the formula. It also integrates spherical equilibrium by Simpson's rule for the pressure.

## Tolerance and license

- Relative tolerance: `0.05` (5 %) for the plastic strain, set before the first run.
- License: CC0-1.0.

## Correction

The case first expected a plastic strain of 0.0031 without a derivation. The first run gave 0.003645, so the value was derived again in the two ways above. Both give 3.751282e-03. The tolerance did not change. `reference.json` first listed three pressures that a solve does not return, and now lists the plastic strain.
