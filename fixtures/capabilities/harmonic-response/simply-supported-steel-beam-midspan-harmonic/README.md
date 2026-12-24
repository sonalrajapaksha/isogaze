# Harmonic midspan excitation of a simply supported steel beam

## Problem

A simply supported steel beam ($L = 800\text{ mm}$, $b = 20\text{ mm}$, $h = 10\text{ mm}$, $E = 210000\text{ MPa}$, $\rho = 7.85\times 10^{-9}\text{ tonne/mm}^3$, modal damping $\zeta = 0.02$) is driven at midspan by $F_0 = 10\text{ N}$ at $f = 0.8 f_1$ and $f = f_1$ ($f_1 = 36.6458\text{ Hz}$).

## Derivation

Exact Euler-Bernoulli modal superposition (odd symmetric modes $n = 1, 3, 5, \dots$):
$$w(L/2, \Omega) = \sum_{n=1,3,5,\dots}^\infty \frac{2 F_0 / (\rho A L)}{\omega_n^2 - \Omega^2 + 2 i \zeta \omega_n \Omega}$$

## Second-way verification

`compute_reference.py` verifies the static limit $\Omega \to 0$ recovers $F_0 L^3 / (48 E I)$ to $<10^{-4}$ and confirms single-mode resonant dominance at $f = f_1$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
