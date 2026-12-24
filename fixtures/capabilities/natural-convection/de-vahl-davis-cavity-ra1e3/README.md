# Differentially heated square air cavity at Ra = 10^3 (de Vahl Davis benchmark)

## Problem

2D square cavity ($L = 0.02\text{ m}$) filled with air ($\text{Pr} = 0.71$) with isothermal hot left wall ($T_h$) and cold right wall ($T_c$), adiabatic top and bottom walls, and $\text{Ra} = \frac{g \beta \Delta T L^3}{\nu \alpha} = 10^3$.

## Reference source

G. de Vahl Davis (1983), "Natural convection of air in a square cavity: a bench mark numerical solution", *International Journal for Numerical Methods in Fluids*, 3(3):249–264, Table I (extrapolated benchmark values):
- $\overline{\text{Nu}} = 1.118$
- $u_{\max} L / \alpha = 3.649$
- $v_{\max} L / \alpha = 3.697$

## Second-way verification

`compute_reference.py` verifies physical bounds ($\overline{\text{Nu}} > 1$ conduction lower bound and $v_{\max}^*$ bounded by the tall-slot Batchelor scale $\text{Ra} / (72\sqrt{3}) = 8.019$).

## Tolerance and license

- Relative tolerance: `0.02` on $\overline{\text{Nu}}$, `0.025` on peak velocities.
- License: Benchmark numbers cited from published literature (de Vahl Davis 1983); case definition CC0-1.0.

The measured structured study uses 10, 20 and 40 cells per side, with one cell through the depth. The three Nusselt numbers were 1.130380469, 1.121374570 and 1.118679544. The absolute errors versus 1.118 gave observed orders of 1.88 and 2.31. The supplied block dictionary reproduces the fine mesh. Substitute 10 or 20 for both in-plane counts to reproduce the coarser meshes.
