# Phase 04 — Workstation-scale ingest and resources

Requires Phase 03. Use [ingest](../docs/data/ingest.md), [format matrix](../docs/data/formats.md) and [resource controls](../docs/runtime/jobs.md).

1. Land selective metadata/payload readers, generation-aware catalog and reusable topology. Priority PRs cover reconstructed/decomposed OpenFOAM, scalable VTK collections, VTKHDF and common Exodus compatibility.
2. Add admission, memory and disk budgets, chunk projection, bounded caching and backpressure. Introduce isolated adapter supervisor and explicit unsupported status.
3. Run large-block and decomposed cases, resource refusal and supervised cancellation. Verify source visit/byte counters and cache isolation. Add disposable analysis conversion cache where it preserves semantics.
4. Complete the remaining P0 compatibility pilot paths and publish fixture coverage; carry missing variants to the Phase 09 entry gate.

Exit with B01–B04 and B09 evidence for implemented paths, including large hierarchical selection/cancel and a selected request over RAM-scale data. Preserve original inputs and invalidate disposable cache versions during rollback.

See the [Phase 04 closeout](../docs/product/phase-04-status.md) for implementation and benchmark evidence.
