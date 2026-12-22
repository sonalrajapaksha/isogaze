# Phase 07 — Meshing and case setup

Requires Phase 06. Use [connectors](../docs/pipeline/connectors.md), [persistence](../docs/projects/persistence.md) and [formats](../docs/data/formats.md).

1. Land the gmsh connector: STEP or gmsh geometry in, volume mesh and quality metrics out, exported for OpenFOAM and CalculiX.
2. Define the versioned case document with validation of units, regions and completeness. Generate solver input from it. Ship templates for the P0 CFD and FEA problem classes.
3. Wire `Geometry`, `Mesh`, `Case`, `Solve` and `Verify` as graph stages with reuse of unchanged stages. Expose `mesh_generate` and `case_write` tools.
4. Add mesh quality refusal with recorded engineer override, and B15 loop latency measurement.

Exit with STEP → mesh → case → solve → verify run locally from one project for both P0 problem classes, with B15 recorded and stage reuse shown on a parameter change.

[Phase 07 status](../docs/product/phase-07-status.md)
