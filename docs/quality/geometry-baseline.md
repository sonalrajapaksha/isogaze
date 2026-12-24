# Initial B29 failure measurements

All 20 historical imports used first-order tetrahedra and the original checker. The limits were a scaled Jacobian of at least 0.05, aspect ratio at most 50, volume deviation at most 2% and area deviation at most 5%. The probe below recovered the same extreme cell by repeating the import and inspecting the CAD entities that own its four nodes. Lengths are divided by the original size floor (bounding diagonal divided by 80). A vertex uses the shortest incident curve. These associations locate the failure and do not prove causality.

| Historical case | Scaled Jacobian | Aspect | Volume error | Area error | Worst cell support and smallest CAD edge / floor |
|---|---:|---:|---:|---:|---|
| vis-assembly-001 | 0.0153185 | 12.1563 | 0.127% | 0.073% | Plane, Point (0.9067) |
| vis-assembly-002 | 0.0250477 | 9.93095 | 0.455% | 0.034% | Point (0.9822) |
| vis-assembly-003 | 2.84705e-05 | 3743.59 | 2.342% | 0.184% | Point (4.926e-05) |
| vis-assembly-004 | 0.00755537 | 47.0395 | 2.613% | 0.978% | Circle, Cone, Point (0.08596) |
| vis-assembly-005 | 0.00342829 | 122.05 | 2.364% | 0.810% | Circle (6.41) |
| vis-assembly-006 | — | — | — | — | 3D mesh generation failed: Edge 20335 23129 has no common node with edge 17353 22819 |
| vis-assembly-007 | 0.0197039 | 10.8928 | 0.199% | 0.090% | Plane, Point (0.91) |
| vis-assembly-008 | 0.0196884 | 10.8998 | 0.144% | 0.078% | Plane, Point (0.9067) |
| vis-assembly-009 | 0.0127336 | 9.61245 | 0.107% | 0.014% | Line, Point (0.8382) |
| vis-assembly-010 | 0.0192302 | 10.8967 | 0.170% | 0.080% | Plane, Point (0.91) |
| vis-part-041 | — | — | — | — | 3D mesh generation failed: Invalid boundary mesh (overlapping facets) on surface 212 surface 220 |
| vis-part-042 | 0.00203681 | 77.0813 | 0.525% | 0.072% | Point (0.03829) |
| vis-part-043 | 6.81134e-05 | 3921.88 | 0.933% | 0.076% | BSpline, Point (0.000125) |
| vis-part-044 | 2.1729e-05 | 22647.1 | 0.336% | 0.040% | Plane, Point (0.01166) |
| vis-part-045 | 0.0439194 | 7.22496 | 0.014% | 0.009% | Line (42.18) |
| vis-part-046 | 9.71288e-05 | 1541.61 | 0.975% | 0.062% | BSpline surface, Circle (40.96) |
| vis-part-047 | 1.65478e-05 | 23679.9 | 0.051% | 0.111% | Line, Plane, Point (1.703) |
| vis-part-048 | 0.0145874 | 19.6878 | 0.179% | 0.058% | Line, Plane, Point (0.3699) |
| vis-part-049 | 0.00226575 | 124.503 | 0.487% | 0.009% | Point (0.03801) |
| vis-part-050 | 0.00361247 | 54.9181 | 0.324% | 0.367% | Line, Plane (15.16) |

## Failure groups

- Eighteen meshes missed the Jacobian threshold. Nine also exceeded the aspect limit. Three missed the volume gate, including two with both quality failures. No measured mesh exceeded the area gate or had inverted elements.
- Six worst cells included a CAD point or curve with an incident edge shorter than a tenth of the sizing floor. Seven more had a shortest incident edge below the floor. The other five lay on longer curves, planes or spline features. Case 047 has three nearly collinear corners on its lower Y face. The mesher worker reproduced the failure after switching algorithms, removing the floor and trying relocation and local refinement. Its shortest CAD edge was 0.325 micrometres across a 55.2 mm diagonal.
- Two imports stopped before a mesh existed. Case 006 had disconnected edges and case 041 had overlapping facets. The probe reached its timeout while reproducing 006.
- The original checker used linear cells. Quadratic inversion cannot explain these failures. It enabled Netgen twice. The independent B29 Jacobian divides the absolute determinant by the greatest corner edge product, without regular-tet normalisation. The aspect measure divides longest edge by inradius and multiplies by √6/12. The product runner also checks the connector’s quadratic quality and retains the stricter value.

The licence audit removed four of the original 20. This table keeps the historical measurements for comparison. Only retained files participate in the product rerun.

## Product trials

The first four retained assemblies failed size planning with global curvature estimates from 1,062,907 to 131,555,051 cells. The first five additional reference parts produced four empty face selections and one rejected estimate. The mesher worker moved the extra curvature cost to the affected faces, retained the curvature constraint and checked applied shapes by their output digest. The unlabelled benchmark drops load-region selections. The first retained assembly then passed with 91,385 quadratic tetrahedra, minimum Jacobian 0.11604 and aspect ratio 4.54. Its volume error was 0.1152% and area error 0.0073%. It took 28.99 seconds with peak mesher memory of 162,996,224 bytes. It had no accepted repairs or refinement.

The mesher worker compared interior-node relocation on the original first-order probes. The worst Jacobian of part 045 rose from 0.043919 to 0.050744 with 24 accepted moves and the same 5,696 cells. On part 050 it rose from 0.003612 to 0.004068 and stayed below threshold. These two diagnostics concern individual metrics. Only the supervised product results enter the score.

The geometry worker found that an unsuccessful sliver removal could return the original shape, and that one accepted change could consume a later target. The product recheck keeps the unmodified solid when the service explicitly refuses an optional repair. It retains the reason in the JSON. The service still refuses open or unusable geometry. File-level deadlines, volume, area, mesh limits and the pass-rate requirement remain fixed.
