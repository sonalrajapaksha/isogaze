# Phase 13 — Geometry and meshing

Requires Phase 12 and the STEP work of [Phase 10](10-geometry.md). Use the [architecture](../docs/product/full-platform/architecture.md#5-meshing) and the [connectors](../docs/pipeline/connectors.md).

1. Collect 200 CAD files and 50 assemblies that may be used, from simple to ugly. Keep a third unseen.
2. Run OpenCASCADE in a supervised geometry service. Read STEP assemblies with names, colours and tolerances.
3. Find and fix gaps, slivers and small features. Every change is listed and can be refused.
4. Add parametric parts and assemblies with build123d, a sketcher and direct editing in the desktop. The agent and the engineer edit the same model.
5. Keep named regions through shape changes. An unmatched region stops the run.
6. Find contacts between parts and fluid volumes inside assemblies.
7. Mesh solids, shells, beams, swept regions and flow volumes with boundary layers. Size follows curvature, thickness and wanted accuracy.
8. Refine from the error of a solve, and wrap geometry that cannot be repaired.

Exit with B29 on the unseen files, regions kept through 100 seeded design changes, and an engineer who models and meshes all three products alone. Stop at step 4 and use a CAD connector if the pilot engineers prefer their own CAD tool for modelling.
