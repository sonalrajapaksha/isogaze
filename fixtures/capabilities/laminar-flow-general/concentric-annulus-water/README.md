# Fully developed laminar water flow in a concentric circular annulus

## Problem

Water ($\rho = 998\text{ kg/m}^3$, $\mu = 1.002\times 10^{-3}\text{ Pa·s}$) flows axially through a concentric annulus with inner radius $r_i = 10\text{ mm}$, outer radius $r_o = 25\text{ mm}$, length $L = 500\text{ mm}$, and pressure drop $\Delta p = 1.0\text{ Pa}$.

## Derivation

Solving $\frac{\mu}{r}\frac{d}{dr}\left(r \frac{du}{dr}\right) = \frac{dp}{dx}$ with $u(r_i)=u(r_o)=0$:
$$u(r) = \frac{-dp/dx}{4\mu}\left[r_o^2 - r^2 + \frac{r_o^2 - r_i^2}{\ln(r_o/r_i)} \ln\left(\frac{r}{r_o}\right)\right]$$
$$Q = \frac{\pi (-dp/dx)}{8\mu}\left[r_o^4 - r_i^4 - \frac{(r_o^2 - r_i^2)^2}{\ln(r_o/r_i)}\right]$$
The maximum velocity occurs at $r_{\max} = \sqrt{\frac{r_o^2 - r_i^2}{2\ln(r_o/r_i)}}$.

## Second-way verification

`compute_reference.py` integrates $Q = \int_{r_i}^{r_o} 2\pi r u(r)\,dr$ via Simpson's rule and checks that $\text{Re}_{D_h} < 2000$.

## Tolerance and license

- Relative tolerance is 3% for pressure drop and 1.5% for volume flow. The model fixes the mean speed from the exact volume flow divided by the annular area and recovers the pressure drop.
- License: CC0-1.0.
