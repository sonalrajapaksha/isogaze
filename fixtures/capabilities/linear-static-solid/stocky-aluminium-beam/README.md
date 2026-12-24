# Stocky aluminium beam

A solid beam of 300 mm × 50 mm × 50 mm is clamped over its whole root face. A force of 400 N acts across the free end. Young's modulus is 70 GPa and the Poisson ratio 0.33. The mean deflection of the free end is compared.

The reference value 9.957049e-05 m comes from `python3 tools/clamped_beam_reference.py 0.3 0.05 0.05 70e9 0.33 400 --order 5 --levels 3`, which solves three-dimensional elasticity and shares no code with CalculiX.

The mesh study uses 2, 3 and 5 elements through the height. The stress is singular along the edge of the clamped face, which limits the order of the deflection to about 1.4. This case was added after the study in [the deep beam](../deep-beam/README.md) failed. That study starts with one element through the height, which is too coarse to show an order. The tolerance, the order and the meshes of this case were committed before its first run.

The geometry and the case are our own work, under the licence of this repository.
