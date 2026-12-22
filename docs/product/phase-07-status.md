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

148 of 1,002 elements are above 0.5 and none is above 0.75, so the mesh passes `fea.mesh-quality` with the [tetrahedral limit](../science/verification.md#mesh-quality). The scaled Jacobian and aspect ratio are inside their limits of 0.2 and 20.

A sweep of 48 gmsh combinations used four sizes from 0.02 m to 0.01 m, two surface algorithms, two volume algorithms, and no extra optimizer, Netgen or relocation. The maximum distortion ranged from 0.558 to 0.777, so some of those settings would fail 0.75.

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

- Hybrid meshes, boundary layers and local size control are not supported.
- `mesh_generate` and the graph stages belong to 07C.

## 07B

07B adds the version 2 case document, one template per P0 problem class, solver input generation for exported meshes, and `isogaze case write`. The [connector spec](../pipeline/connectors.md#version-2) defines the document and the mesh files it accepts. Both case versions share one path for input generation, result reading and verification.

### Reference runs

The runs used the pinned OpenFOAM 2412 and CalculiX 2.23 images on macOS arm64 with Docker Desktop, with the shipped templates and the `leastSquares` gradient scheme. The tests generate the tetrahedral meshes, because the gmsh connector was not available. [Integration](#integration) has the current pipe results.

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

- The iterative CalculiX solver fails `fea.force-balance` and `fea.convergence`, so the document accepts only `direct`.
- `isogaze solve` and MCP `solve_run` still take version 1 only. 07C connects version 2 to the graph stages and adds `case_write`.

## Integration

07A and 07B are merged on `phase07/integration`. The live tests in `external_mesh` run STEP, gmsh mesh, version 2 case, solve and verification report in one pass. The pipe uses the template with a length of 0.1 m and 200 iterations. The cantilever uses the template as shipped.

### Reference results

| Case | Mesh | Measured | Analytic | Relative error | Tolerance | Report |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| STEP pipe, swept, 56 edges per turn | gmsh, 13,892 prisms | 0.063981 Pa | 0.064000 Pa | −0.03% | 4% | Pass |
| STEP pipe, tetrahedra at 0.8 mm | gmsh, 67,430 tetrahedra | 0.063013 Pa | 0.064000 Pa | −1.54% | 4% | Pass |
| STEP cantilever, tip displacement | gmsh, C3D10 | 0.742380 mm | 0.744048 mm | −0.22% | 1.5% | Pass |
| Generated pipe | 23,328 tetrahedra | 0.018825 Pa | 0.019200 Pa | −1.95% | 4% | Pass |
| Generated pipe along z, renamed regions | 6,912 tetrahedra | 0.018493 Pa | 0.019200 Pa | −3.68% | 4% | Pass |
| Generated cantilever, both orientations | 960 C3D10 | 0.741262 mm | 0.744048 mm | −0.37% | 1.5% | Pass |

Tetrahedral flow meshes are solved on their median dual. [Accuracy](../science/held-out-accuracy.md) gives the method, the refinement tables, the held-out cases, the supported range and the reason for each tolerance.

The version 1 reference pressure drop is unchanged at 0.323424 Pa and the tip displacement at −0.740593 mm.

### Limits met

| Limit | What it stops |
| --- | --- |
| 256 MiB container memory | Dual meshes above about 40,000 cells. 198,197 tetrahedra used 211 MiB. A graded mesh with 53,977 dual cells was killed |
| 64 MiB staging | Reached near 200,000 tetrahedra until the connector stopped storing the mesh twice. The limit did not change |
| 120 s default wall time | Default tetrahedral meshes above Re 400 need 600 iterations and 250 to 330 s on a busy Mac. Set a longer wall time for them |

### Gradient scheme

These measurements led to the choice of `pointCellsLeastSquares`. They were made on the tetrahedra themselves, before the median dual, so the errors in the table no longer describe the connector.

External meshes use `pointCellsLeastSquares`. The version 1 wedge keeps `Gauss linear`. The wall shear column compares the viscous force from the near-wall cell velocities with the exact force. In developed flow the pressure force must balance it, so the last column should be 1.

| Mesh | Cells | Scheme | Pressure drop error | Wall shear error | Pressure force / wall shear |
| --- | ---: | --- | ---: | ---: | ---: |
| gmsh | 9,959 | `leastSquares` | +17.3% | +15.1% | 1.00 |
| gmsh | 22,329 | `leastSquares` | +20.0% | +15.4% | 1.03 |
| gmsh | 72,115 | `leastSquares` | +18.7% | Not computed | Not computed |
| gmsh | 9,959 | `pointCellsLeastSquares` | +0.4% | +3.4% | 0.96 |
| gmsh | 22,329 | `pointCellsLeastSquares` | −1.0% | +2.2% | 0.96 |
| gmsh | 72,115 | `pointCellsLeastSquares` | −1.8% | +1.4% | 0.97 |
| Generated | 6,912 | `leastSquares` | +1.2% | +16.6% | 0.86 |
| Generated | 23,328 | `leastSquares` | −0.8% | +15.6% | 0.85 |
| Generated | 55,296 | `leastSquares` | −1.7% | +15.0% | 0.85 |
| Generated | 6,912 | `pointCellsLeastSquares` | −6.1% | +1.4% | 0.92 |
| Generated | 23,328 | `pointCellsLeastSquares` | −6.9% | +1.3% | 0.92 |
| Generated | 55,296 | `pointCellsLeastSquares` | −6.9% | +1.4% | 0.92 |

The runs used 150 to 400 iterations. The two 55,296-cell runs stopped at 200 with `Uz` residuals of 4.5 × 10⁻⁴ and 1.5 × 10⁻⁴, above the 10⁻⁵ limit, so their values are approximate.

The table shows why `leastSquares` looked accurate on the generated mesh. It overestimates the wall shear by about 15% on both kinds of mesh. On gmsh meshes the pressure drop balances that shear, so it is too high as well. On the generated meshes the pressure drop falls about 15% short of the shear, and the two errors cancel. The 0.78% agreement was a coincidence.

The pressure gradient term is responsible. On the 9,959-cell mesh, changing only `grad(p)` to `pointCellsLeastSquares` moved the error from +17.3% to −3.6%. Keeping only `grad(p)` on `leastSquares` gave +22.6%. Moving the interior points of the 6,912-cell generated mesh by up to 0.25 mm changed the `leastSquares` error only from +1.2% to +1.5%, so irregular points alone do not cause the difference between the meshes. Why the pressure force and the shear differ on the generated meshes is not established.

Two limits follow. The new scheme does not converge to the analytic pressure drop. Its error drifts from +0.4% to −1.8% on gmsh meshes and is near −6.9% on the two finer generated ones, close to the 8% tolerance. A pass shows agreement within that tolerance, not convergence with refinement.

The 07A report said the new scheme costs about eight times as much per iteration. That run shared the processor with other work. With only one heavy job running, 200 iterations on 9,959 cells took 12.2 s, against 4.9 s with `leastSquares`, about 2.5 times as long. Each figure is one run.

### gmsh on amd64

The amd64 variant of the pinned image ran under emulation on arm64. All 18 gmsh tests passed, including `checkMesh` on the swept and tetrahedral pipes, the CalculiX solve and cancellation. The run used a temporary local change that selects the platform, because the connector always uses the host architecture. OpenFOAM itself ran on arm64. No amd64 host and no amd64 OpenFOAM run is recorded here.

The two architectures give different meshes for the same request, and both meet the limits.

| Measure | arm64 | amd64 |
| --- | ---: | ---: |
| Swept pipe prisms | 13,892 | 13,846 |
| Pipe tetrahedra at 0.8 mm | 67,430 | 67,526 |
| Cantilever minimum scaled Jacobian, limit 0.2 | Pass | 0.274 |
| Cantilever maximum distortion, limit 0.75 | Pass | 0.568 |

The first amd64 cantilever had a sliver with a scaled Jacobian of 0.013. The mesher now uses MeshAdapt surfaces and two Netgen passes, which removes it.

### Open points

- Unswept flow at Re 1500 is 2.5% off at the finest mesh that fits the limits.
- The bend is one case with a discretisation uncertainty of about 4%. Junctions and changes of section have no evidence.
- A review found two faults in the median dual at this commit. Fluid can cross between two ducts that share a single wall node, and folded or misoriented source tetrahedra are no longer refused. `phase07/stages` carries the fix. Do not use the dual on such meshes before that merge.
