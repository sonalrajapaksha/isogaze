# Architecture decisions and owner inputs

| Record | Status | Gate |
| --- | --- | --- |
| [ADR 0001 — Rust core and isolated adapters](0001-rust-core-and-isolated-adapters.md) | Proposed in the master, supported by Phase 04 supervisor evidence | Phase 01 |
| [ADR 0002 — Local agentic simulation platform](0002-local-agentic-simulation-platform.md) | Accepted 21 December 2026; revisit after the Phase 09 pilot | Phase 05 |

| Open decision | Evidence needed | Required by |
| --- | --- | --- |
| JSON and JSON Schema libraries for agent tools | Dependency review, schema generation from Rust types, error quality. The CLI formats JSON by hand today. | 05 |
| MCP implementation: an SDK crate or an in-tree stdio server | Protocol version coverage, maintenance, dependency weight, conformance with a reference client | 05 |
| Agent scope storage and approval UX | Threat model review, journal format, workbench and CLI flows | 05 |
| Pinned OpenFOAM, CalculiX and gmsh versions and distribution | Licenses (GPL tools stay separate processes, not linked), install paths on each OS, conformance results | 06 |
| P0 problem classes and templates | Pilot demand, available reference cases, verification coverage | 06 |
| Native UI framework and render integration | Docking, multi-window, screen-reader semantics, GPU compatibility and packaging on all P0 OS families. [Local egui desktop report](../../product/phase-01-desktop.md) recorded. Framework selection remains open. | 08 |
| Exact reference machines and drivers | Named hardware, operating systems, storage and solver versions | 09 |
| Distribution license, external tool redistribution and support model | Dependency inventory, legal review and pilot evidence | 09 |
| Release signing and update provider | OS requirements, account ownership, recovery exercises and rollout plan | 09 |
| Geometry stack | OpenCascade binding approach, build123d supervision, STEP coverage | 10 |
| Remote transport and identity for customer-controlled workers | Interoperability, threat model and upgrade and rollback proof | 11 |

Record the decision, considered alternatives, evidence, scope, consequences and migration path. Get product approval for scope or target changes. For decisions with release implications, link the change to the lifecycle gate and affected requirement IDs.
