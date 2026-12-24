# Buoyancy-driven flow in a tall differentially heated water slot

## Problem

Water ($\rho = 998\text{ kg/m}^3$, $\nu = 1.004\times 10^{-6}\text{ m}^2/\text{s}$, $\alpha = 1.43\times 10^{-7}\text{ m}^2/\text{s}$, $\beta = 2.07\times 10^{-4}\text{ K}^{-1}$, $\text{Pr} = 7.0$) fills a tall vertical slot of width $W = 0.25\text{ in}$ ($0.00635\text{ m}$) and height $H = 5.0\text{ in}$ with $\Delta T = 2.0\text{ K}$.

## Derivation

Exact Batchelor (1954) cubic velocity profile gives peak velocity $v_{\max} = \frac{g \beta \Delta T W^2}{72\sqrt{3}\,\nu}$ and hot-wall shear stress $\tau_w = \mu v'(0) = \frac{\rho g \beta \Delta T W}{12}$.

## Second-way verification

`compute_reference.py` evaluates $v'(0)$ via finite difference of $v(x)$ and verifies exact agreement with $\tau_w$ and $\text{Ra}_W < 10^4$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.

## Unsuitable comparison for the closed slot

This case fails and marks the limit of the capability. The reference holds for a slot without ends, and the ends of this slot carry extra heat. The [capability README](../README.md#cases-that-mark-the-limit) has the measurements.

**Unsuitable comparison, retained as a failure.** The closed aspect-20 slot gave Nu about 1.308 after 10,000 and 20,000 iterations against an infinite-slot value of 1.0 within 2%. Heat imbalance grew from 0.9% to 1.3% and velocity still changed. This run supplies no settled reference value. The original reference and tolerance remain in `reference.json`.
