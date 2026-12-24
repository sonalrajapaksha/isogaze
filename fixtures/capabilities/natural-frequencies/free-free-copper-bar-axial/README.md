# Axial natural frequencies of a free-free copper bar

Replaces `free-free-copper-bar-torsional` because `BuiltMesh` supports `block` and `cylinder_sector` (up to 180 deg), not a full 360 deg solid circular shaft.

- Length: $L = 0.381\text{ m}$, cross-section: $0.02\text{ m} \times 0.02\text{ m}$
- Material: Copper C11000 ($E = 117\text{ GPa}, \nu = 0.34, \rho = 8960\text{ kg/m}^3$)
- Exact 1D free-free axial wave frequencies: $f_n = \frac{n}{2L}\sqrt{E/\rho}$ ($n = 1, 2$ plus 1 axial rigid-body mode).
- License: CC0-1.0.
