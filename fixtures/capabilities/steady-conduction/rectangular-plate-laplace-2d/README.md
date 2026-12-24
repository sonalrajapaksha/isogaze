# 2D steady Laplace conduction in a titanium rectangular plate

## Problem

A 2D rectangular plate of Titanium ($k = 21.9\text{ W/(m·K)}$, width $W = 0.3\text{ m}$, height $H = 0.2\text{ m}$) is held at $T_{\text{base}} = 273.15\text{ K}$ on $x=0$, $x=W$, and $y=0$, and at $T(x,H) = T_{\text{base}} + 100 \sin(\pi x / W)$ on the top edge $y=H$.

## Derivation

Separation of variables for $\nabla^2 T = 0$ yields the exact single-mode solution:
$$T(x,y) = T_{\text{base}} + \Delta T \frac{\sinh(\pi y / W)}{\sinh(\pi H / W)} \sin\left(\frac{\pi x}{W}\right)$$
The center temperature is $T(W/2, H/2)$ and the heat rate entering the top edge per unit thickness is:
$$Q' = \int_0^W k \frac{\partial T}{\partial y}\bigg|_{y=H} dx = 2 k \Delta T \coth\left(\frac{\pi H}{W}\right)$$

## Second-way verification

`compute_reference.py` solves the 2D 5-point finite-difference Laplace equation on a $60\times 40$ grid using Gauss-Seidel relaxation and confirms agreement at $(W/2, H/2)$ within $0.05\%$.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0.
