# Fully developed laminar water flow in a circular pipe

Replaces `concentric-annulus-water` to use the built-in `pipe_wedge` mesh for the mesh study.

- Pipe radius $R=0.012\text{ m}$, length $L=0.6\text{ m}$, water $\rho=998\text{ kg/m}^3, \mu=1.002\times 10^{-3}\text{ Pa·s}$, mean velocity $\bar{u}=0.02\text{ m/s}$ ($\text{Re}=478$).
- Exact Hagen-Poiseuille $\Delta p = \frac{8 \mu L \bar{u}}{R^2} = 0.6680\text{ Pa}$, $Q = 9.047787e-06\text{ m}^3/\text{s}$.
- License: CC0-1.0.

## Known problem with the reference

The reference is for a fully developed flow, but `case.json` gives a uniform velocity at the inlet, which is the only inlet that a `pipe_wedge` mesh accepts. At Re 478 the flow needs about 0.57 m of the 0.6 m pipe to develop. The entrance adds about $(1.20 + 38/\text{Re})\,\tfrac12\rho\bar{u}^2 = 0.255\text{ Pa}$, so the expected drop is about 0.923 Pa and not 0.668 Pa.

The solve gives 0.8812, 0.9105 and 0.9208 Pa on the three meshes, and the volume flow agrees with the exact value. The case therefore fails on its reference. The reference and the tolerance were not changed after the run. The case needs a new reference from its author, or another case with a longer pipe.
