# Geometrically nonlinear shallow two-bar von Mises truss

## Problem

A symmetric shallow two-bar titanium truss ($E = 110000\text{ MPa}$, bar area $A = 100\text{ mm}^2$, half-span $a = 500\text{ mm}$, initial rise $h_0 = 50\text{ mm}$) is pinned at both supports and loaded downward at the apex by $P = 2095.9795\text{ N}$ ($50\%$ of the snap-through load $P_{\text{snap}} = 4191.9591\text{ N}$).

## Derivation

At downward apex deflection $w$, the deformed bar length is $L(w) = \sqrt{a^2 + (h_0 - w)^2}$ and initial length is $L_0 = \sqrt{a^2 + h_0^2}$.
With engineering axial strain $\varepsilon = (L(w) - L_0)/L_0$, exact vertical equilibrium gives:
$$P(w) = 2 E A \frac{L_0 - L(w)}{L_0} \frac{h_0 - w}{L(w)}$$

## Second-way verification

`compute_reference.py` independently minimizes the total potential energy $\Pi(w) = E A L_0 \left(\frac{L(w)-L_0}{L_0}\right)^2 - P w$ via golden-section search and confirms $d\Pi/dw = 0$ at the exact same displacement $w$.

## Tolerance and license

- Relative tolerance: `0.02` (2%, accounting for Green-Lagrange vs. engineering strain difference $O(\varepsilon) \approx 0.2\%$).
- License: CC0-1.0.
