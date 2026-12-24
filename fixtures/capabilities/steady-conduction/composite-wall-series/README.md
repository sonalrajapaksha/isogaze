# Steady conduction through a two-layer composite wall

## Problem

A planar composite wall consists of a steel plate ($L_1 = 0.05\text{ m}, k_1 = 50\text{ W/(m·K)}$) bonded in perfect thermal contact to an insulation layer ($L_2 = 0.02\text{ m}, k_2 = 0.2\text{ W/(m·K)}$). The outer faces are held at $T_0 = 400\text{ K}$ and $T_2 = 300\text{ K}$.

## Derivation

Thermal resistances per unit area in series are $R''_1 = L_1/k_1 = 0.001\text{ m}^2\text{·K/W}$ and $R''_2 = L_2/k_2 = 0.100\text{ m}^2\text{·K/W}$.
$$q'' = \frac{T_0 - T_2}{R''_1 + R''_2} = 990.099010\text{ W/m}^2, \qquad T_1 = T_0 - q'' R''_1 = 399.009901\text{ K}$$

## Second-way verification

`compute_reference.py` independently solves the 1D harmonic-mean finite-volume linear system across both layers and checks flux continuity $k_1(T_0 - T_1)/L_1 = k_2(T_1 - T_2)/L_2$.

## Tolerance and license

- Relative tolerance: `0.005` (0.5%, exact for linear finite elements).
- License: CC0-1.0.
