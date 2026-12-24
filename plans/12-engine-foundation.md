# Phase 12 — Engine and evidence foundation

Requires Phase 08. The scope comes from [ADR 0009](../docs/architecture/decisions/0009-full-engineering-platform.md). Phases 09 and 10 can continue in parallel. Use the [architecture](../docs/product/full-platform/architecture.md) and the [evidence rules](../docs/product/full-platform/evidence.md).

1. Build the capability registry. The CLI, the desktop and the agent show the same level, range and evidence for every capability. Move the connector conformance work of Phase 11 here.
2. Let a solve use the cores, memory and time that the engineer grants. Add estimates, checkpoints and continuation.
3. Define the general case model. Convert both existing templates to it with byte-identical solver input.
4. Take natural frequencies from level 0 to level 2 with CalculiX, along the full path of one capability.
5. Store engines with source, build recipe, licence and digest. Build CalculiX and OpenFOAM natively for macOS and Linux, and test Windows.
6. Add materials with sources and lower bounds.
7. Add requirements, assumptions and claims to the project, and the first 50 problems of the agent exam.
8. Raise ten different capabilities to level 2 and record the effort for each. At least two are flow, two are nonlinear, and one uses a new engine.

Exit with B18 and B28 passing for two engines, ten capabilities at level 2 or above, a corrected capability matrix without open † marks for Phases 13 to 15, and a published forecast for the whole matrix. Stop and return to ADR 0009 if fewer than six of the ten reach level 2.
