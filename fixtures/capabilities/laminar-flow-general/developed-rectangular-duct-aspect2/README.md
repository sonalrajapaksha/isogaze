# Developed rectangular duct, aspect ratio 2

The duct has width 0.02 m, height 0.01 m and length 0.06 m. Mean inlet speed is 0.005 m/s, density is 800 kg/m³ and kinematic viscosity is 10⁻⁵ m²/s. The velocity profile is fully developed. The outlet is at zero gauge pressure.

For width-to-height ratio $r$ the pressure gradient is $12\mu U/[h^2(1-F)]$, where $F=192/(r\pi^5)\sum_{n\text{ odd}}\tanh(n\pi r/2)/n^5$. The reference multiplies this gradient by the duct length. Summing the first 100 odd terms gives 0.419797516 Pa. The relative tolerance is 3%. Fixture data are CC0-1.0.

The structured study uses meshes of 12 × 12 × 6, 24 × 24 × 12 and 48 × 48 × 24 cells. The fine mesh gave 0.417557965 Pa against 0.419797516 Pa, a 0.534% difference. The errors gave pressure-drop orders of 1.84 and 1.91. The fine solve took 301 seconds and used the ten-minute study budget.
