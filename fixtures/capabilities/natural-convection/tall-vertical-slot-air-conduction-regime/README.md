# Buoyancy-driven flow in a tall differentially heated air slot

## Problem

Air ($\text{Pr} = 0.71$, $\nu = 1.56\times 10^{-5}\text{ m}^2/\text{s}$, $\alpha = 2.20\times 10^{-5}\text{ m}^2/\text{s}$, $\beta = 3.33\times 10^{-3}\text{ K}^{-1}$) fills a tall vertical slot of width $W = 0.01\text{ m}$ and height $H = 0.20\text{ m}$ ($H/W = 20$) with $\Delta T = 10\text{ K}$ ($\text{Ra}_W = 951.84$).

## Derivation

In the Batchelor (1954) conduction regime, the mid-height temperature is linear ($\text{Nu}_W = 1.0$) and vertical momentum balance $\nu v''(x) = -g\beta \Delta T (\frac{1}{2} - \frac{x}{W})$ with $v(0)=v(W)=0$ and zero net mass flux yields:
$$v(x) = \frac{g \beta \Delta T W^2}{12 \nu} \frac{x}{W}\left(1 - \frac{x}{W}\right)\left(1 - 2\frac{x}{W}\right), \qquad v_{\max} = \frac{g \beta \Delta T W^2}{72\sqrt{3}\,\nu}$$

## Second-way verification

`compute_reference.py` integrates $\int_0^W v(x)\,dx = 0$ via Simpson's rule and checks the differential equation $\nu v''(x) = -g\beta(T(x)-T_0)$ at $x = W/4$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.

## Unsuitable comparison for the closed slot

This case fails and marks the limit of the capability. The reference holds for a slot without ends, and the ends of this slot carry extra heat. The [capability README](../README.md#cases-that-mark-the-limit) has the measurements.

**Unsuitable comparison, retained as a failure.** The closed aspect-20 slot measured Nu = 1.021. The infinite-slot reference is 1.0 with a 1.5% tolerance. The measured excess is 2.1% and follows the finite-end circulation in the aspect-ratio trials. The original reference and tolerance remain in `reference.json`.
