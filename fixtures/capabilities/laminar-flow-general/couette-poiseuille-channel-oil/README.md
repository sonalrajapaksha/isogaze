# Combined Couette-Poiseuille laminar flow of hydraulic oil

## Problem

Hydraulic oil ($\rho = 870\text{ kg/m}^3$, $\mu = 0.04\text{ Pa·s}$) flows between parallel plates separated by $H = 0.01\text{ m}$. The channel is 1.6 m long and 0.08 m wide with slip sides. The inlet prescribes the integral mean speed. The channel length reduces the effect of developing flow on the pressure-drop comparison. The bottom wall ($y=0$) is stationary, the top wall ($y=H$) moves at $U_w = 0.0625\text{ m/s}$, and a favorable pressure gradient $-dp/dx = 25\text{ Pa/m}$ is applied.

## Derivation

Integrating $\mu \frac{d^2 u}{dy^2} = \frac{dp}{dx}$ with $u(0)=0, u(H)=U_w$:
$$u(y) = U_w \frac{y}{H} + \frac{H^2}{2\mu}\left(-\frac{dp}{dx}\right)\frac{y}{H}\left(1 - \frac{y}{H}\right)$$
$$q = \int_0^H u(y)\,dy = \frac{U_w H}{2} + \frac{H^3}{12\mu}\left(-\frac{dp}{dx}\right), \qquad \tau_w(0) = \mu \frac{du}{dy}\bigg|_{0} = \frac{\mu U_w}{H} + \frac{H}{2}\left(-\frac{dp}{dx}\right)$$

## Second-way verification

`compute_reference.py` integrates the velocity profile numerically to check the analytical flow rate.

## Tolerance and license

- Relative tolerance: 3% in pressure drop and 1% in flow rate.
- License: CC0-1.0.
