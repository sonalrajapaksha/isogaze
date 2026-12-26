# rotating-aluminum-blade-80rads

Prestressed/rotating cantilever strip. Reference: Southwell centrifugal stiffening formula for rotating cantilever blade. Public domain benchmark.

For an independent one-mode Rayleigh check, use the first stationary bending shape of a fixed-free beam. Write s = x/L, b = 1.875104068711961 and a = (cosh b + cos b)/(sinh b + sin b). Use φ(s) = cosh(bs) − cos(bs) − a(sinh(bs) − sin(bs)). The rotating beam geometric stiffness per unit density and area is Ω²(L²−x²)/2. Integrating (1−s²)φ′² over [0,1] and dividing by twice the integral of φ² gives 1.19333638. Add this coefficient times Ω² to the square of the stationary angular frequency, then take the square root and divide by 2π. The reference uses a rounded Southwell coefficient. This approximation assumes zero hub radius, a slender prismatic blade and no gyroscopic coupling.
