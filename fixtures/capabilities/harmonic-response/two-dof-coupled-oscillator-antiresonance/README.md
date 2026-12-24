# 2-DOF tuned mass absorber at antiresonance frequency

## Problem

A primary mass-spring-damper ($m_1 = 10\text{ kg}, k_1 = 4\times 10^4\text{ N/m}, c_1 = 0.5\text{ N·s/m}$) coupled to a tuned vibration absorber ($m_2 = 1.0\text{ kg}, k_2 = 4\times 10^3\text{ N/m}, c_2 = 0.5\text{ N·s/m}$) is excited on $m_1$ by $F_0 = 50\text{ N}$ at the absorber tuning frequency $\Omega = \sqrt{k_2/m_2} = 63.2456\text{ rad/s}$ ($f = 10.0658\text{ Hz}$).

## Derivation

Solving the $2\times 2$ complex dynamic stiffness system $(-\Omega^2 M + i\Omega C + K) X = [F_0, 0]^T$ yields sharp antiresonance suppression on $m_1$ while $m_2$ carries the opposing reaction force $k_2 X_2 \approx -F_0$.

## Second-way verification

`compute_reference.py` verifies the complex matrix residual $\|Z X - F\| < 10^{-12}$ and checks that $|X_2|$ lies within $1\%$ of the undamped limit $F_0 / k_2 = 0.0125\text{ m}$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%).
- License: CC0-1.0.
