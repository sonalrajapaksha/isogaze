# Fully developed laminar water flow in a circular pipe

Replaces `concentric-annulus-water` to use the built-in `pipe_wedge` mesh for the mesh study.

- Pipe radius $R=0.012\text{ m}$, length $L=0.6\text{ m}$, water $\rho=998\text{ kg/m}^3, \mu=1.002\times 10^{-3}\text{ Pa·s}$, mean velocity $\bar{u}=0.02\text{ m/s}$ ($\text{Re}=478$).
- Exact Hagen-Poiseuille $\Delta p = \frac{8 \mu L \bar{u}}{R^2} = 0.6680\text{ Pa}$, $Q = 9.047787e-06\text{ m}^3/\text{s}$.
- License: CC0-1.0.

## Why the original inlet failed

The reference is for a fully developed flow, but the original case prescribed uniform inlet velocity. At Re 478 the flow needs about 0.57 m of the 0.6 m pipe to develop. The entrance adds about $(1.20 + 38/\text{Re})\,\tfrac12\rho\bar{u}^2 = 0.255\text{ Pa}$, so the expected drop is about 0.923 Pa and not 0.668 Pa.

The solve gives 0.8812, 0.9105 and 0.9208 Pa on the three meshes, and the volume flow agrees with the exact value. That uniform-inlet run fails on pressure drop. The reference and the tolerance were not changed after the run. The case needs a new reference from its author, or another case with a longer pipe.


## Developed inlet

The case now prescribes `fully_developed`. For radial cell i of n the inlet axial velocity is the mean speed multiplied by `2 - (i/n)^2 - ((i+1)/n)^2`. This is the area average of the parabolic solution over an annular strip. The pressure patch extrapolates from the momentum equation. The measured pressure and volume-flow references, units and relative tolerances in `reference.json` stay fixed. The previous uniform-inlet results above are the comparison for the original developing-flow problem.

The 80 × 24 run produced 0.6680876 Pa and 9.04778685 × 10⁻⁶ m³/s. The near-axis cell speed at x = 0.00375, 0.30375 and 0.59625 m was 0.0399631, 0.0399125 and 0.0399072 m/s, respectively. Over the central half of the pipe, the largest change at any radial index relative to the middle plane was 0.0421% of the inlet mean speed. These are the solved cell-centre velocities. The input flow and its verification use the actual annular face weights.

With the reference check attached to the requested pressure output, the pinned OpenFOAM runs gave these independent decisions.

| Axial × radial cells | Pressure drop (Pa) | Difference from 0.668 Pa | Maximum profile change across the central half relative to the inlet mean | Verification |
| --- | ---: | ---: | ---: | --- |
| 20 × 6 | 0.65148335 | 2.473% | 0.687% | Failed |
| 40 × 12 | 0.66461570 | 0.507% | 0.170% | Passed |
| 80 × 24 | 0.66808761 | 0.0131% | 0.0421% | Passed |

The comparison sorts the cells of each axial section by radius, subtracts the axial velocity at the same radial index in the middle section and divides the largest absolute difference by 0.02 m/s. Volume flow was 9.04778685 × 10⁻⁶ m³/s on all three grids. The case and numerical reference have different jobs. The general-case adapter had discarded the 0.02 pressure tolerance at the pipe connector, treating it as zero. It now selects the explicitly declared pressure-drop tolerance by quantity. This keeps the original gate and also lets the two output checks run independently. The connector still labels the wedge experimental.
