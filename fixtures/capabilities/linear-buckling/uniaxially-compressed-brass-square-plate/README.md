# Uniaxial buckling of a simply supported square brass plate

## Problem

A thin square plate of cartridge brass ($E = 110\text{ GPa}$, $\nu = 0.34$, $a = b = 0.5\text{ m}$, $t = 0.005\text{ m}$) is simply supported ($w=0$) on all four edges and subjected to uniform uniaxial edge compression $N_x$ along $x=0$ and $x=a$.

The solid mesh pins the four mid-thickness edge lines so the edges can rotate. The compressive force is distributed across the loaded face.

## Derivation

From Bryan's plate buckling solution with flexural rigidity $D = \frac{E t^3}{12(1 - \nu^2)}$:
$$N_{x,\text{cr}} = \min_{m \ge 1} \left(\frac{m b}{a} + \frac{a}{m b}\right)^2 \frac{\pi^2 D}{b^2}$$
For a square plate ($a = b$), the minimum occurs at $m = 1$ with buckling coefficient $k_c = 4$, giving $N_{x,\text{cr}} = \frac{4\pi^2 D}{b^2}$ and total critical force $P_{\text{cr}} = N_{x,\text{cr}} b$.

## Second-way verification

`compute_reference.py` independently computes $N_{x,\text{cr}}$ by 2D numerical quadrature of the plate bending energy divided by the geometric potential integral $\iint (\partial w/\partial x)^2 dx dy$ for $w(x,y) = \sin(\pi x/a)\sin(\pi y/b)$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
