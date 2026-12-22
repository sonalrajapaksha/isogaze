# Phase 07 status

[Phase 07 plan](../../plans/07-meshing-and-cases.md) · [Connectors](../pipeline/connectors.md) · [gmsh ADR](../architecture/decisions/0006-gmsh-version-and-distribution.md) · [Phase 06 status](phase-06-status.md)

## 07A

07A adds the gmsh connector, a mesh model with named regions, mesh quality metrics, OpenFOAM and CalculiX exports, and `isogaze mesh`. The [connector spec](../pipeline/connectors.md#mesh-request) defines the request and the accepted geometry. The evidence comes from macOS arm64 with Docker Desktop.

### Reference meshes

| Measure | Pipe for OpenFOAM | Cantilever for CalculiX |
| --- | ---: | ---: |
| Maximum element size | 0.0012 m | 0.02 m |
| Points | 5,095 | 2,293 |
| Elements | 22,329 four-node tetrahedra | 1,002 C3D10 |
| Boundary faces | inlet 149, outlet 149, wall 5,308 | root 14, tip 14, sides 824 |

`checkMesh` in the OpenFOAM 2412 image reports "Mesh OK" for the pipe, with three patches and one cell zone. Its minimum volume of 9.037 × 10⁻¹¹ m³, non-orthogonality of 67.84°, skewness of 0.8115 and aspect ratio of 7.769 match the connector within 10⁻⁴ relative.

CalculiX 2.23 solves the cantilever export without warnings. The tip moves 0.74222 mm under 100 N, against 0.74405 mm from beam theory, a 0.25% difference. The root reaction is 100.0 N. A 1 MPa pressure on the exported tip surface gives an axial reaction of 1,600 N.

### Cantilever element quality

Distortion is equiangle skew against 60°, as in the [verification spec](../science/verification.md).

| Metric | Minimum | 5% | Median | 95% | 99% | Maximum |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Distortion | 0.048 | 0.158 | 0.406 | 0.557 | 0.558 | 0.558 |
| Scaled Jacobian | 0.236 | 0.375 | 0.526 | 0.796 | 0.821 | 0.970 |
| Aspect ratio | 1.077 | 1.380 | 1.715 | 2.234 | 2.239 | 2.242 |

148 of 1,002 elements exceed the 0.5 distortion limit of the beam case, so this mesh fails `fea.mesh-quality`. The scaled Jacobian and aspect ratio are inside their limits of 0.2 and 20.

The limit was not met by other gmsh settings. A sweep of 48 combinations used four sizes from 0.02 m to 0.01 m, two surface algorithms, two volume algorithms, and no extra optimizer, Netgen or relocation. The maximum distortion ranged from 0.558 to 0.777.

### Use with 07B cases

The 07B command `isogaze case write` at `3928a77` accepts both exports with its shipped templates. The pipe length in the template was set to 0.1 m to match the fixture. The generated inputs were then run directly in the solver images.

The cantilever moves 0.74222 mm at the tip, 0.25% from beam theory.

The pipe converges, but its pressure drop is 17% to 20% high with the generated `leastSquares` gradient scheme, outside the 8% tolerance. Refinement does not remove the error. The analytic value is 0.0640 Pa.

| Cells | Gradient scheme | Pressure drop | Relative error |
| ---: | --- | ---: | ---: |
| 9,959 | `leastSquares` | 0.0750 Pa | 17.3% |
| 22,329 | `leastSquares` | 0.0768 Pa | 20.0% |
| 72,115 | `leastSquares` | 0.0760 Pa | 18.7% |
| 9,959 | `pointCellsLeastSquares` | 0.0643 Pa | 0.4% |
| 22,329 | `pointCellsLeastSquares`, 150 iterations | 0.0633 Pa | −1.0% |

The excess is uniform along the pipe, and the mean axial velocity is within 3% of the exact profile at every station. `pointCellsLeastSquares` took about eight times as long per iteration. The 72,115-cell mesh was not solved with it.

### Capacity

The container limit is 256 MiB.

| Pipe tetrahedra | Container peak | Mesher time |
| ---: | ---: | ---: |
| 22,329 | 46 MiB | Not recorded |
| 72,115 | 69 MiB | Not recorded |
| 168,955 | 120 MiB | 4.8 s |
| 294,005 | 186 MiB | 9.2 s |

A maximum size of 0.0003 m exceeds the limit and returns a container memory budget error. Two runs of the pipe request gave the same mesh digest.

### Refusals and supervision

Tests cover commands hidden in `.geo` files, geometry outside the request directory, ambiguous and empty selections, surfaces and volumes without a region, unsupported versions, and exports for the wrong solver. Cancellation stopped the mesher 0.93 s after the request and left no staging files. A run without a container runtime reports gmsh as unavailable.

### Limits and open points

- The cantilever mesh exceeds the 0.5 distortion limit. The limit and the metric are unchanged. 07A, 07B and 07C need to agree a limit for unstructured tetrahedra.
- The pipe case needs a gradient scheme decision in 07B before a gmsh mesh can pass its reference check.
- The amd64 gmsh image has not been run.
- Hybrid meshes, boundary layers and local size control are not supported.
- `mesh_generate` and the graph stages belong to 07C.

## 07B

07B adds the version 2 case document, one template per P0 problem class, solver input generation for exported meshes, and `isogaze case write`. The [connector spec](../pipeline/connectors.md#version-2) defines the document and the mesh files it accepts. Both case versions share one path for input generation, result reading and verification.

### Reference runs

The runs used the pinned OpenFOAM 2412 and CalculiX 2.23 images on macOS arm64 with Docker Desktop, with the shipped templates. The tests generate the tetrahedral meshes, because the gmsh connector was not available.

| Case | Mesh | Measured | Analytic | Relative error | Tolerance |
| --- | --- | ---: | ---: | ---: | ---: |
| Full 3D pipe, pressure drop | 23,328 tetrahedra | 0.0190507 Pa | 0.0192000 Pa | 0.78% | 8% |
| Same pipe along z, renamed regions | 6,912 tetrahedra | 0.0194211 Pa | 0.0192000 Pa | 1.15% | 8% |
| Cantilever, tip displacement | 960 C3D10 | 0.741262 mm | 0.744048 mm | 0.37% | 3% |
| Same beam along z, renamed regions, load along +y | 960 C3D10 | 0.741262 mm | 0.744048 mm | 0.37% | 3% |

| Check | 23,328-cell pipe, overall pass | Cantilever, overall pass |
| --- | --- | --- |
| Convergence | Pass. Initial residuals Ux 3.9 × 10⁻⁹, Uy 1.8 × 10⁻⁸, Uz 3.1 × 10⁻⁸ and p 1.5 × 10⁻⁹. No equation is exempt | Pass. Equilibrium residual 1.3 × 10⁻⁶ N, computed by Isogaze, against 0.001 N |
| Mesh quality | Pass. Non-orthogonality 34.7°, skewness 0.469, aspect ratio 2.56 | Pass. Scaled Jacobian 0.468, aspect ratio 1.89, distortion 0.467 |
| Conservation | Pass. 1.5628 × 10⁻⁴ kg/s in and out, zero net at the logged precision | Pass. Net force 0.0024 N for a 100 N load |
| Physical bounds | Pass. Peak speed 0.003964 m/s against 0.0044 m/s | Pass. Displacement to length ratio 0.00074 against 0.01 |
| Boundary consistency | Pass. Three patches | Pass. 25 loaded and 25 fixed nodes, no free rigid motion |
| Reference comparison | Pass | Pass |

The version 1 reference results are unchanged at 0.323424 Pa and −0.740593 mm.

### Equilibrium residual

[`fea.convergence@2`](../science/verification.md#convergence) computes the residual that version 1 expected from the solver. The limit is unchanged at 0.001 N. All values are in newtons.

| Run | Residual norm | Rounding bound | Largest component | Free degrees of freedom | Convergence | Net force | Force balance |
| --- | ---: | ---: | ---: | ---: | --- | ---: | --- |
| Version 1 beam, direct | 8.0 × 10⁻⁹ | 1.1 × 10⁻⁵ | 2.4 × 10⁻⁹ | 1,080 | Pass | 0.0010 | Pass |
| Version 2 beam, direct | 1.3 × 10⁻⁶ | 2.0 × 10⁻⁶ | 3.3 × 10⁻⁷ | 6,000 | Pass | 0.0024 | Pass |
| Version 1 beam, iterative | 0.224 | 1.1 × 10⁻⁵ | 0.030 | 1,080 | Fail | 0.091 | Fail |
| Version 2 beam, iterative | 0.315 | 2.0 × 10⁻⁶ | 0.022 | 6,000 | Fail | 0.124 | Fail |
| Synthetic, 0.05 N moved between two free nodes | 0.0707 | | | | Fail | unchanged | Pass |

Both direct residuals are below their rounding bound, so they show only that the true residual is at or below that level. The iterative runs use a path compiled only for tests. The case document still rejects that solver.

### Refusals

`case_document` covers document validation and region matching. `generated_input` covers mesh parsing, injected directives, the gmsh node order, a body without supports, mismatched references and the consistent load. On that test's flat tip face each corner node carries less than 10⁻⁹ N, and the total is 100 N within 10⁻⁸ N. `phase07_case_cli` runs the command for both templates and for a version 1 case.

### Limits and open points

- Real gmsh meshes have not been solved. The 07A export must match the [mesh input rules](../pipeline/connectors.md#exported-mesh-input).
- The iterative CalculiX solver fails `fea.force-balance` and `fea.convergence`, so the document accepts only `direct`.
- The tetrahedral distortion limit is the 0.5 of the version 1 beam, which allows face angles from 30° to 120°. Unstructured gmsh meshes may exceed it. 07A and 07C need to agree a limit with the mesh quality refusal.
- `isogaze solve` and MCP `solve_run` still take version 1 only. 07C connects version 2 to the graph stages and adds `case_write`.
