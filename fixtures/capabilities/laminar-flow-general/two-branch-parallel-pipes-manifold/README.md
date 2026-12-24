# Laminar flow split in a two-branch parallel pipe manifold

## Problem

Light oil ($\rho = 820\text{ kg/m}^3$, $\mu = 0.002\text{ Pa·s}$) enters a manifold at $Q_{\text{tot}} = 2.0\times 10^{-5}\text{ m}^3/\text{s}$ and splits between two parallel circular pipes of length $L = 40\text{ in}$ ($1.016\text{ m}$) with diameters $d_1 = 0.5\text{ in}$ and $d_2 = 0.75\text{ in}$ discharging to equal outlet pressure.

## Derivation

In the fully developed laminar Hagen-Poiseuille regime with common pressure drop $\Delta p$, hydraulic conductance scales as $d^4/L$:
$$Q_1 = Q_{\text{tot}} \frac{d_1^4}{d_1^4 + d_2^4}, \qquad Q_2 = Q_{\text{tot}} \frac{d_2^4}{d_1^4 + d_2^4}, \qquad \Delta p = \frac{128 \mu L Q_1}{\pi d_1^4}$$

## Second-way verification

`compute_reference.py` independently computes $\Delta p$ from both branches, verifies $\Delta p_1 = \Delta p_2$, checks mass conservation $Q_1 + Q_2 = Q_{\text{tot}}$, and confirms both branch Reynolds numbers are strictly laminar ($< 600$).

## Tolerance and license

- Relative tolerance: `0.02` (2%, accounting for minor junction entrance loss).
- License: CC0-1.0.
