# Axial bar reference sums

For a uniform fixed-free rod of length L, the odd harmonic j = 1, 3, … has ωⱼ = jπ√(E/ρ)/(2L) and signed tip participation bⱼ = 4 sin(jπ/2)/(jπ) by integrating the sine mode against rigid translation and dividing by its squared norm. N counts axial terms. The finite element mode request includes bending and torsion. The table shows independent partial sums and the stored target in metres. The last two columns allow a truncation check.

For each frequency f in the supplied band `[from_hz, to_hz]`, sum bⱼ/(ωⱼ² − (2πf)² + 2iζωⱼ 2πf) before squaring the magnitude. Multiply by the **one-sided** base acceleration PSD `S_0` in `(m/s²)²/Hz` (single-sided positive-frequency convention `m_0 = ∫_{from_hz}^{to_hz} |H(f)|² S_0 df`) and integrate in Hz by composite Simpson with 8192 intervals. Multiply the square root by the requested sigma count. Higher modes contribute off resonance even outside the band. Each FE case extracts 8 modes; the stored analytical targets retain the odd axial harmonics (`N = 10`, matching `N = 32` to `< 3e-4%`). Because the first axial mode already accounts for `> 99.97%` of the response within each band, these uniform-bar benchmarks check overall amplitude and integration rather than high-mode truncation.

| Case | Band `[from_hz, to_hz]` (Hz) | One-sided `S_0` `(m/s²)²/Hz` | `ζ` | Sigma | N=1 (m) | N=4 (m) | N=32 (m) | Stored target (m) |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| aluminum-bar-white-noise | `[254.5875, 2545.8754]` | 5.0 | 0.030 | 1 | 8.08363823e-06 | 8.0826329e-06 | 8.08270701e-06 | 8.08268354e-06 |
| brass-bar-3sigma | `[214.3732, 2143.7323]` | 4.0 | 0.025 | 3 | 3.07774095e-05 | 3.07745362e-05 | 3.07747691e-05 | 3.07746957e-05 |
| steel-bar-high-damping | `[172.4065, 1724.0647]` | 25.0 | 0.050 | 1 | 2.50388184e-05 | 2.50315259e-05 | 2.50319227e-05 | 2.5031798e-05 |
| steel-bar-white-noise | `[252.3772, 2523.7723]` | 10.0 | 0.020 | 1 | 1.42096794e-05 | 1.42087339e-05 | 1.42088191e-05 | 1.42087926e-05 |
| titanium-bar-2sigma | `[207.6267, 2076.2672]` | 2.0 | 0.015 | 2 | 1.96841365e-05 | 1.96832732e-05 | 1.96833609e-05 | 1.96833347e-05 |
