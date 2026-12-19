# Phase 05 — Scientific analysis, visualization and time

Requires Phase 04. Use [operators](../docs/science/operators.md), [time/charts](../docs/visualization/analysis.md) and [graph planning](../docs/runtime/graph.md).

1. Implement the P0 operator matrix in independently reviewable geometry, field/flow and reduction PRs. Predeclare method, units, association, expected topology, tolerances, and exact/preview behavior.
2. Add compatible temporal fusion, bounded prefetch and explicit time matching. Verify irregular time and independent outputs with F-TIME and request/cancel races.
3. Deliver linked charts/tables, virtual sorting and selection, layout/widget/camera features, precise picking and labeled LOD. Add structured volume rendering and device fallback.
4. Exercise CFD sections/integrals, FEA deformation/threshold/comparison and a multi-sink history over RAM-scale data.

Exit with reviewed B05, interactive B06 and operator B12 evidence, rendering B07 results for the supported matrix and documented exceptions under investigation. Keep old backends available until new method versions independently pass.
