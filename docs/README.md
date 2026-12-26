# Isogaze specification

The [master specification](../Master-Spec.md) defines product scope. [ADR 0002](architecture/decisions/0002-local-agentic-simulation-platform.md) records the pivot to a local agentic simulation platform. The folder structure below expands the master into implementation contracts and acceptance criteria. The [build plan](../plans/README.md) assigns delivery phases. The [traceability map](quality/traceability.md) shows the owner and gate for each requirement. Resolve contradictions in the master and affected detail specs together before relying on either interpretation.

Detail specs written before the pivot cite sections of the [archived ParaView-alternative master](archive/paraview-alternative-master-spec.md). Retained requirements keep their full text there. Where a detail spec and the current master disagree, the current master wins.

| Area | Specification |
| --- | --- |
| Product | [Release scope and workflows](product/scope.md), [Discovery and commercial validation](product/discovery.md), [Phase 02 implementation status](product/phase-02-status.md), [Phase 03 implementation status](product/phase-03-status.md), [Phase 04 closeout](product/phase-04-status.md), [Phase 07 status](product/phase-07-status.md), [Phase 08 status](product/phase-08-status.md) |
| Full platform | [Plan](product/full-platform/README.md), [Capability matrix](product/full-platform/capability-matrix.md), [Leads](product/full-platform/leads.md), [Architecture](product/full-platform/architecture.md), [Physics build-out](product/full-platform/physics.md), [Evidence](product/full-platform/evidence.md) |
| Agent | [Agent tool interface and permissions](agent/interface.md), [Modelling a part](agent/modelling.md), [Design proposals](agent/proposals.md), [Design study](agent/design-study.md), [Phase 05 agent evidence](product/phase-05-status.md), [Phase 06 isolation evidence](product/phase-06-status.md) |
| Verification | [Verification checks and reports](science/verification.md) |
| Pipeline | [Solver, mesher and case setup connectors](pipeline/connectors.md), [geometry service](pipeline/geometry.md), [parametric parts and drafts](pipeline/parametric-parts.md), [named regions, contacts and fluid volumes](pipeline/regions.md), [assemblies, contact and bolts](pipeline/assemblies.md), [what happens when a nonlinear solve stops](pipeline/convergence.md) |
| Design | [Workspace and screen specifications](design/workspace.md), [layout and workflow wireframes](design/layouts.md), [Interaction and accessibility](design/interaction.md) |
| Architecture | [System boundaries and contracts](architecture/system.md), [Decision register](architecture/decisions/README.md) |
| Data | [Canonical model](data/model.md), [Format compatibility](data/formats.md), [Indexing and storage](data/ingest.md), [Phase 02 fixtures](data/phase-02-fixtures.md), [Phase 02 time series](data/phase-02-time-series.md), [Phase 04 multiblock](data/phase-04-multiblock.md), [Phase 04 selective PVD](data/phase-04-selective-pvd.md), [Phase 04 VTK adapter](data/phase-04-vtk-adapter.md) |
| Science | [Numerical contract](science/numerics.md), [Operator specifications](science/operators.md), [Cells with curved edges](science/curved-cells.md) |
| Visualization | [Engineer’s guide](visualization/guide.md), [Model studio](visualization/model-studio.md), [3D viewport](visualization/viewport.md), [Charts, time and comparison](visualization/analysis.md) |
| Runtime | [Graph and demand planning](runtime/graph.md), [Resources and job lifecycle](runtime/jobs.md), [Phase 04 resource evidence](runtime/phase-04-resource-evidence.md) |
| Projects and outputs | [Persistence](projects/persistence.md), [CLI, Python and exports](projects/automation-and-export.md) |
| Platform | [Remote and cluster execution](platform/compute.md), [Extensions and domain coverage](platform/extensions.md) |
| Security | [Threat model and data governance](security/threat-model.md) |
| Quality | [Fixture and validation plan](quality/validation.md), [Benchmark gates](quality/benchmarks.md), [Traceability](quality/traceability.md), [Geometry corpus](quality/geometry-corpus.md), [Geometry results](quality/geometry-release.md), [Phase 13 status](product/phase-13-status.md) |
| Delivery and support | [CI](delivery/ci.md), [Developer preview packaging](delivery/developer-preview.md), [Release and operations](delivery/release.md), [Third-party notices](delivery/third-party-notices.md), [Licence proposal](delivery/licence-proposal.md), [User documentation and support](support/docs-and-support.md) |

New specs describe required behavior and planned evidence. Track fixture status, supported variants and performance results as the implementation lands. Preserve explicit unsupported cases and make scope changes visible through the decision register and release sign-off.
