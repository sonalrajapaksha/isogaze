# Laminar natural convection on a vertical isothermal plate in water

## Problem

An isothermal vertical plate of height $L = 100\text{ mm}$ is immersed in quiescent water ($\text{Pr} = 7.0$) at $\text{Ra}_L = 10^6$ ($\text{Gr}_L = \text{Ra}_L / \text{Pr}$).

## Derivation

Ostrach's (1953) exact laminar boundary-layer similarity ODEs:
$$f''' + 3 f f'' - 2 (f')^2 + \theta = 0, \qquad \theta'' + 3 \text{Pr} f \theta' = 0$$
with $f(0) = f'(0) = 0, \theta(0) = 1$ and $f'(\infty) = \theta(\infty) = 0$ give $-\theta'(0) = 1.053806$ and exact average Nusselt number:
$$\overline{\text{Nu}}_L = \frac{4}{3} (-\theta'(0)) \left(\frac{\text{Gr}_L}{4}\right)^{1/4} = 19.3157$$

## Second-way verification

`compute_reference.py` solves the Ostrach ODEs via Newton-RK4 shooting AND compares against the independent Churchill-Chu (1975) laminar correlation $\overline{\text{Nu}}_L = 0.68 + \frac{0.670 \text{Ra}_L^{1/4}}{(1 + (0.492/\text{Pr})^{9/16})^{4/9}}$ (agrees within $4\%$, and its boundary-layer term agrees within $0.3\%$).

## Tolerance and license

- Relative tolerance: `0.03` (3%).
- License: CC0-1.0.
