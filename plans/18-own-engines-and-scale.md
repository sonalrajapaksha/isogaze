# Phase 18 — Own engines and scale

Requires Phases 14 and 15 for reference answers, and Phase 11 for remote machines. Use the [architecture](../docs/product/full-platform/architecture.md#isogaze-engines).

1. Prototype one elastic solve on graphics cards from Apple and NVIDIA. Decide on precision and on the back end. Record it in an ADR.
2. Build the implicit solid engine: elastic, then large strain and plasticity, then contact. Compare each step with Phase 14 at equal error.
3. Measure SU2 and OpenFOAM on graphics cards. Write a flow engine only if they miss the target.
4. Run engines on many cores and on customer clusters through their schedulers. Continue after a lost node.
5. View and filter results that do not fit on one computer, and results of a running solve.
6. Build the explicit engine only if Phase 17 shows the need.

Exit with B24 for solids, B25 for size, and matching answers on processors and graphics cards within tolerance. Stop an own engine if its prototype is less than 3 times faster than the open engine at equal error.
