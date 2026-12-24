# Upright aluminium beam

A solid beam of 600 mm × 30 mm × 60 mm (length, width, height) is clamped over its whole root face. A force of 200 N acts across the free end. Young's modulus is 70 GPa and the Poisson ratio 0.25. The mean deflection of the free end is compared.

The reference value 3.826729e-04 m comes from `python3 tools/clamped_beam_reference.py 0.6 0.03 0.06 7e+10 0.25 200`, which solves three-dimensional elasticity with elements of order 4 on a mesh that is graded to the clamped edge. It shares no code with CalculiX. Order 5 with one more level of grading changes the value of the two square steel beams by less than 0.02%.

The tolerance of 1% was set before this folder was first run. The same shapes were measured earlier in [the held-out check](../../../../docs/science/held-out-accuracy.md), so these cases are known and not unseen.

The geometry and the case are our own work, under the licence of this repository.
