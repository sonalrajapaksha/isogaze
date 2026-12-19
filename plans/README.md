# Isogaze implementation plan

Work through the dependency order. Each phase contains bounded changes suitable for review. A phase exits once its evidence is attached to the relevant work items and it leaves a runnable, reviewable repository. Use the [traceability map](../docs/quality/traceability.md) to check the release gates and the [decision register](../docs/architecture/decisions/README.md) to resolve open choices.

| Phase | Delivery | Depends on | Stop point |
| --- | --- | --- | --- |
| [00](00-foundation.md) | Specification and CI foundation | — | Requirements mapped and PR checks pass |
| [01](01-discovery.md) | Pilot evidence and architecture prototypes | 00 | Accept, narrow or revisit the initial workflow using evidence |
| [02](02-core.md) | Canonical data and headless execution | 01 | Real VTK input produces validated headless outputs |
| [03](03-preview.md) | Desktop vertical slice | 02 | Developer preview |
| [04](04-ingest.md) | Workstation-scale ingest and resources | 03 | Selected cases larger than memory, with bounded operation |
| [05](05-analysis.md) | Scientific methods, time, charts and viewport | 04 | Validated analytical journeys |
| [06](06-projects.md) | Durable projects, automation and exact output | 05 | Portable and reproducible workflows |
| [07](07-workstation.md) | Cross-platform hardening and release | 05, 06 | P0 Workstation 1.0 |
| [08](08-remote.md) | Remote and live execution | 07 | Production remote capability |
| [09](09-professional.md) | Professional analysis, extensions and review | 08 | P1 Professional |
| [10](10-distributed.md) | Distributed scheduling, compute and rendering | 09 | Validated multi-rank execution |
| [11](11-platform.md) | In-situ, scientific domains and full-platform validation | 10 | P2 Scientific Platform |

Within a phase run independent pull requests in parallel when contracts are stable. For example, Phase 03 desktop catalog interaction and renderer work can progress against the same fixture and model; Phase 07 installers and pilot documentation can advance alongside numerical sign-off. Integrate against real workflows at each exit.

The master’s estimates combine 01 into discovery (2–6 weeks), 02–03 into preview (roughly 2–4 months after discovery), 04–07 into Workstation (another 6–12+ months for a small experienced team), 08–09 into multi-quarter work and 10–11 into a multi-year platform ambition. These are master-spec planning ranges, pending team and pilot evidence.

The [pull request sequence](work-packages.md) breaks each phase into mergeable changes with dependencies and verification evidence.

## Change and completion rules

Before each phase, record its entrance dependencies and any open decisions affecting that phase. If work is split or reordered, update dependency edges, requirement and benchmark coverage, and the end-to-end exit. Maintain historical result evidence for approved changes. A proposed scope reduction needs product approval and an update to the master, support matrix and gates.

Workstation 1.0 completes the initial commercial product. The full roadmap ends only after P1 and P2 complete within their published support limits. Broader migration/parity claims require an independent capability audit using representative user pipelines.
