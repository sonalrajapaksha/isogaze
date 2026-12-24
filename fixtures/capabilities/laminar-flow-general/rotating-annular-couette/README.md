# Rotating annular Couette flow

A closed annulus contains a Newtonian fluid with density 1,000 kg/m³ and kinematic viscosity 0.001 m²/s. The 0.01 m inner cylinder rotates at 2 rad/s. The 0.02 m outer cylinder is stationary and both end walls allow slip.

For steady axisymmetric flow, the circumferential velocity is (Ar+B/r), where (B=Omega r_i^2r_o^2/(r_o^2-r_i^2)) and (A=-B/r_o^2). The pressure rise is the integral of (ho(Ar+B/r)^2/r) between the cylindrical walls. The reference tolerance is 10%, allowing for face geometry and extrapolating pressure at the two walls. Fixture data are CC0-1.0.

Run `isogaze solve case.json --mesh mesh.json --wall-time 30 --out result.json` from the fixture directory.
