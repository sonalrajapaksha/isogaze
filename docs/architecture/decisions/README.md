# Architecture decisions and owner inputs

| Record | Status | Gate |
| --- | --- | --- |
| [ADR 0001 — Rust core and isolated adapters](0001-rust-core-and-isolated-adapters.md) | Proposed in the master, pending prototype evidence | Phase 01 |

| Open decision | Evidence needed | Required by |
| --- | --- | --- |
| Native UI framework and render integration | Working docking, multi-window, screen-reader semantics, GPU compatibility and packaging on all P0 OS families. [Local egui desktop report](../../product/phase-01-desktop.md) recorded. Reproduction artifacts remain on the original Mac. Framework selection remains open. | 01 |
| P0 format variants and scientific method choices | Pilot producer versions, legally usable fixtures, predeclared operator semantics and copy/budget tests | 01 for preview; 07 for full P0 |
| Exact reference machines and drivers | Named hardware, operating systems, storage and baseline versions | 01 |
| Distribution license, adapter redistribution and support model | Dependency inventory, legal review and pilot evidence | 01 for redistribution during preview; 07 for release |
| Release signing/update provider, data retention and hosting | OS requirements, account ownership, recovery exercises and rollout plan | 07 |
| P1 identity provider, plugin ABI and remote transport | Interoperability, threat model and upgrade/rollback proof | 08–09 |
| P2 supported scheduler, integration versions and domain priorities | Design partners, hardware, corpus and published support matrix | 10–11 |

Record the decision, considered alternatives, evidence, scope, consequences and migration path. Get product approval for scope or target changes. For decisions with release implications, link the change to the lifecycle gate and affected requirement IDs.
