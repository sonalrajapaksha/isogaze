# Isogaze implementation plan

Work through the dependency order. Each phase contains bounded changes suitable for review. A phase exits once its evidence is attached to the relevant work items and it leaves a runnable, reviewable repository. Use the [traceability map](../docs/quality/traceability.md) to check the release gates and the [decision register](../docs/architecture/decisions/README.md) to resolve open choices.

| Phase | Delivery | Depends on | Stop point |
| --- | --- | --- | --- |
| [00](00-foundation.md) | Specification and CI foundation | — | Requirements mapped and PR checks pass |
| [01](01-discovery.md) | Pilot evidence and architecture prototypes | 00 | Accept, narrow or revisit the initial workflow using evidence |
| [02](02-core.md) | Canonical data and headless execution | 01 | Real VTK input produces validated headless outputs |
| [03](03-preview.md) | Desktop vertical slice | 02 | Developer preview |
| [04](04-ingest.md) | Workstation-scale ingest and resources | 03 | Selected cases larger than memory, with bounded operation |
| [05](05-agent-interface.md) | Agent interface and pipeline engine | 04 | An MCP agent drives the headless engine within a granted scope |
| [06](06-solvers-and-verification.md) | Solver connectors and verification | 05 | Local OpenFOAM and CalculiX runs with verification reports |
| [07](07-meshing-and-cases.md) | Meshing and case setup | 06 | STEP → mesh → case → solve → verify in one project |
| [08](08-design-loop-and-review.md) | Agent design loop and engineer review | 07 | Agent-driven, engineer-approved, reproducible design loop |
| [09](09-workstation.md) | Pilot and Workstation 1.0 | 08 | P0 Workstation 1.0 |
| [10](10-geometry.md) | Geometry bridge and parametric CAD | 09 | Agent loop from a parametric model with stable boundary conditions |
| [11](11-professional.md) | Customer-controlled clusters, more solvers, extensions | 10 | P1 Professional |
| [12](12-engine-foundation.md) | Engine and evidence foundation (proposed) | 08, ADR 0009 | Ten capabilities verified and a forecast for the rest |
| [13](13-geometry-and-meshing.md) | Geometry and meshing (proposed) | 10, 12 | Real CAD files and assemblies mesh without repair |
| [14](14-structures.md) | Structures (proposed) | 13 | Daily work of a structural analyst, checked by two engines |
| [15](15-fluids-and-heat.md) | Fluids and heat (proposed) | 13 | Daily work of a flow analyst, validated with experiments |
| [16](16-results-beyond-paraview.md) | Results beyond ParaView (proposed) | 12 | Recorded ParaView tasks done faster in Isogaze |
| [17](17-coupled-physics.md) | Coupled physics, motion, impact and electromagnetics (proposed) | 14, 15 | Each remaining physics row verified or bridged |
| [18](18-own-engines-and-scale.md) | Own engines and scale (proposed) | 11, 14, 15 | Measured speed at equal error, and models beyond one computer |
| [19](19-design-search.md) | Design search and uncertainty (proposed) | 14, 15 | Verified best designs with honest ranges |
| [20](20-design-to-manufacture.md) | Drawings, manufacture and release (proposed) | 13, 14 | A part made from the released files and tested |
| [21](21-assurance-and-ecosystem.md) | Assurance and ecosystem (proposed) | 17–20 | All ten leads measured by outsiders and published |

Phases 00–04 were planned for the earlier post-processing direction and are complete as recorded. [ADR 0002](../docs/architecture/decisions/0002-local-agentic-simulation-platform.md) replaced Phases 05–11. Distributed execution, in-situ coupling and domain packs are in the [Phase 11 backlog](11-professional.md#backlog).

Within a phase run independent pull requests in parallel when contracts are stable. For example, in Phase 06 the OpenFOAM and CalculiX connectors and the verification check families can progress against the same connector contract and fixtures. Integrate against real workflows at each exit.

Planning ranges are estimates pending team and pilot evidence: Phases 05–08 roughly 6–9 months for a small experienced team, Phase 09 a further 2–3 months including the pilot, and Phases 10–11 multi-quarter work.

The [pull request sequence](work-packages.md) breaks each phase into mergeable changes with dependencies and verification evidence.

## Change and completion rules

Before each phase, record its entrance dependencies and any open decisions affecting that phase. If work is split or reordered, update dependency edges, requirement and benchmark coverage, and the end-to-end exit. Maintain historical result evidence for approved changes. A proposed scope reduction needs product approval and an update to the master, support matrix and gates.

Workstation 1.0 completes the initial commercial product. P1 completes the roadmap. P2 items enter a phase only through a decision record. Phases 12–21 are proposed in [ADR 0009](../docs/architecture/decisions/0009-full-engineering-platform.md). They follow the [full platform plan](../docs/product/full-platform/README.md) and have no calendar until Phase 12 measures the rate of work.
