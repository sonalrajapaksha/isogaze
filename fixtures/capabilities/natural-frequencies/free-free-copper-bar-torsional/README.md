# Torsional natural frequencies of a free-free copper shaft

## Problem

A uniform circular shaft of Copper C11000 is completely free at both ends ($x=0$ and $x=L$).
- Length: $L = 15\text{ in}$ ($0.381\text{ m}$), diameter: $d = 0.75\text{ in}$ ($0.01905\text{ m}$, $L/d = 20$)
- Material: Copper C11000, $E = 117\text{ GPa}$, $\nu = 0.34$, $G = E/(2(1+\nu)) = 43.6567\text{ GPa}$, $\rho = 8960\text{ kg/m}^3$
- Unit system: US customary dimensions converted to SI, frequencies in Hz

## Derivation

For a circular shaft with no warping, the 1D torsional wave equation is $\rho \frac{\partial^2 \theta}{\partial t^2} = G \frac{\partial^2 \theta}{\partial x^2}$ with $\frac{\partial \theta}{\partial x}(0,t) = \frac{\partial \theta}{\partial x}(L,t) = 0$.
Beyond the zero-frequency rigid-body rotation mode, the elastic torsional frequencies are:
$$f_n = \frac{n}{2L} \sqrt{\frac{G}{\rho}}, \quad n = 1, 2, \dots$$

## Second-way verification

`compute_reference.py` checks $f_1$ and $f_2$ against the discrete Neumann-Neumann 1D finite-difference eigenvalues $\omega_n = \frac{2 c_s}{h} \sin\left(\frac{n \pi}{2 N}\right)$ for $N = 1000$ (which converges to the continuum solution as $O(N^{-2})$) and verifies $f_2/f_1 = 2$.

## Tolerance and license

- Relative tolerance: `0.01` (1%).
- License: CC0-1.0 (analytical derivation).
