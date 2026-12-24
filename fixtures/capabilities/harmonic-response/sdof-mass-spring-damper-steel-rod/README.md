# Steady-state harmonic response of a damped SDOF oscillator

## Problem

A single-degree-of-freedom oscillator ($k = 10^5\text{ N/m}$, $m = 2.5\text{ kg}$, $\zeta = 0.05$, natural frequency $f_n = \frac{1}{2\pi}\sqrt{k/m} = 31.8310\text{ Hz}$) is driven by $F(t) = 100\cos(\Omega t)\text{ N}$ at frequency ratios $r = \Omega/\omega_n = 0.5$ and $r = 1.0$.

## Derivation

$$|X(r)| = \frac{F_0 / k}{\sqrt{(1 - r^2)^2 + (2\zeta r)^2}}, \qquad \phi(r) = \operatorname{atan2}(2\zeta r, 1 - r^2)$$

## Second-way verification

`compute_reference.py` integrates the time-domain ODE $m\ddot{x} + c\dot{x} + k x = F_0\cos(\Omega t)$ via RK4 over 80 cycles until steady state and confirms peak amplitude agreement to $<0.2\%$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
