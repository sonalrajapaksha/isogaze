# Elastoplastic pure torsion of a solid circular brass shaft

## Problem

A solid circular shaft of Cartridge Brass ($R = 0.025\text{ m}$, $L = 0.5\text{ m}$, $E = 110\text{ GPa}$, $\nu = 0.34$, elastic-perfectly-plastic $\sigma_y = 200\text{ MPa}$, von Mises shear yield $\tau_y = \sigma_y / \sqrt{3}$) is twisted until the elastic core radius reaches $r_e = 0.65R$.

## Derivation

With $\tau(r) = \tau_y (r/r_e)$ for $r \le r_e$ and $\tau(r) = \tau_y$ for $r_e < r \le R$:
$$T_p = \frac{2\pi}{3} \tau_y R^3, \qquad T(r_e) = T_p \left(1 - \frac{1}{4}\left(\frac{r_e}{R}\right)^3\right)$$
At $r_e = R/2$, $T(R/2) = \frac{31}{32} T_p$.

The half-radius point gives 3,660.662779 N·m, and the analytical plastic limit is 3,778.748675 N·m. The case uses a larger core, 0.65R, to stay below 95% of the limit. At midspan the tangential displacement at radius R is `R (L/2) τy/(G re)`, since the shear strain at the elastic boundary is `τy/G`.

`compute_reference.py` checks the load and response independently.

The reference tolerance is 3%. The data is licensed CC0-1.0.
