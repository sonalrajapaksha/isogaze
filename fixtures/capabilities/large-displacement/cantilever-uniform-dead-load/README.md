# Cantilever under a uniformly distributed dead load

The strip has length 1.0 m, width 0.03 m and thickness 0.006 m. Young’s modulus is 200 GPa. A total force of 388.8 N acts in the fixed positive z direction, split equally between the two long faces. This applies a line load of 388.8 N/m to the centerline throughout the deformation.

With s the arc length divided by L and β = qL³/(EI) = 3.6, the elastica satisfies θ″(s) = −β(1 − s) cos θ(s), θ(0) = 0 and θ′(1) = 0. The internal force at a cut carries the load on the remaining material length. The tip displacement is L times the integral of (cos θ − 1, sin θ) over the unit interval.

The script shoots backwards from the free end using fourth-order Runge–Kutta and bisects the unknown tip angle. A second calculation iterates θ(s) = β ∫ min(s,t)(1 − t) cos θ(t) dt by composite midpoint quadrature. Both displacements must agree to 10⁻⁷ L before comparison. The beam formula omits shear and support boundary layers.

The relative tolerance is 1.5%. License CC0-1.0.
