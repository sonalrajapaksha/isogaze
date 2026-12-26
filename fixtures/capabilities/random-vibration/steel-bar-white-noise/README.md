# steel-bar-white-noise

Fixed-free 1D axial bar (`L = 1.0 m`, `E = 200 GPa`, `ρ = 7850 kg/m³`, `ν = 0`, `ζ = 0.02`) under a **one-sided** white-noise base acceleration PSD (`S_0 = 10.0 (m/s²)²/Hz`) integrated in Hz over `[252.3772, 2523.7723] Hz` (`1-sigma` tip RMS displacement). The FE step extracts 8 modes; the analytical integral retains odd axial harmonics (`N = 1`: `1.420968e-5 m`, `N = 4`: `1.420873e-5 m`, `N = 32`: `1.420882e-5 m`, stored target: `1.420879e-5 m`). See `../README.md` for the PSD convention and partial-sum table. Public domain benchmark.
