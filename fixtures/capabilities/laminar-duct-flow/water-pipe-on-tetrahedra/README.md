# Water pipe on tetrahedra

Fully developed laminar flow in a straight round pipe with a radius of 5 mm and a length of 100 mm. The density is 1000 kg/m³, the kinematic viscosity 1e-06 m²/s and the mean velocity 0.002 m/s, which gives a Reynolds number of 20.

The pressure drop is exact: `8 ρ ν U L / R²` = 0.064 Pa.

The tolerance of 2% was set before this folder was first run. The error of similar meshes was known from [the held-out check](../../../../docs/science/held-out-accuracy.md).

The solve runs on the median dual of the tetrahedra. The mesh study uses three element sizes. All terms are second order, so the error should fall with the square of the element size.

The geometry and the case are our own work, under the licence of this repository.
