# Requirements and evidence map

[Master specification](../../Master-Spec.md) · [Phase plan](../../plans/README.md) · [Benchmark budgets](benchmarks.md) · [Phase 04 closeout](../product/phase-04-status.md)

Every item is planned unless a phase status records evidence for it. When implementation lands, record the code path, test or fixture, evidence link and supported version or limitation for its ID. Close mixed-tier requirements separately as each tier ships. Phase numbers show where the principal implementation or acceptance work happens. Phases 02–04 evidence predates [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md) and still counts for the retained IDs it covers.

## Requirement coverage

| Master IDs | Spec | Phases | Acceptance evidence |
| --- | --- | --- | --- |
| UX-01, UX-02, UX-03, UX-04, UX-05 | [Workspace](../design/workspace.md) and [interaction](../design/interaction.md) | 03, 08, 09 | B02, B06, B09–B10 for catalog, review panels, accessibility and pilot workflows |
| DAT-01 | [Data model](../data/model.md) | 02, 06 | F-MESH, solver result fixtures, B12 |
| DAT-02 | [Format coverage](../data/formats.md) | 02, 04, 06, 09 | Per-variant support and preservation, F-FOAM, F-FEA, CalculiX result fixtures |
| DAT-03, DAT-04 | [Selective ingest](../data/ingest.md) | 04, 11 | B01–B04, source generation and memory tests |
| SCI-01, SCI-02 | [Numerics](../science/numerics.md) and [operators](../science/operators.md) | 02, 06, 09 | B12 and B14, predeclared method reports and independent reference comparisons |
| VIS-01, VIS-02 | [Viewport](../visualization/viewport.md) | 03, 08, 09 | B07, exact pick mapping and fallback |
| VIS-03, VIS-04 | [Analysis views](../visualization/analysis.md) | 03, 08 | B05, B06, B14, convergence plots and iteration comparison |
| RUN-01 | [Graph](../runtime/graph.md) | 02, 05, 07 | Stage planning, invalidation and reuse, B15 |
| RUN-02 | [Graph](../runtime/graph.md) | 11 | B05 |
| RUN-03, RUN-04, RUN-05 | [Jobs](../runtime/jobs.md) | 02, 04, 06, 09 | B03, B09 and B11, external process budgets and cancellation |
| PROJ-01 | [Projects](../projects/persistence.md) | 03, 08, 09 | B11 and B14, relink, recovery and reproduction |
| API-01, EXP-01, EXP-02 | [Automation and export](../projects/automation-and-export.md) | 03, 05, 08, 11 | B09 and B14, CLI, Python, GUI and agent agreement |
| API-02 | [Extensions](../platform/extensions.md) | 11 | Extension conformance and permission enforcement |
| AGT-01, AGT-02, AGT-03 | [Agent interface](../agent/interface.md) | 05, 08 | B09 through MCP, B17, CLI parity, agent-off workflows |
| VER-01, VER-02 | [Verification](../science/verification.md) | 06 | B16, reports on every solver result |
| VER-03 | [Verification](../science/verification.md) | 11 | Sensitivity study reports on reference families |
| SOL-01, MESH-01, CASE-01 | [Connectors](../pipeline/connectors.md) | 06, 07 | Pinned-version conformance, B09, B15 |
| SOL-02 | [Connectors](../pipeline/connectors.md) | 11 | Connector conformance suite and support matrices |
| GEO-01, GEO-02 | [Connectors](../pipeline/connectors.md) | 10 | Region stability across design changes, geometry support matrix |
| SEC-01, SEC-02 | [Threat model](../security/threat-model.md) | 02, 04, 05, 09, 11 | Bounded parsing, isolation, agent scope evidence, B17 |
| REL-01, REL-02, REL-03 | [Release](../delivery/release.md) and [CI](../delivery/ci.md) | 00, 02, 09 | B00, B07, B11, installation, update, rollback and artifact evidence |
| DOC-01 | [Support](../support/docs-and-support.md) | 09 | Published limits, worked loops and B10 |
| HPC-01, OPS-01 | [Compute](../platform/compute.md) | 11 | B08 and lifecycle and security evidence |
| HPC-02 | [Compute](../platform/compute.md) | 11 | Backlog; B13 when scheduled |

## Benchmark ownership

| Benchmark IDs | Primary implementation gate | Release sign-off |
| --- | --- | --- |
| B00 | 09 | P0 |
| B01, B02, B03, B04 | 03–04 | P0 |
| B05 | 11 | P1 |
| B06, B07 | 08 | P0 |
| B08 | 11 | P1 |
| B09 | 04 local jobs, 05 agent tools, 06 solver processes | P0 |
| B10 | 09 | P0 |
| B11 | 08–09 | P0 |
| B12 | 02–06 | P0 |
| B13 | Backlog | P2 |
| B14 | 08 | P0 |
| B15 | 07 | P0 |
| B16 | 06 | P0 |
| B17 | 05, 08 | P0 |

The [archived complaint-to-benchmark map](../archive/paraview-alternative-master-spec.md) records how B01–B14 were first derived from ParaView user reports.
