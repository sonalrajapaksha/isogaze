# Phase 02 — Core model and headless vertical slice

Requires Phase 01. Use the [model](../docs/data/model.md), [planner](../docs/runtime/graph.md) and [numerical contract](../docs/science/numerics.md).

See the [Phase 02 implementation status](../docs/product/phase-02-status.md) for the current local slice, reproducible checks and open exit gates. Phase 01 remains open; work proceeds locally without representing its deferred evidence as complete.

1. Land minimal Rust workspace, exact toolchain, pinned lockfile and CI. Add schema-versioned immutable typed chunks, source generations and field/mesh validation.
2. Implement selected VTK XML and analytic synthetic sources. Verify catalog/payload separation, core meshes and point/cell field dtype preservation with F-MESH.
3. Add graph signatures, revision checks and bounded job API. Run one real scene’s surface, slice, contour, threshold and probe through headless recipes with exact data and a pressure history. Connect typed errors and basic provenance.
4. Add F-CUBE analytic comparisons, independent fixture checks and cancellation/output revision tests.

Exit with locked builds and unit/integration tests on supported OS, plus a headless command that reproduces the fixture outputs and validation report. Keep supported schema changes additive until review; revert incomplete operators independently.
