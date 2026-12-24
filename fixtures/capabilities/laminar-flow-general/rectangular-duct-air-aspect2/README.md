# Fully developed laminar airflow in a 2:1 rectangular duct

## Problem

Air ($\rho = 1.2\text{ kg/m}^3$, $\mu = 1.81\times 10^{-5}\text{ Pa·s}$) flows through a rectangular duct of width $W = 0.04\text{ m}$, height $H = 0.02\text{ m}$ (aspect ratio 2:1), length $L = 1.0\text{ m}$, under pressure gradient $-dp/dx = 0.5\text{ Pa/m}$.

## Derivation

Exact Fourier series solution of Poisson's equation $\mu(\partial_{yy} u + \partial_{zz} u) = dp/dx$ on $[0, W] \times [0, H]$:
$$Q = \frac{W H^3}{12\mu}\left(-\frac{dp}{dx}\right)\left[1 - \frac{192}{\pi^5}\frac{H}{W}\sum_{n=1,3,5,\dots}^\infty \frac{\tanh(n\pi W / (2H))}{n^5}\right]$$
The Darcy friction factor times hydraulic-diameter Reynolds number is $f \text{Re}_{D_h} = \frac{2 (-dp/dx) D_h^2}{\mu \bar{u}} = 62.1922$ (matching Shah & London's published value $62.19$).

## Second-way verification

`compute_reference.py` evaluates the swapped-axis dual Fourier series (interchanging $W$ and $H$) and confirms both series yield identical $Q$ to $10^{-10}$ and $f\text{Re}_{D_h} = 62.192$.

## Tolerance and license

- Relative tolerance: `0.015` (1.5%).
- License: CC0-1.0.
