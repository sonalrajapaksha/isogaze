# Differentially heated air at Rayleigh 2000

The 100 mm square cavity has insulated horizontal walls, no slip on all four edges, and symmetry across the thin extrusion. The left and right walls differ by the temperature obtained from Ra = gβΔTL³Pr/ν². The fluid has Pr = 0.71. The mean hot wall Nusselt number is the integrated inward temperature gradient scaled by the side length and temperature difference.

## Independent reference

With thermal diffusion units, set u = ψᵧ, v = −ψₓ and ω = −Δψ. The stationary equations are Δ²ψ = Ra Tₓ − (uωₓ + vωᵧ)/Pr and ΔT = uTₓ + vTᵧ. Both ψ and its normal derivative vanish on the perimeter. A reflected ghost value of ψ adds two diagonal units to the squared discrete Laplacian for each adjacent boundary. The wall curl follows from the same reflection. The temperature correction to 1 − x vanishes at the vertical walls and has reflected values across the insulated edges.

The independent NumPy and SciPy script factors both sparse operators and relaxes the advective terms to a change below 1e−10. A three-point one-sided derivative and trapezoidal integration give 1.33369706, 1.32268719 and 1.32114218 on 16, 32 and 64 intervals. Second-order Richardson extrapolation of the last pair gives 1.32062717. The fine-grid correction is 0.04%. This calculation uses no engine output.

For an 80 by 80 finite volume mesh, a thermal layer of scale L/(2 Nu) spans about 30 cells. Even the smaller L Ra^(−1/4) scale spans 12. A second-order truncation estimate of 1/12² is below the 3% allowance for wall flux and spatial discretization. Data CC0-1.0.

## Change of the step count after two runs

The case first asked for 2,400 steps. With the 32-bit temperature reader the Nusselt number was 1.21797, 7.8% low, and no check failed. That run exposed the rounding fault repaired in 76b7c9d3. With the repaired reader the same input gave 1.30711, 1.0% low, and `flow.output-settled` refused it because the value still varied by 1.77% over the final quarter. The coordinator then ran 5,000 steps (1.320366, -0.02%) and 10,000 steps (1.320447, -0.01%). The case now asks for 5,000. The reference, the mesh, the tolerance and the limits of the checks did not change. The input with 2,400 steps is kept with the retired cases.

This case was hidden and failed its first run, so it now belongs to the known set. A new hidden case replaces it.
