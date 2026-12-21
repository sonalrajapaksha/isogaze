# ADR 0003 — Agent interface libraries

Status: Accepted on 21 December 2026 for Phase 05. Applies to the `isogaze-agent` crate. [Agent interface](../../agent/interface.md) · [ADR 0002](0002-local-agentic-simulation-platform.md)

## Context

Phase 05 serves typed tools to agents over the Model Context Protocol (MCP). Each tool needs a JSON Schema for its inputs and outputs and must parse its arguments into core types at the boundary. The CLI writes JSON by hand with `format!`, and the workspace has no JSON or schema dependency.

Two choices were open: the JSON and schema libraries, and whether to use an MCP SDK or write a stdio JSON-RPC server in-tree.

## Decision

- Use `serde`, `serde_json` and `schemars` 1.x in `isogaze-agent` for tool arguments, results and generated JSON Schemas.
- Use `rmcp` 3.x, the official Rust MCP SDK, with `default-features = false` and features `macros`, `server` and `transport-io`.
- Keep `tokio` inside `isogaze-agent`. `isogaze-core` stays synchronous. Tools call core functions through `tokio::task::spawn_blocking` and map core cancellation tokens to MCP cancellation.
- Keep the CLI's hand-written JSON for now. Move it to the agent crate's serde types when CLI and tool parity tests land in Phase 05B, so both surfaces print one shape.

## Evidence

A prototype outside the repository built a stdio server with one tool that calls `isogaze_core::catalog::catalog_vtu_ascii`, using Rust 1.96.0 from `rust-toolchain.toml`. Driven by a JSON-RPC client over stdio, it:

- completed `initialize` with protocol version 2025-06-18,
- listed the tool with input and output schemas generated from Rust types,
- returned structured content for `fixtures/phase-02/f-cube.vtu` (8 points, 1 cell, six fields),
- returned JSON-RPC error `-32602` with the core error message for a missing file,
- exited cleanly when stdin closed.

With default features `rmcp` pulls in `chrono`, which carries advisory RUSTSEC-2026-0543. The trimmed feature set builds without `chrono`. The prototype's normal dependency graph is 83 crates, against 25 for `isogaze-core` alone, all under MIT, Apache-2.0 or Unicode-3.0 licenses.

## Alternatives

- **In-tree stdio server.** Fewer crates, but it means maintaining protocol versions, capability negotiation, cancellation and progress notifications by hand, and still needs `serde_json` and a schema source. Rejected because protocol upkeep is not where Isogaze competes.
- **Hand-written schemas without `schemars`.** Schemas drift from the Rust types they describe. Rejected.

## Consequences

`isogaze-agent` adds an async runtime and about 58 crates to the workspace. Dependency review and the license inventory in Phase 09 must cover them. Upgrading `rmcp` across a major version needs the MCP client session test to pass. If `rmcp` stops tracking the protocol, the tool definitions stay valid, and only the transport layer changes.
