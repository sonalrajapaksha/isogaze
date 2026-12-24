# Elastoplastic pure bending of a rectangular titanium beam

## Problem

A rectangular Ti-6Al-4V beam ($b = 20\text{ mm}$, $h = 40\text{ mm}$, $E = 113800\text{ MPa}$, $\nu = 0.342$, elastic-perfectly-plastic $\sigma_y = 880\text{ MPa}$) is subjected to pure bending until the elastic core shrinks to $y_e = h/4$ (half the depth yielded).

## Derivation

With linear strain $\varepsilon(y) = \kappa y$ and elastic-perfectly-plastic stress $\sigma(y) = \min(E\kappa |y|, \sigma_y)\operatorname{sgn}(y)$:
$$M_p = \frac{\sigma_y b h^2}{4}, \qquad M(y_e) = M_p\left(1 - \frac{1}{3}\left(\frac{2 y_e}{h}\right)^2\right)$$
At $y_e = h/4$, $M(h/4) = \frac{11}{12} M_p$.

The target section moment is 6,453.333333 N·m. To keep the loaded end in pure bending after yield, the model prescribes its compatible axial displacement `ux = −κL(z − h/2)` on each nodal line. Both lateral faces can expand, with one symmetry plane used as the origin. A single transverse datum on the root removes translation. A linearly varying end traction would exceed the yield stress at the end once the plastic front moves inside. The analytical limit is 7,040 N·m. At midspan on the lower fiber, `κh/2 − σy/E = σy/E` is the equivalent plastic strain in uniaxial bending. The case compares that strain and the axial stress at the same point. The lower fiber is in tension, so the perfectly plastic law caps its axial stress at +880 MPa. Subtracting the plastic strain from the total and multiplying by Young’s modulus gives the same stress.

`compute_reference.py` checks the load and response independently.

The reference tolerance is 3%. The data is licensed CC0-1.0.
