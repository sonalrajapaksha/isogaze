# ADR 0001 — Rust core and isolated adapters

Status: Proposed in master §11. Review at Phase 01.

## Context

Isogaze needs a nonblocking native client, a bounded runtime and validated scientific breadth. Proven libraries may cover cells, encodings or operators unavailable in initial Rust kernels. Native dependencies also bring crash, allocation, redistribution and cross-platform risks.

## Decision proposal

Own typed data, authority over project state, planning, scheduling and rendering in the Rust core. Use validated native implementations where viable. Allow explicit optional legacy adapters behind versioned worker contracts for coverage. Record backend and method in results and support documentation. Validate safe interruption, worker memory and process failure containment before relying on an adapter.

## Alternatives and consequences

A pure Rust-only distribution simplifies some dependency operations and requires a narrower initial validated matrix. Embedding existing native libraries in the UI increases coupling between app responsiveness and native work. Process isolation permits incremental coverage with added copies, supervision and package complexity. Measure those costs in the same workload before committing to a particular adapter or moving a kernel.

## Confirmation criteria

Measure parse, copy, compute, render and cancellation independently for matched native and adapter paths; demonstrate a crash without project or UI loss and an exact output compared with an independent reference. Capture dependency versions, license evidence and deployment coverage. Accept or amend the ADR using those results.
