# Strip bent into a quarter circle by an end moment

- Strip $L=0.5\text{ m}$, $15\times 3\text{ mm}$, $E=68.9\text{ GPa}$, clamped at one end.
- The moment $M = \pi EI/2L = 7.305381\text{ N·m}$ acts on the other end about the width.
- A constant moment gives a constant curvature $M/EI$, so the strip is exactly a quarter circle. With $\theta=\pi/2$ the tip moves by $u_x = L(\sin\theta/\theta - 1) = -0.1816901\text{ m}$ and $u_z = L(1-\cos\theta)/\theta = 0.3183099\text{ m}$.
- `compute_reference.py` repeats this and integrates the bent line numerically.
- The largest strain is 0.47 %.
- The mesh has two elements through the thickness, because the moment becomes a pressure that differs between them.
- The tolerance of 2 % was set before the first run. It equals that of the other strips.
- License: CC0-1.0.
