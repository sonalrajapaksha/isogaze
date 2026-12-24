# Steel bar on a support that shakes along its axis

- Bar $L=1.2\text{ m}$, $0.02\times 0.02\text{ m}$, $E=210\text{ GPa}$, $\rho=7850\text{ kg/m}^3$, damping ratio $\zeta=0.03$.
- The support moves with an acceleration amplitude of $50\text{ m/s}^2$ at $700\text{ Hz}$. The first natural frequency is $1077.54\text{ Hz}$.
- The movement of the tip is relative to the support. Mode $n$ has the shape $\sin(\beta_n x)$ with $\beta_n=(2n-1)\pi/2L$ and takes the share $2/(\beta_n L)$ of the acceleration.
- Exact amplitude from the sum of the modes: $2.352037e-06\text{ m}$. `compute_reference.py` repeats this sum and compares it with the closed solution without damping.
- The tolerance of 2 % was set before the first run. It equals that of the other bars.
- License: CC0-1.0.
