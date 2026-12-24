# Axially constrained steel bar under uniform heating

## Problem

A steel bar ($E = 210\text{ GPa}$, $\nu = 0.30$, $\alpha = 1.2\times 10^{-5}\text{ K}^{-1}$, $L = 0.5\text{ m}$, $0.04\text{ m} \times 0.04\text{ m}$) is fixed axially at $x=0$ and $x=L$, free to expand laterally, and heated uniformly by $\Delta T = +80\text{ K}$.

## Derivation

With $\varepsilon_{xx} = 0$ and $\sigma_{yy} = \sigma_{zz} = 0$:
$$\sigma_{xx} = -E \alpha \Delta T, \qquad \varepsilon_{yy} = \varepsilon_{zz} = -\frac{\nu}{E}\sigma_{xx} + \alpha \Delta T = (1 + \nu)\alpha \Delta T$$

The lateral strain is 0.001248. The case compares a displacement of 0.00004992 m on the free face, with the opposite symmetry face as the displacement origin.

## Second-way verification

`compute_reference.py` independently solves the full 3D isotropic Duhamel-Neumann linear system $\boldsymbol{\sigma} = \lambda(\text{tr}\boldsymbol{\varepsilon})\mathbf{I} + 2G\boldsymbol{\varepsilon} - (3\lambda+2G)\alpha\Delta T\mathbf{I}$ for $(\sigma_{xx}, \varepsilon_{yy})$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
