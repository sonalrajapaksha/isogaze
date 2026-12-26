# Bonded Neo-Hookean rubber block under 10% compression (mesh study)

Bonded ends create barreling and non-uniform axial stress; mesh convergence checked against differences. Public domain benchmark.

## Reference limit

The loaded area divided by the area free to bulge is 0.05²/(4 × 0.05²) = 0.25. The bonded faces have a stretch of 0.9 along the loading axis and constrain both transverse displacements. The four lateral faces can bulge. A thin bonded layer under infinitesimal strain would have a different stress distribution. The inherited −460 kPa figure has no traceable derivation and cannot certify this cube.

For a single linear brick with both ends bonded, every node lies on a platen. The resulting homogeneous strain gives σxx = 2 C10 (λ² − 1) / (3 λ^(5/3)) + 2 (λ − 1) / D1. At λ = 0.9 this gives −2.151 MPa, consistent with the isolated CalculiX brick. Additional nodes free the sides to move. The face stress then samples the bonded edge singularity, and the measured successive differences increase from 415 Pa to 5829 Pa across the three meshes. The mesh study fails. Keep the original 25% threshold and exclude this case from claims of validated stress.

The connector limits the initial bulk to shear modulus ratio to 1000 for compressible hyperelastic laws and refuses nearly incompressible quadratic tetrahedra above 10. These are screening limits. A quadratic hexahedron still requires mesh verification.
