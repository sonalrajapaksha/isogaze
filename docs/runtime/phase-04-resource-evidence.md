# Phase 04 resource evidence

Run `cargo test -p isogaze-core --test phase04_resources` to reproduce the resource primitive checks. These are functional tests, not benchmark results or evidence that readers enforce resource limits.

The tests cover reservation refusal and release, projection extent overflow, key-separated bounded cache eviction, cancellation of a blocked producer, and cancellation of a child process and a descendant in its process group. Detached descendants, graceful shutdown, RSS enforcement and device work are not covered. The cache's keys must include source identity, generation, schema, reader version, partition, method and precision, and callers must reserve its memory as part of their budget. The budget accounts for declared reservations, not measured process RSS, external allocations, or available disk space. All consumers must cooperate with the budget; existing readers and graph execution do not yet do so.

| Measure | Status and missing evidence |
| --- | --- |
| B01 | Pending: 1 GiB file, metadata p95, chunking and composite comparisons. |
| B02 | Pending: 900, 30k and 160k real hierarchy selection, page latency and matched indexing comparison. |
| B03 | Partial functional evidence: admission refusal and release only. Pending: real data larger than twice host RAM, resident-memory monitoring, streaming, GPU/shared-memory accounting, spill and allocation failure. |
| B04 | Pending: 72-partition OpenFOAM archive, selected fields and times, source visit/byte counters and topology reuse. |
| B09 | Partial functional evidence: one direct child is killed and reaped and a blocked producer observes cancellation. Pending: repeated acknowledgement latency, chunked reader stop time, hierarchical selection/cancel, prior output preservation under load, shared dependencies and child process trees. |

The projection function describes fixed-size physical chunks; it does not perform I/O or prove that a format supports projection. No RAM-scale data access or end-to-end performance is claimed. Adapter protocols, status reporting, sandboxing and broader reader integration remain open. No independent review was available in this worker assignment.

## 2026-12-20 flat PVD smoke run

Reproduce with `cargo run --release -p isogaze-core --example phase04_bench -- 17179869185 10`. Raw observations are in [flat-pvd-m2.csv](phase-04-evidence/flat-pvd-m2.csv). The harness generates a flat PVD collection with repeated references to one sparse, excluded 17,179,869,185-byte logical file and selects a 2,000-byte real ASCII frame. It measures manifest scan, admission and full selected frame decode together, checks time, point count and one opened frame, then measures cancellation through worker join after an adapter reports readiness. Each group has 10 trials; the file is generated once per group and subsequent reads are warm or mixed cache. It exits on errors; all 40 recorded trials returned `ok`. The byte counters count reads delivered to the application, not physical disk I/O. The 128 MiB reservation is an estimate, not an RSS measurement or allocator limit.

Machine: Apple M2, 8 CPUs, 8 GiB RAM, macOS 26.2, Rust 1.96.0, APFS on local storage. Load average around the run was 2.72/3.90/3.54; other work was active, power mode and cold cache were uncontrolled. Selected fixture SHA-256: `6da9d13e2cc7bfcb15476cf3cc5f90c8c84c220bce5813ac239f1d6d2f01cf99`.

| Work | Median | Range | Scope |
| --- | ---: | ---: | --- |
| 900 flat entries | 1.515 ms | 0.539–3.819 ms | Full scan and selected-frame decode |
| 30,000 flat entries | 15.049 ms | 14.690–18.269 ms | Full scan and selected-frame decode |
| 160,000 flat entries | 78.779 ms | 75.991–97.666 ms | Full scan and selected-frame decode |
| Direct adapter cancel to join | 7.988 ms | 4.087–8.393 ms | Cooperative supervisor polling and process-group kill |

These smoke observations do not pass B01–B04 or B09. They do not measure indexed hierarchy or page expansion, actual decoding of RAM-scale data, peak RSS, physical I/O, a real OpenFOAM archive, interactive cancellation acknowledgement, native chunk cancellation or output preservation. The sparse file is excluded and is not decoded. The numbers do not compare implementations; the limiting cost was not profiled. Process groups terminate descendants that remain in the group, not descendants that detach; non-Unix platforms explicitly report unsupported supervision.
