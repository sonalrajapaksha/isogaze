# Phase 01 — Evidence and prototypes

Requires Phase 00. Use [discovery](../docs/product/discovery.md), [design](../docs/design/workspace.md) and [ADR 0001](../docs/architecture/decisions/0001-rust-core-and-isolated-adapters.md).

See the [local evidence log](../docs/product/phase-01-evidence.md) for current work and the machine used for early experiments.

1. Recruit 10–15 engineers and researchers, collect consented workflow/format evidence, and identify pilot participants and usable fixtures.
2. Reproduce C01/C02/C05/C06 against a pinned current stable baseline with tuned settings and independently trace decode, I/O, catalog and UI. Establish exact reference hardware and fixture manifests.
3. Keep throwaway Rust spikes external to the product tree or land a pinned root workspace before retaining Rust files. Prototype with real VTK data, virtualized catalog, typed mesh, responsive render, memory cap and cancellation. Compare UI candidates with docking, keyboard/screen-reader and render tests on all P0 OS families. Compare a native and isolated compatibility path on matched outputs.
4. Decide framework, starting variant matrix, isolated adapter strategy, pilot data rights and provisional distribution constraints.

Exit with measured improvement on a real pain, consenting pilots, validated parse/render, explicit limitations and accepted architecture decisions. If evidence invalidates the wedge, revise it for approval before full implementation. Discard throwaway spikes independently of retained evidence.


## Local scope and deferred validation

The current work is scoped to the available macOS workstation and separately identified container checks. Pilot discovery is deferred at the user's direction. Native Linux and Windows desktop validation remains pending because those systems are unavailable locally. The local synthetic benchmark can support the choice of an implementation direction. It cannot establish adoption, a customer-workflow speedup, or cross-platform release readiness.

Retain pilot discovery, production-scale and reference-machine measurements, native platform validation and final architecture approval as open items. Record the results against the [engineering closeout](../docs/product/phase-01-closeout.md) before making any release or comparative claim.
