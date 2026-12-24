# Euler buckling of a clamped-pinned titanium column

## Problem

A rectangular column of Ti-6Al-4V ($E = 113.8\text{ GPa}$, $\nu = 0.342$, $L = 0.9\text{ m}$, $b = 0.02\text{ m}$, $h = 0.01\text{ m}$) is clamped at $x=0$ and pinned on an axial roller at $x=L$.

## Derivation

Solving $E I w'''' + P w'' = 0$ with $w(0)=w'(0)=w(L)=w''(L)=0$ gives the transcendental characteristic equation:
$$\tan(kL) = kL, \qquad k = \sqrt{\frac{P}{EI}}$$
The smallest positive root is $k_1 L = 4.4934094579$, giving $P_{\text{cr}} = (k_1 L)^2 E I / L^2$.

## Second-way verification

`compute_reference.py` finds $k_1 L$ by bisection on $\tan(x) - x = 0$ and independently evaluates the Rayleigh energy quotient using the exact buckling mode shape $w(x) = 1 - \cos(k_1 x) + \frac{\sin(k_1 x) - k_1 x}{k_1 L}$ via Simpson's rule.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
