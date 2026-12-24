# Architecture decisions and owner inputs

| Record | Status | Gate |
| --- | --- | --- |
| [ADR 0001 — Rust core and isolated adapters](0001-rust-core-and-isolated-adapters.md) | Proposed in the master, supported by Phase 04 supervisor evidence | Phase 01 |
| [ADR 0002 — Local agentic simulation platform](0002-local-agentic-simulation-platform.md) | Accepted 21 December 2026, amended by ADR 0009; revisit after the Phase 09 pilot | Phase 05 |
| [ADR 0003 — Agent interface libraries](0003-agent-interface-libraries.md) | Accepted 21 December 2026 from prototype evidence | Phase 05 |
| [ADR 0004. Supervised process filesystem isolation](0004-supervised-process-filesystem-isolation.md) | Accepted 22 December 2026 from prototype evidence | Phase 06 |
| [ADR 0005. Solver versions and distribution](0005-solver-versions-and-distribution.md) | Accepted 22 December 2026 from Docker reference runs | Phase 06 |
| [ADR 0006. gmsh version and distribution](0006-gmsh-version-and-distribution.md) | Accepted 22 December 2026 from Docker runs on arm64 and emulated amd64 | Phase 07 |
| [ADR 0007. Drawing with the graphics card](0007-gpu-rendering.md) | Accepted 24 December 2026 from tests and measurements on an Apple M2 | ParaView parity |
| [ADR 0008. Partitioned execution](0008-partitioned-execution.md) | Accepted for the bounded stdio subset with local process parity | Phase 11 |
| [ADR 0009. Full engineering platform](0009-full-engineering-platform.md) | Accepted 24 December 2026 by the owner; amends ADR 0002 | Phase 12 |
| [ADR 0010. Elmer as the second solver route](0010-elmer-second-engine.md) | Selected in Phase 12 | B28 |
| [ADR 0011. Geometry service](0011-geometry-service.md) | Accepted 25 December 2026 from runs on arm64 | Phase 13 |

| Open decision | Evidence needed | Required by |
| --- | --- | --- |
| Agent scope storage and approval UX | Threat model review, journal format, workbench and CLI flows | 05 |
| Native UI framework and render integration | Docking, multi-window, screen-reader semantics, GPU compatibility and packaging on all P0 OS families. [Local egui desktop report](../../product/phase-01-desktop.md) recorded. Framework selection remains open. | 08 |
| Exact reference machines and drivers | Named hardware, operating systems, storage and solver versions | 09 |
| Distribution license, external tool redistribution and support model | Dependency inventory, legal review and pilot evidence | 09 |
| Release signing and update provider | OS requirements, account ownership, recovery exercises and rollout plan | 09 |
| Remote transport and identity for customer-controlled workers | Interoperability, threat model and upgrade and rollback proof | 11 |

Record the decision, considered alternatives, evidence, scope, consequences and migration path. Get product approval for scope or target changes. For decisions with release implications, link the change to the lifecycle gate and affected requirement IDs.
