# Geometric stiffening of an axially restrained taut steel cable under uniform load

## Problem

An initially unstressed slender steel cable/rod ($E = 200\text{ GPa}$, cross-section $A = 10^{-4}\text{ m}^2$, span $L = 2.0\text{ m}$, negligible bending stiffness) is pinned against axial and transverse motion at both ends and carries a uniform transverse load $q = 500\text{ N/m}$.

## Derivation

In the shallow parabolic profile $y(x) = \frac{4\delta}{L^2} x (L - x)$, vertical equilibrium requires $T \delta = \frac{q L^2}{8}$, while axial elongation gives $\Delta L \approx \frac{1}{2}\int_0^L (y')^2 dx = \frac{8\delta^2}{3L}$ and $T = E A \frac{\Delta L}{L} = \frac{8 E A \delta^2}{3 L^2}$.
Eliminating $T$ yields the exact shallow-cable cubic solution:
$$\delta = \left(\frac{3 q L^4}{64 E A}\right)^{1/3}, \qquad T = \frac{q L^2}{8 \delta}$$

## Second-way verification

`compute_reference.py` computes the exact arc length $S(\delta) = \int_0^L \sqrt{1 + (y'(x))^2} dx$ via Simpson's rule and confirms the exact extensible-parabola equilibrium agrees with the shallow closed-form formula to $<0.05\%$ (since $\delta/L \approx 0.011$).

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
