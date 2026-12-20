# Isogaze specification

The [master specification](../ParaView-Alternative-Master-Spec.md) defines product scope. The folder structure below expands it into implementation contracts and acceptance criteria. The [build plan](../plans/README.md) assigns delivery phases. The [traceability map](quality/traceability.md) shows the owner and gate for each requirement. Resolve contradictions in the master and affected detail specs together before relying on either interpretation.

| Area | Specification |
| --- | --- |
| Product | [Release scope and workflows](product/scope.md), [Discovery and commercial validation](product/discovery.md), [Phase 02 implementation status](product/phase-02-status.md), [Phase 03 implementation status](product/phase-03-status.md) |
| Design | [Workspace and screen specifications](design/workspace.md), [layout and workflow wireframes](design/layouts.md), [Interaction and accessibility](design/interaction.md) |
| Architecture | [System boundaries and contracts](architecture/system.md), [Decision register](architecture/decisions/README.md) |
| Data | [Canonical model](data/model.md), [Format compatibility](data/formats.md), [Indexing and storage](data/ingest.md), [Phase 02 fixtures](data/phase-02-fixtures.md), [Phase 02 time series](data/phase-02-time-series.md), [Phase 04 multiblock](data/phase-04-multiblock.md), [Phase 04 selective PVD](data/phase-04-selective-pvd.md), [Phase 04 VTK adapter](data/phase-04-vtk-adapter.md) |
| Science | [Numerical contract](science/numerics.md), [Operator specifications](science/operators.md) |
| Visualization | [3D viewport](visualization/viewport.md), [Charts, time and comparison](visualization/analysis.md) |
| Runtime | [Graph and demand planning](runtime/graph.md), [Resources and job lifecycle](runtime/jobs.md), [Phase 04 resource evidence](runtime/phase-04-resource-evidence.md) |
| Projects and outputs | [Persistence and migration](projects/persistence.md), [CLI, Python and exports](projects/automation-and-export.md) |
| Platform | [Remote, live and cluster execution](platform/compute.md), [Plugins, collaboration, AI and domain coverage](platform/extensions.md) |
| Security | [Threat model and data governance](security/threat-model.md) |
| Quality | [Fixture and validation plan](quality/validation.md), [Benchmark gates](quality/benchmarks.md), [Traceability](quality/traceability.md) |
| Delivery and support | [CI](delivery/ci.md), [Developer preview packaging](delivery/developer-preview.md), [Release and operations](delivery/release.md), [User documentation and support](support/docs-and-support.md) |

New specs describe required behavior and planned evidence. Track fixture status, supported variants and performance results as the implementation lands. Preserve explicit unsupported cases and make scope changes visible through the decision register and release sign-off.
