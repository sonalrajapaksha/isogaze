# Axial bar reference sums

For a uniform fixed-free rod of length L, the odd harmonic j = 1, 3, … has ωⱼ = jπ√(E/ρ)/(2L) and signed tip participation bⱼ = 4 sin(jπ/2)/(jπ) by integrating the sine mode against rigid translation and dividing by its squared norm. N counts axial terms. The finite element mode request includes bending and torsion. The table shows independent partial sums and the stored target in metres. The last two columns allow a truncation check.

Set rⱼ = bⱼ Sa/ωⱼ² with constant spectral acceleration extended at both endpoints. SRSS uses √Σrⱼ². CQC uses √ΣᵢΣⱼρᵢⱼrᵢrⱼ with q = ωⱼ/ωᵢ and ρᵢⱼ = 8ζ²(1+q)q^(3/2) / ((1−q²)² + 4ζ²q(1+q)²).

| Case | N=1 | N=4 | N=32 | Stored target |
|---|---:|---:|---:|---:|
| aluminum-bar-srss | 2.98557062e-07 | 2.98772578e-07 | 2.98773001e-07 | 2.98772943e-07 |
| brass-bar-cqc | 4.26339484e-07 | 4.26582975e-07 | 4.26583569e-07 | 4.26583498e-07 |
| steel-bar-cqc | 2.77768644e-07 | 2.77903952e-07 | 2.77904354e-07 | 2.77904305e-07 |
| steel-bar-srss | 1.98691383e-07 | 1.98834811e-07 | 1.98835092e-07 | 1.98835053e-07 |
| titanium-bar-srss | 3.25857307e-07 | 3.2609253e-07 | 3.26092992e-07 | 3.26092929e-07 |
