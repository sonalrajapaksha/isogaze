# Radial steady conduction in a hollow copper cylinder

## Problem

A thick-walled copper pipe ($k = 385\text{ W/(m·K)}$) has inner radius $r_i = 20\text{ mm}$, outer radius $r_o = 50\text{ mm}$, and axial length $L = 200\text{ mm}$ (insulated ends).
Inner wall: $T_i = 373.15\text{ K}$, outer wall: $T_o = 293.15\text{ K}$.

## Derivation

In cylindrical coordinates with no axial or angular variation, $\frac{1}{r}\frac{d}{dr}\left(r \frac{dT}{dr}\right) = 0$:
$$T(r) = T_i + (T_o - T_i) \frac{\ln(r/r_i)}{\ln(r_o/r_i)}, \qquad Q = \frac{2\pi k L (T_i - T_o)}{\ln(r_o/r_i)}$$

## Second-way verification

`compute_reference.py` integrates $dT/dr = -Q/(2\pi k L r)$ numerically via Simpson's rule from $r_i$ to $r_m$ and $r_o$, confirming exact agreement with the logarithmic formula.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0.
