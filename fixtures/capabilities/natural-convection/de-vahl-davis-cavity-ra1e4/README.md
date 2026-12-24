# Differentially heated square air cavity at Ra = 10^4 (de Vahl Davis benchmark)

## Problem

2D square cavity ($L = 0.04\text{ m}$) filled with air ($\text{Pr} = 0.71$) with isothermal hot left wall and cold right wall, adiabatic top and bottom walls, and $\text{Ra} = 10^4$.

## Reference source

G. de Vahl Davis (1983), *Int. J. Numer. Meth. Fluids* 3(3):249–264, Table I:
- $\overline{\text{Nu}} = 2.243$
- $u_{\max} L / \alpha = 16.178$
- $v_{\max} L / \alpha = 19.617$

## Second-way verification

`compute_reference.py` cross-checks $\overline{\text{Nu}} = 2.243$ against the independent Berkovsky-Polevikov cavity correlation $\text{Nu}_{\text{BP}} = 0.18 \left(\frac{\text{Pr}}{0.2 + \text{Pr}} \text{Ra}\right)^{0.29}$ (agrees within $8\%$).

## Tolerance and license

- Relative tolerance: `0.025` on $\overline{\text{Nu}}$, `0.03` on peak velocities.
- License: Benchmark numbers cited from published literature (de Vahl Davis 1983); case definition CC0-1.0.
