# Deep beam

A solid beam of 250 mm × 50 mm × 50 mm (length, width, height) is clamped over its whole root face. A force of 500 N acts across the free end. Young's modulus is 210 GPa and the Poisson ratio 0.3. The mean deflection of the free end is compared.

The reference value 2.422763e-05 m comes from `python3 tools/clamped_beam_reference.py 0.25 0.05 0.05 2.1e+11 0.3 500`, which solves three-dimensional elasticity with elements of order 4 on a mesh that is graded to the clamped edge. It shares no code with CalculiX. Order 5 with one more level of grading changes the value of the two square steel beams by less than 0.02%.

The tolerance of 1% was set before this folder was first run. The same shapes were measured earlier in [the held-out check](../../../../docs/science/held-out-accuracy.md), so these cases are known and not unseen.

The mesh study halves the element size twice. Second-order elements would give order 4 for a smooth solution. The stress is singular along the edge of the clamped face, with an exponent near 0.7 for this Poisson ratio, and this limits the order of the deflection to about 1.4.

The geometry and the case are our own work, under the licence of this repository.

## Result of the study

The study fails and stays in the list. The errors are -0.43%, -0.46% and -0.14%, so the first refinement does not help. The first mesh has one element through the height. The [stocky aluminium beam](../stocky-aluminium-beam/README.md) repeats the study with meshes that are fine enough.
