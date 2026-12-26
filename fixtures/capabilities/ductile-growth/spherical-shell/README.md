# Measure the tensile void index at the inner radius of an internally pressurized thin spherical shell.

At the bore radial stress is minus pressure and each hoop stress exceeds it by the yield strength. Plastic incompressibility gives equivalent plastic strain 2(1-nu)Y((f/a)^3-1)/E for front f=1.15a. Evaluate the endpoint Rice Tracey index at mean stress divided by yield strength. Quadratic interpolation gives a second order target for boundary stress and strain with allowance of 0.6 for recovery and mesh curvature. The relative bound is 0.05. Project licence.

The first check used the wrong elastic coefficient and the largest mesh exceeded its memory grant. Integrating radial compatibility with hoop stress minus radial stress equal to yield gives r dq/dr + 3 q = −3(1−ν)Y/E, where q is the plastic hoop strain. Use zero q at the front and equivalent strain 2q. The corrected expression removes a spurious factor (1+ν). This correction keeps the predeclared accuracy and study order. The intermediate angular sequence used 2, 4 and 8.

The 8 by 8 angular grid reached the 120 second wall limit. The study halves radial spacing on every refinement and uses 2, 4 and 6 angular divisions. The analytical solution depends only on radius. Report radial error with this angular schedule.
