# Close-mode four-layer coupled axial bar (CQC)

A guided four-layer bar along z (`0.04 m × 0.04 m × 0.8 m`, `ν = 0`, all lateral faces guided in their normal directions, fixed at `z = 0`, free at `z = 0.8 m`) forms a tuned two-degree-of-freedom axial resonator with exact piecewise-constant 1D transfer-matrix eigenmodes.

The first two axial modes sit closely spaced at `85.6135 Hz` (`r_1 = +1.616909e-4 m`, 78.0% effective mass) and `97.1690 Hz` (`r_2 = -9.874421e-5 m`, 21.8% effective mass), capturing 99.8% of moving mass along z. At constant spectral acceleration `S_a = 10 m/s²` (`50–400 Hz`) and equal damping `ζ = 0.06`, the cross-modal correlation is `ρ_12 = 0.47194`, so the opposite signs of `r_1` and `r_2` strongly cancel under CQC:

- **CQC (4 modes, target ±3%):** `1.443061e-4 m`
- **SRSS (4 modes):** `1.894581e-4 m` (`+31.29%` error, fails ±3%)
- **Truncated first mode (`N = 1`):** `1.616909e-4 m` (`+12.05%` error, fails ±3%)

Higher modes (`529.1 Hz`, `1030.3 Hz`) cover the upper spectrum endpoint (`400 Hz`) and contribute `< 1e-8 m`. The case and its data are original to Isogaze, under CC0-1.0.
