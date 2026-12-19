# Phase 04 resource evidence

Run `cargo test -p isogaze-core --test phase04_resources` to reproduce the resource primitive checks. These are functional tests, not benchmark results or evidence that readers enforce resource limits.

The tests cover reservation refusal and release, projection extent overflow, key-separated bounded cache eviction, cancellation of a blocked producer and cancellation/reaping of one direct child process. Cancellation of process descendants, graceful shutdown, RSS enforcement and device work are not covered. The cache's keys must include source identity, generation, schema, reader version, partition, method and precision, and callers must reserve its memory as part of their budget. The budget accounts for declared reservations, not measured process RSS, external allocations, or available disk space. All consumers must cooperate with the budget; existing readers and graph execution do not yet do so.

| Measure | Status and missing evidence |
| --- | --- |
| B01 | Pending: 1 GiB file, metadata p95, chunking and composite comparisons. |
| B02 | Pending: 900, 30k and 160k real hierarchy selection, page latency and matched indexing comparison. |
| B03 | Partial functional evidence: admission refusal and release only. Pending: real data larger than twice host RAM, resident-memory monitoring, streaming, GPU/shared-memory accounting, spill and allocation failure. |
| B04 | Pending: 72-partition OpenFOAM archive, selected fields and times, source visit/byte counters and topology reuse. |
| B09 | Partial functional evidence: one direct child is killed and reaped and a blocked producer observes cancellation. Pending: repeated acknowledgement latency, chunked reader stop time, hierarchical selection/cancel, prior output preservation under load, shared dependencies and child process trees. |

The projection function describes fixed-size physical chunks; it does not perform I/O or prove that a format supports projection. No RAM-scale data access or end-to-end performance is claimed. Adapter protocols, status reporting, sandboxing and integration remain open. No independent review was available in this worker assignment.
