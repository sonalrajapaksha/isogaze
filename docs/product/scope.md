# Product scope and end-to-end acceptance

[Master §§0–2](../../Master-Spec.md) · [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md)

Isogaze lets engineers and agents run the simulation pipeline (geometry, meshing, case setup, solving, verification and review) on hardware the customer controls. It drives existing open solvers, attaches a verification report to every result and keeps every agent action within a scope the engineer grants. Manual use through the workbench, CLI and Python stays complete with agents disabled.

| Release | Users and outcome | Completion condition |
| --- | --- | --- |
| Developer preview (done) | Early CFD users open OpenFOAM-derived VTK and complete a small analysis. | Phase 03 evidence. |
| P0 Workstation 1.0 | CFD and linear FEA engineers run an agent-assisted design loop locally and approve verified results. | P0 requirements and designated benchmarks pass on supported platforms after the Phase 09 pilot. |
| P1 Professional | Teams add parametric CAD, customer-controlled clusters, more solvers and extensions. | P1 matrices backed by conformance, security, reliability and remote evidence. |
| P2 Platform | Distributed, in-situ and domain workflows on customer demand. | A decision record per item, then its own evidence. |
| P3 Full platform (proposed) | Mechanical engineers take a product from requirement to manufacture with verified results in every field. | The [full platform plan](full-platform/README.md), after ADR 0009 is accepted. |

## User acceptance journeys

| Journey | Pass condition | Phase |
| --- | --- | --- |
| Agent inspects existing results | An MCP agent opens a large OpenFOAM result within its scope, slices, probes and exports. Values match the CLI. An out-of-scope path is refused and journaled. | 05 |
| Verified local solve | Run a P0 CFD template with OpenFOAM and a P0 FEA template with CalculiX locally. Each result carries a verification report. A seeded defect is flagged. Cancel mid-solve keeps the prior result. | 06 |
| Geometry to verified result | From a STEP file, mesh with recorded quality, set up from a template, solve and verify in one project. Change a parameter and rerun only the affected stages. | 07 |
| Agent design loop | An agent proposes parameter changes toward a stated objective. The engineer reviews each proposal and its verification report in the workbench and approves the final design. | 08 |
| Reproduction | Move the project to a second machine and reproduce the approved run from the CLI within declared tolerance. | 08 |
| Pilot loop | Pilot engineers complete the design loop on their own problems and hardware. | 09 |
| Parametric CAD loop | An agent drives a build123d model through ten design changes with boundary conditions kept on named regions. | 10 |
| Customer cluster | Send a large solve to a customer-controlled machine, disconnect, reconnect and review results locally without moving full fields. | 11 |

P0 has no account prerequisite and sends no data off the machine. Commercial terms and support commitments have their own [discovery gate](discovery.md).
