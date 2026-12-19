# Requirements and evidence map

[Master specification](../../ParaView-Alternative-Master-Spec.md) · [Phase plan](../../plans/README.md) · [Benchmark budgets](benchmarks.md) · [Phase 03 status](../product/phase-03-status.md)

Every item is planned. When implementation lands, record the code path, test/fixture, evidence link and supported version or limitation for its ID. Use the master’s priorities, including mixed-tier requirements, and close them separately as each tier ships. Phase numbers show where to complete the principal implementation or acceptance work.

## Requirement coverage

| Master IDs | Spec | Phases | Acceptance evidence |
| --- | --- | --- | --- |
| UX-01, UX-02, UX-03, UX-04, UX-05 | [Workspace](../design/workspace.md) and [interaction](../design/interaction.md) | 03, 05, 07 | B02, B06, B09–B10 for catalog, revisions, accessibility and user workflows |
| DAT-01 | [Data model](../data/model.md) | 02, 09, 11 | F-MESH, F-COMPAT, F-DOMAINS, B12 |
| DAT-02 | [Format coverage](../data/formats.md) | 02, 04, 07, 09, 11 | Per-variant support and preservation, F-FOAM, F-FEA, F-COMPAT |
| DAT-03, DAT-04 | [Selective ingest](../data/ingest.md) | 04, 08 | B01–B04, source generation and memory tests |
| SCI-01, SCI-02 | [Numerics](../science/numerics.md) and [operators](../science/operators.md) | 02, 05, 07, 09, 11 | B12 and B14, predeclared method reports and independent reference comparisons |
| VIS-01, VIS-02 | [Viewport](../visualization/viewport.md) | 03, 05, 07, 09, 10 | B07 and B11, exact pick mapping and fallback |
| VIS-03, VIS-04 | [Analysis views](../visualization/analysis.md) | 03, 05, 09 | B05, B06, B14, linked-selection and time mapping |
| RUN-01, RUN-02 | [Graph](../runtime/graph.md) | 02, 05 | B03, B05–B06, invalidation and exact reuse |
| RUN-03, RUN-04, RUN-05 | [Jobs](../runtime/jobs.md) | 02, 04, 07 | B03, B09 and B11, resource leases, fairness and fault evidence |
| PROJ-01, MIG-01 | [Projects](../projects/persistence.md) | 03, 06, 07, 09, 11 | B11 and B14, relink, round trips, recovery and migration report |
| API-01, EXP-01, EXP-02 | [Automation and export](../projects/automation-and-export.md) | 03, 06, 07, 09, 11 | B09 and B14, exact CLI/SDK/GUI agreement and output validation |
| SEC-01, SEC-02 | [Threat model](../security/threat-model.md) | 02, 04, 07, 08, 09 | Offline/permission results, bounded parsing, dependency and isolation evidence |
| REL-01, REL-02, REL-03 | [Release](../delivery/release.md) and [CI](../delivery/ci.md) | 00, 02, 07, 09, 11 | B00, B07, B11, installation/update/rollback plus artifact evidence |
| DOC-01 | [Support](../support/docs-and-support.md) | 07, 09, 11 | Published limits, procedure review and B10 |
| HPC-01, OPS-01, LIVE-01 | [Compute](../platform/compute.md) | 08, 11 | B08 and lifecycle/security plus in-situ replay |
| API-02, AI-01 | [Extensions](../platform/extensions.md) | 09, 11 | ABI/provenance, permission enforcement and offline manual workflow |
| HPC-02 | [Cluster](../platform/compute.md) | 10, 11 | B13, MPI/scheduler deployment and independent reference |

## Complaint-to-benchmark coverage

| Evidence IDs | Product response | Gates | Phases |
| --- | --- | --- | --- |
| C01, C02 | Paged catalog, virtualized browse and selective reads | B01, B02 | 03, 04 |
| C03, C04 | Budgets, spill and selective HDF reads | B01, B03, B11 | 04, 07 |
| C05 | Scoped OpenFOAM reads with topology reuse | B04 | 04 |
| C06, C07 | Shared temporal execution and responsive seek | B05, B06 | 05 |
| C08 | Rendering capability probing, device loss and fallback | B07, B11 | 05, 07 |
| C09, C13 | Reconnect, locality and scalable control | B08, B13 | 08, 10 |
| C10 | Observable cancel with isolation | B09 | 04, 07 |
| C11 | Preview/commit UX and actionable disabled states | B10 | 03, 07 |
| C12 | Transactional projects and verified relinking | B11 | 06, 07 |
| C14 | Documented scientific semantics and verified results | B12 | 05, 07 |

## Benchmark ownership

| Benchmark IDs | Primary implementation gate | Release sign-off |
| --- | --- | --- |
| B00 | 07 | P0 |
| B01, B02, B03, B04 | 03–04 | P0 |
| B05, B07 | 05 | P0 |
| B06 | 05 interaction, 06 exact frame export | P0 |
| B08 | 08 | P1 |
| B09 | 03–04 local jobs, 06 export | P0 |
| B10 | 07 | P0 |
| B11 | 06–07 | P0 |
| B12 | 02–05 | P0 |
| B13 | 10–11 | P2 |
| B14 | 06 | P0 |
