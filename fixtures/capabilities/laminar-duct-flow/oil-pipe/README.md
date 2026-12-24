# Oil pipe

Fully developed laminar flow in a straight round pipe with a radius of 5 mm and a length of 100 mm. The density is 870 kg/m³, the kinematic viscosity 1e-05 m²/s and the mean velocity 0.1 m/s, which gives a Reynolds number of 100.

The pressure drop is exact: `8 ρ ν U L / R²` = 27.84 Pa.

The tolerance of 1% was set before this folder was first run. The error of similar meshes was known from [the held-out check](../../../../docs/science/held-out-accuracy.md).

The mesh study uses 20, 40 and 56 edges around the pipe. All terms are second order, so the error should fall with the square of the element size.

This case was added after the study of [the fastest pipe](../fastest-pipe/README.md) failed, because no other case with this kind of mesh studies the order. The tolerance, the order and the meshes were committed before its first run.

The geometry and the case are our own work, under the licence of this repository.

## Result of the first run

The pressure drop is within its tolerance, but the study fails. The errors are -0.005%, -0.13% and -0.07%, from coarse to fine. The coarsest mesh is right by chance, because errors of opposite sign cancel, so no order can be seen. The case stays in the list as failed.
