# Product scope and end-to-end acceptance

[Master §§0–3, 14–16](../../ParaView-Alternative-Master-Spec.md)

Isogaze helps simulation analysts inspect large results, run reproducible analyses and export trustworthy evidence. It supports existing solver outputs and preserves source data. Core analysis operates offline with AI disabled. Isogaze’s first release focuses on post-processing rather than solver or CAD authoring workflows.

| Release | Users and outcome | Completion condition |
| --- | --- | --- |
| Developer preview | Early CFD pilots can open OpenFOAM-derived VTK XML and complete a small real analysis. | Phase 03 succeeds using real data, with exact outputs and a visible preview quality label. |
| P0 Workstation 1.0 | CFD and FEA users can inspect, analyze and export supported cases locally. | P0 requirements and designated benchmarks pass on supported platforms. |
| P1 Professional | Teams gain production remote workflows, broader format and operator coverage, publication and extensibility. | P1 matrix backed by compatibility, security, reliability and WAN evidence. |
| P2 Scientific Platform | HPC and cross-domain users gain distributed, live and specialized workflows. | P2 matrix backed by numerical, scaling and deployment evidence. A broad replacement claim needs its own migration audit. |

## User acceptance journeys

| Journey | Pass condition | Phase |
| --- | --- | --- |
| CFD transient review | Select one OpenFOAM region, subset of times and pressure/velocity. View labeled preview, create exact section and pressure coloring, probe history and integrate the section. Open the saved project and verify figure, CSV, units and provenance. | 07 |
| FEA load case review | Import a supported VTK and Exodus case. Inspect point/cell fields, overlay original and deformed geometry, threshold a supported stress quantity, compare cases with documented correspondence and export. | 07 |
| Large assembly | Index 160k blocks, search and isolate a subtree without decoding unrelated payload. Cancel a derived-field task, retain last committed result and continue exploring. | 05, after catalog/cancel checks in 04 |
| Time series beyond RAM | Preview playback, compute two reductions and a probe in one legal pass, verify against separate runs and export all requested exact samples. | 06, after fusion checks in 05 |
| Project portability | Move project and inputs. Relink verified sources, recover views and graph, and surface unresolved or changed sources with repair actions. | 06 |
| Remote extraction | Launch worker through SSH, disconnect mid-job, reattach or recover from checkpoint, then download only the chosen extract. Compare output and commit count with uninterrupted run. | 08 |
| Distributed reference parity | Execute a partitioned batch pipeline at multiple rank counts. Verify boundaries, IDs, ownership, and agreed numerical tolerances against the serial run. | 10 |

P0 has no desktop account prerequisite. P1 identity applies to the remote and enterprise workflows defined by the master. Commercial terms and support commitments have their own [discovery gate](discovery.md).
