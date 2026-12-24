# Elastoplastic expansion of a pressurized hollow copper sphere

## Problem

A hollow Copper C11000 sphere ($r_i = 1.0\text{ in}$, $r_o = 2.0\text{ in}$, $E = 117\text{ GPa}$, $\nu = 0.34$, elastic-perfectly-plastic $\sigma_y = 140\text{ MPa}$) is loaded by internal pressure $p$ with traction-free outer surface.

## Derivation

By spherical symmetry ($\sigma_\theta = \sigma_\phi$), von Mises and Tresca coincide exactly ($\sigma_\theta - \sigma_r = \sigma_y$) independently of $\nu$ (Hill 1950):
$$p_y = \frac{2\sigma_y}{3}\left(1 - \frac{r_i^3}{r_o^3}\right), \qquad p(c) = 2\sigma_y \ln\frac{c}{r_i} + \frac{2\sigma_y}{3}\left(1 - \frac{c^3}{r_o^3}\right), \qquad p_{\text{collapse}} = 2\sigma_y \ln\frac{r_o}{r_i}$$

The midwall plastic front gives an applied pressure of 167.4885636 MPa. The first-yield and collapse pressures are 81.66666667 MPa and 194.08121056 MPa. In the elastic shell, the Lamé stress difference `σθ − σr = σy (c/r)^3` gives 59.0625 MPa on the traction-free outer face. The model compares that equivalent stress. It also compares the mean equivalent plastic strain at the bore, `2(1 − ν)(σy/E)((c/ri)^3 − 1)`. To check the strain independently, integrate `d(r²u)/dr = r² tr(ε)` inward from the elastic interface, with `tr(ε) = (1 − 2ν)(σr + 2σθ)/E` by plastic incompressibility. Then subtract the elastic hoop strain from `u(ri)/ri` and double the difference. The mesh uses five angular and eight radial divisions.

`compute_reference.py` checks the load and response independently.

The reference tolerance is 3%. The data is licensed CC0-1.0.
