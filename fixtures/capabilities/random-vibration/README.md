# Axial bar reference sums

For a uniform fixed-free rod of length L, the odd harmonic j = 1, 3, … has ωⱼ = jπ√(E/ρ)/(2L) and signed tip participation bⱼ = 4 sin(jπ/2)/(jπ) by integrating the sine mode against rigid translation and dividing by its squared norm. N counts axial terms. The finite element mode request includes bending and torsion. The table shows independent partial sums and the stored target in metres. The last two columns allow a truncation check.

For each frequency f in the supplied band, sum bⱼ/(ωⱼ² − (2πf)² + 2iζωⱼ 2πf) before squaring the magnitude. Multiply by the one-sided acceleration PSD and integrate in Hz by composite Simpson with 8192 intervals. Multiply the square root by the requested sigma count. Higher modes contribute off resonance even outside the band.

| Case | N=1 | N=4 | N=32 | Stored target |
|---|---:|---:|---:|---:|
| aluminum-bar-white-noise | 8.08363823e-06 | 8.0826329e-06 | 8.08270701e-06 | 8.08268354e-06 |
| brass-bar-3sigma | 3.07774095e-05 | 3.07745362e-05 | 3.07747691e-05 | 3.07746957e-05 |
| steel-bar-high-damping | 2.50388184e-05 | 2.50315259e-05 | 2.50319227e-05 | 2.5031798e-05 |
| steel-bar-white-noise | 1.42096794e-05 | 1.42087339e-05 | 1.42088191e-05 | 1.42087926e-05 |
| titanium-bar-2sigma | 1.96841365e-05 | 1.96832732e-05 | 1.96833609e-05 | 1.96833347e-05 |
