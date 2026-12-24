# Flexural natural frequencies of a simply supported brass square plate

## Problem

A square thin plate of cartridge brass is simply supported ($w = 0$) along all four edges.
- Side lengths: $a = b = 0.4\text{ m}$, thickness: $t = 0.004\text{ m}$ ($a/t = 100$)
- Material: Cartridge brass, $E = 110\text{ GPa}$, $\nu = 0.34$, $\rho = 8530\text{ kg/m}^3$
- Unit system: SI (m, Pa, kg/m³, Hz)

## Derivation

Kirchhoff-Love thin-plate theory with flexural rigidity $D = \frac{E t^3}{12(1 - \nu^2)}$ and Navier mode shapes $W_{m,n}(x,y) = \sin(m\pi x/a)\sin(n\pi y/b)$ gives:
$$f_{m,n} = \frac{\pi}{2} \sqrt{\frac{D}{\rho t}} \left(\frac{m^2}{a^2} + \frac{n^2}{b^2}\right)$$

## Second-way verification

`compute_reference.py` independently computes $f_{1,1}$ and $f_{1,2}$ via 2D numerical quadrature of the plate bending strain energy and kinetic energy (Rayleigh quotient) and checks the exact ratio $f_{1,2}/f_{1,1} = 2.5$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0 (analytical derivation).
