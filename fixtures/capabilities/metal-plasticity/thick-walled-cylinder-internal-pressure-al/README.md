# Plane-strain elastoplastic expansion of a pressurized hollow aluminum cylinder

## Problem

A long thick-walled Aluminum 6061-T6 cylinder ($r_i = 20\text{ mm}$, $r_o = 40\text{ mm}$, $E = 68900\text{ MPa}$, $\nu = 0.33$, elastic-perfectly-plastic $\sigma_y = 276\text{ MPa}$) under plane strain is loaded by internal pressure $p$ with traction-free outer wall.

## Derivation

At first yield (inner wall $r = r_i$), Lamé's elastic solution gives $\sigma_r = -p$, $\sigma_\theta = p\frac{r_o^2+r_i^2}{r_o^2-r_i^2}$, $\sigma_z = \nu(\sigma_r+\sigma_\theta)$, yielding exact von Mises first-yield pressure:
$$p_y = \frac{\sigma_y (r_o^2/r_i^2 - 1)}{\sqrt{3 (r_o/r_i)^4 + (1 - 2\nu)^2}}$$
At full plastic collapse (Hill 1950), $\sigma_\theta - \sigma_r = \frac{2\sigma_y}{\sqrt{3}}$ throughout $[r_i, r_o]$, giving exact collapse pressure:
$$p_{\text{collapse}} = \frac{2 \sigma_y}{\sqrt{3}} \ln\left(\frac{r_o}{r_i}\right)$$

## Second-way verification

`compute_reference.py` integrates radial equilibrium $\frac{d\sigma_r}{dr} = \frac{2\sigma_y/\sqrt{3}}{r}$ via Simpson's rule from $r_i$ to $r_o$ and verifies exact agreement with $p_{\text{collapse}}$, and confirms $p_y$ satisfies the 3D von Mises equation at $r_i$.

## Tolerance and license

- Relative tolerance: `0.02` (2%).
- License: CC0-1.0.
