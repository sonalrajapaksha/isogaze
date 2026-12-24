# Fastest pipe

Fully developed laminar flow in a straight round pipe with a radius of 5 mm and a length of 100 mm. The density is 998 kg/m³, the kinematic viscosity 1e-06 m²/s and the mean velocity 0.15 m/s, which gives a Reynolds number of 1500.

The pressure drop is exact: `8 ρ ν U L / R²` = 4.7904 Pa.

The tolerance of 1% was set before this folder was first run. The error of similar meshes was known from [the held-out check](../../../../docs/science/held-out-accuracy.md).

The mesh study uses 20, 40 and 56 edges around the pipe. All terms are second order, so the error should fall with the square of the element size.

The geometry and the case are our own work, under the licence of this repository.

## Result of the first run

The pressure drop is within its tolerance, but the study fails. The errors are -1.46%, -0.56% and -0.38%, which is an order of 1.3 and not 2. The case stays in the list as failed.
