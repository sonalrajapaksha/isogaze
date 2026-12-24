# ADR 0002 — Local agentic simulation platform

Status: Accepted on 21 December 2026. Amended by [ADR 0009](0009-full-engineering-platform.md) on 24 December 2026, which widens the scope after Workstation 1.0 and allows Isogaze solvers. Supersedes the product direction of the [archived ParaView-alternative master](../../archive/paraview-alternative-master-spec.md). [ADR 0001](0001-rust-core-and-isolated-adapters.md) still applies.

## Context

Phases 00–04 built a Rust core for large CFD and FEA results. The core has selective VTK, OpenFOAM, VTKHDF and Exodus reads, a typed graph with revision and cancellation handling, admission budgets, supervised adapter processes, provenance and a desktop workbench. That core was planned as the first step of a ParaView replacement.

Agentic engineering products launched or were funded in 2026. SimScale ships an agent that sets up, meshes, solves and reports cloud simulations from a prompt. Vertical raised a seed round for agents that iterate designs through existing simulation tools. Leo AI ships design and simulation agents. These products run in a vendor cloud or publish no accuracy or validation evidence.

The owner's goal is an engineering platform where agents design, simulate, verify and present results across the full pipeline.

## Decision

Isogaze becomes a local agentic simulation platform. It runs geometry, meshing, case setup, solving, verification and review on the customer's own workstation or cluster, through existing open solvers. Every result an agent produces carries a verification report and a provenance record that an engineer approves.

- Wrap OpenFOAM, CalculiX, Code_Aster and gmsh as supervised external tools under the ADR 0001 adapter contract. Do not write solvers or a geometry kernel.
- Expose the headless engine as a typed tool interface for agents, served over the Model Context Protocol (MCP). The GUI, CLI and agent submit the same validated commands.
- Treat verification as a product subsystem with predeclared checks and verdicts, not a report formatted after the run.
- Keep the desktop app as the place an engineer reviews agent work, inspects evidence and approves it.
- Run locally first. Remote and cluster execution target hardware the customer controls.

## What stays

The data model, selective readers, catalog, graph, recipes, execution, admission and resource budgets, adapter supervision, operators, project and publication code, the desktop workbench, the numerical contract and the benchmark method. Phases 00–04 evidence remains the record of what was built.

## What changes

| Area | Before | After |
| --- | --- | --- |
| Product | Post-processor that replaces ParaView | Local platform that runs and verifies the simulation pipeline |
| AI | Optional assistant in P1 | Agent interface in the next phase; manual use stays complete without it |
| Solvers and CAD | Out of scope | Wrapped external tools; parametric code-CAD after the solver loop |
| Migration | Limited `.pvsm` import | Retired |
| Breadth | ParaView-class format and operator parity | Formats and operators the pipeline and verification need |
| Distributed and in-situ | P2 commitment | Deferred until customers ask for it |

## Alternatives

- **Continue the ParaView replacement.** Strong engineering base, weak link to the owner's goal, and a crowded post-processing market.
- **Cloud agentic platform.** Competes directly with SimScale on its strengths: hosted compute, distribution and an installed user base.
- **Write native solvers.** Years of verification and validation per physics area before engineers would trust them. Reconsider only for a narrow GPU solver niche with user demand.

## Consequences

The master specification, traceability map, benchmarks and phase plan are rewritten. The ParaView research and complaint evidence move to the archive. Requirements on formats, operators, jobs, projects, security and release keep their IDs. Migration (MIG-01) and live streaming (LIVE-01) are retired. Agent, verification, solver, mesh, case and geometry requirements are added.

## Confirmation criteria

Revisit this decision after the Phase 09 pilot. Keep it if pilot engineers complete a design loop on their own hardware and accept the verification report as evidence. Amend it if they reject local execution or the verification method.
