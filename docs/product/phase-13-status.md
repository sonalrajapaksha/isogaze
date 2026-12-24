# Phase 13 status

[Phase 13 plan](../../plans/13-geometry-and-meshing.md) · [Geometry corpus](../quality/geometry-corpus.md) · [Evidence map](../quality/traceability.md)

## Result

The parts of the plan are built. **Two of the three exit conditions are not met**, so later phases carry them as open work.

| Exit condition | State | Evidence |
| --- | --- | --- |
| B29 on the unseen files, 95% | Not met: 43% | [Reserved B29 measurement](#reserved-b29-measurement) |
| Regions kept through 100 seeded design changes | Met | No region moved to a wrong face in the visible or the hidden changes. Isogaze refuses a change that it cannot decide. [Region changes](../quality/geometry-corpus.md#region-changes) |
| An engineer models and meshes all three products alone | Not met | An agent modelled them. No engineer has done it yet. [Products](../../fixtures/products/README.md) |

## Steps of the plan

| Step | State | Limits |
| --- | --- | --- |
| 1. Corpus | 204 parts and 57 assemblies, one third unseen | |
| 2. Geometry service | Reads STEP assemblies with names, colours and tolerances in a container without network | A file without a length unit is refused until someone states the unit |
| 3. Faults and repairs | Each repair is listed and can be refused | A missing face is named, not invented |
| 4. Parametric parts and agentic CAD | The agent and the engineer edit the same draft. The agent models, meshes, solves, reads the result and changes the shape | The desktop does not start an agent. Nobody has used the new screens in a real window yet |
| 5. Named regions | A lost or ambiguous region stops the run | [What the shape cannot show](../pipeline/regions.md#what-the-shape-cannot-show) |
| 6. Contacts and fluid volumes | Found, listed and decided by the engineer | No solver of this version calculates a sliding contact. That is Phase 14 |
| 7. Meshing | Tetrahedra, swept sections and wall layers in sweeps | A case with shells or beams cannot be solved from CAD |
| 8. Refinement and wrapping | A design needs a second mesh that is at least 1.3 times finer where it is judged | Wrapping exists as functions of the library. No command wraps a broken file by itself |

## Products made by the agent

| Product | State |
| --- | --- |
| Bracket | Qualified on two meshes: 85.3 of 92 MPa, 0.206 of 0.3 mm, 91 of 200 g. The proposal waits for an engineer |
| Enclosure | Not qualified. The last shape has 5.3 of 22.5 MPa on one mesh. The computer had no memory for a finer one |
| Pump | Not qualified. The estimated remaining error is 6.9% for the movement and 5.3% for the stress, and 5% is allowed |

## B29 visible geometry

**The 95% target is not met.** At the original 30-second deadline, the release at `56496111` accepted 64 of 137 parts and 15 of 37 assemblies. That is 79 of 174 visible cases (45.40%). The runner SHA-256 is `ee53cf6d0d40bf558063e61fd6b5c69deb5eb08ba36f0798a99559fb011b2f3f`.

Compared with the same files at `0d282bc6`, parts rose from 61 to 64 with four gains and one loss. Assemblies rose from seven to 15 with eight gains and no loss. The one loss, `vis-part-085-292ccb61.step`, measured a minimum scaled Jacobian of 0.04208 against 0.05.

The [release measurements](../quality/geometry-release.md) record 33 mesh quality failures, 30 timeouts, 18 generation errors, nine import refusals, four sizing errors and one volume deviation. The [paired trials](../quality/geometry-guard-c.md) use a diagnostic deadline. They have no effect on the release result.

## Reserved B29 measurement

**29 of 67 parts and 8 of 20 assemblies passed, 37 of 87 in total (42.53%).** The target of 95% is not met. [Hidden files](../quality/geometry-corpus.md#hidden-files)
