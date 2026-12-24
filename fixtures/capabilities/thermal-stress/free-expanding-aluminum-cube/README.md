# Stress-free uniform thermal expansion of an aluminum block

## Problem

An Aluminum 6061-T6 block ($100\text{ mm} \times 80\text{ mm} \times 60\text{ mm}$, $E = 68900\text{ MPa}$, $\nu = 0.33$, $\alpha = 2.36\times 10^{-5}\text{ K}^{-1}$) with minimal statically determinate rigid-body constraints is heated uniformly by $\Delta T = +120\text{ K}$.

## Derivation

Unconstrained uniform heating produces pure isotropic thermal strain $\varepsilon_{xx} = \varepsilon_{yy} = \varepsilon_{zz} = \alpha \Delta T$, elongation $\Delta L_x = \alpha L_x \Delta T$, and zero stress everywhere.

## Second-way verification

`compute_reference.py` verifies linearized volumetric expansion $3\alpha\Delta T$ against exact $(1+\alpha\Delta T)^3 - 1$ within $0.3\%$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%) on elongation.
- License: CC0-1.0.
