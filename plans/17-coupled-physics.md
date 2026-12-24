# Phase 17 — Coupled physics, motion, impact and electromagnetics

Requires Phases 14 and 15. Use the [physics build-out](../docs/product/full-platform/physics.md#coupled-physics-motion-and-impact).

1. Map loads and temperatures between meshes with conservation.
2. Couple flow and structure in both directions with preCICE.
3. Add mechanisms with Chrono, first rigid and then flexible. Send their loads to structure cases.
4. Build OpenCourant from source, run its own tests, and decide. Then add drop, crash and forming.
5. Add low-frequency magnetics with Elmer and radio frequency with Palace.
6. Add acoustics, batteries, welding and additive manufacture.
7. Add multiphase flow, particles and combustion.
8. Exchange system models through FMI.

Each step is its own series with its own level, and can ship alone. Exit with every row of this phase at level 2, or bridged with a recorded reason. The coupled cases of the pump and enclosure pass. Order the steps by what the pilot customers need, and leave out steps without a customer.
