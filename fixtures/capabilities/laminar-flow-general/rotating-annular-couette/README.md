# Rotating annular Couette flow

A closed annulus contains a Newtonian fluid with density 1,000 kg/m³ and kinematic viscosity 0.001 m²/s. The 0.01 m inner cylinder rotates at 2 rad/s. The 0.02 m outer cylinder is stationary and both end walls allow slip.

For steady axisymmetric flow, the circumferential velocity is (Ar+B/r), where (B=Omega r_i^2r_o^2/(r_o^2-r_i^2)) and (A=-B/r_o^2). The pressure rise is the integral of (ρ(Ar+B/r)^2/r) between the cylindrical walls. The reference tolerance is 3%. The 144 by 52 by 1 mesh yielded 0.08546534 Pa against 0.08688100 Pa, a 1.63% error. The solver used 5,600 steps with pressure and velocity relaxation of 0.2 and 0.82. The measured solve time was 195 seconds. Fixture data are CC0-1.0.
