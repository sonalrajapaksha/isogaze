# Phase 07 status

[Phase 07 plan](../../plans/07-meshing-and-cases.md) · [Connectors](../pipeline/connectors.md) · [Verification](../science/verification.md) · [Phase 06 status](phase-06-status.md)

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

| Check | 23,328-cell pipe, overall pass | Cantilever, overall warn |
| --- | --- | --- |
| Convergence | Pass. Initial residuals Ux 3.9 × 10⁻⁹, Uy 1.8 × 10⁻⁸, Uz 3.1 × 10⁻⁸ and p 1.5 × 10⁻⁹. No equation is exempt | Warn. CalculiX reports no residual force norm |
| Mesh quality | Pass. Non-orthogonality 34.7°, skewness 0.469, aspect ratio 2.56 | Pass. Scaled Jacobian 0.468, aspect ratio 1.89, distortion 0.467 |
| Conservation | Pass. 1.5628 × 10⁻⁴ kg/s in and out, zero net at the logged precision | Pass. Net force 0.0024 N for a 100 N load |
| Physical bounds | Pass. Peak speed 0.003964 m/s against 0.0044 m/s | Pass. Displacement to length ratio 0.00074 against 0.01 |
| Boundary consistency | Pass. Three patches | Pass. 25 loaded and 25 fixed nodes, no free rigid motion |
| Reference comparison | Pass | Pass |

The version 1 reference results are unchanged at 0.323424 Pa and −0.740593 mm.

### Refusals

`case_document` covers document validation and region matching. `generated_input` covers mesh parsing, injected directives, the gmsh node order, a body without supports, mismatched references and the consistent load. On that test's flat tip face each corner node carries less than 10⁻⁹ N, and the total is 100 N within 10⁻⁸ N. `phase07_case_cli` runs the command for both templates and for a version 1 case.

### Limits and open points

- Real gmsh meshes have not been solved. The 07A export must match the [mesh input rules](../pipeline/connectors.md#exported-mesh-input).
- The iterative CalculiX solver failed `fea.force-balance` with a 0.124 N imbalance, so the document accepts only `direct`.
- The tetrahedral distortion limit is the 0.5 of the version 1 beam, which allows face angles from 30° to 120°. Unstructured gmsh meshes may exceed it. 07A and 07C need to agree a limit with the mesh quality refusal.
- `isogaze solve` and MCP `solve_run` still take version 1 only. 07C connects version 2 to the graph stages and adds `case_write`.
