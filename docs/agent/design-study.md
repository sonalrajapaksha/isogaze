# Design study

[Design proposals](proposals.md) · [Connectors](../pipeline/connectors.md) · [Benchmarks](../quality/benchmarks.md) · [Phase 08 status](../product/phase-08-status.md)

## Tolerance for B14

This section was committed before any study result was measured or compared.

Two results are compared in one of two ways. The mesh decides which.

| Level | Applies when | Must agree |
| --- | --- | --- |
| Arrays | Point count, cell count and connectivity are equal | Coordinates within 1e-9 of the largest coordinate. Each field within 2e-5 of its largest magnitude |
| Quantities | The meshes differ | Pressure drop, tip displacement and root reaction within 0.5% |

Both levels also need the same case document, solver, solver version and image digest, the same field names, associations and component counts, the same checks, quantities and units in the report, and the same verdict for each check.

Only the array level meets B14. Agreement at the quantity level is recorded as that and leaves B14 open.

- **2e-5 for fields.** CalculiX prints six significant digits, so one unit in the last digit is up to 1e-5 of a value. The limit is two units. It is 750 times tighter than the strictest reference tolerance of the two studies, 1.5%.
- **0.5% for quantities.** The recorded error of these meshes against theory or the three-dimensional solution is below 0.2% for each study shape. Two meshes can miss in opposite directions, which gives 0.4%. [Held-out accuracy](../science/held-out-accuracy.md)
- **Root stress is shown but not compared.** The stress at a fixed end depends on the local mesh.
