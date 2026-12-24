# Rotation-constrained copper plate with linear through-thickness temperature gradient

## Problem

A flat Copper C11000 plate ($E = 117\text{ GPa}$, $\nu = 0.34$, $\alpha = 1.65\times 10^{-5}\text{ K}^{-1}$, thickness $t = 0.25\text{ in} = 0.00635\text{ m}$) has zero in-plane displacement on opposing edges. The temperature gradient is symmetric around the stress-free temperature, so it creates no net membrane force. The bottom fixes the transverse displacement datum and the top can move through the thickness. A linear through-thickness temperature difference $\Delta T = 60\text{ K}$ is applied ($T(z) = T_0 + \Delta T \cdot z/t$, $z \in [-t/2, t/2]$).

## Derivation

Zero curvature with zero net membrane force gives $\sigma_{xx}(z) = \sigma_{yy}(z) = -\frac{E \alpha \Delta T}{1 - \nu} \frac{z}{t}$.
At the hot top surface $z = +t/2$:
$$\sigma_{\text{top}} = -\frac{E \alpha \Delta T}{2(1 - \nu)}, \qquad M = \frac{E \alpha \Delta T t^2}{12(1 - \nu)}$$

Integrating the stress gives an analytical edge moment per width of 589.716563 N·m/m. The case compares the top surface stress.

## Second-way verification

`compute_reference.py` integrates $\int_{-t/2}^{t/2} \sigma(z)\,dz = 0$ and $\int_{-t/2}^{t/2} (-z)\sigma(z)\,dz = M$ via Simpson's rule.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0.
