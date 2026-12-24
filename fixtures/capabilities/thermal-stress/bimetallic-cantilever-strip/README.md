# Timoshenko bimetallic cantilever strip (Invar + Brass)

## Problem

A bimetallic cantilever strip of length $L = 100\text{ mm}$ and width $b = 0.4\text{ mm}$ consists of bonded layers of Invar ($t_1 = 1\text{ mm}, E_1 = 141000\text{ MPa}, \alpha_1 = 1.2\times 10^{-6}\text{ K}^{-1}$) and Brass ($t_2 = 1\text{ mm}, E_2 = 110000\text{ MPa}, \alpha_2 = 1.9\times 10^{-5}\text{ K}^{-1}$), with brass below invar to bend in the positive z direction, heated uniformly by $\Delta T = +50\text{ K}$.

## Derivation

Timoshenko's (1925) exact bimetallic beam theory with $m = t_1/t_2$, $n = E_1/E_2$, $h = t_1 + t_2$:
$$\kappa = \frac{6(\alpha_2 - \alpha_1)\Delta T (1 + m)^2}{h\left[3(1+m)^2 + (1+mn)(m^2 + 1/(mn))\right]}, \qquad w(L) = \frac{1}{2}\kappa L^2$$

## Second-way verification

The width is 40% of the thinner layer thickness. Four elements through each layer and a 1 mm axial spacing resolve stress near the free surface. The section strain is ε₀ + sz with z measured upward from the interface. Integrating E(ε₀ + sz − αΔT) and its first moment gives two zero resultants. The script checks −s against Timoshenko’s curvature and evaluates the axial stress at the upper surface midway along the beam. The tip displacement is −sL²/2. Width is smaller than depth to allow transverse relaxation.

## Tolerances and license

The tip displacement allows 2.5% for three-dimensional bending. The outer surface stress allows 3% for stress extrapolation and lateral contraction.

CC0-1.0.
