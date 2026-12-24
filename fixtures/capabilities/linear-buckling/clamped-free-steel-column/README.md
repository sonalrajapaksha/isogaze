# Euler buckling of a clamped-free rectangular steel column

Replaces `pinned-pinned-steel-column` because `BuiltMesh` names full end faces rather than midline hinges.

- Rectangular steel column ($L=1.5\text{ m}, b=0.03\text{ m}, h=0.015\text{ m}, E=210\text{ GPa}, \nu=0.30$), reference compressive load $P_0 = 1000\text{ N}$.
- Exact Euler clamped-free buckling factors: $\lambda_1 = \frac{\pi^2 EI}{4 L^2 P_0} = 1.943078$, $\lambda_2 = 9\lambda_1 = 17.487705$.
- The mesh study doubles the axial, width and thickness counts at each refinement.
- License: CC0-1.0.
