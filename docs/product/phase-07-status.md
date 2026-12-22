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
