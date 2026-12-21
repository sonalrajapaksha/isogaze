# Phase 05 — Agent interface and pipeline engine

Requires Phase 04. Use the [agent interface](../docs/agent/interface.md), [graph](../docs/runtime/graph.md), [jobs](../docs/runtime/jobs.md) and [threat model](../docs/security/threat-model.md).

1. Add the `isogaze-agent` crate with tool definitions, JSON Schema inputs and outputs, and parsing into core types at the boundary. Use the libraries chosen in [ADR 0003](../docs/architecture/decisions/0003-agent-interface-libraries.md).
2. Expose the Phase 05 tools from the interface spec over a library API, with typed errors and journaled calls. Prove each against the matching CLI command on the Phase 02–04 fixtures.
3. Serve the tools over MCP on stdio with `isogaze agent serve`. Add job handles, progress notifications and cancellation for `long` tools.
4. Add project agent scope (roots, tools, budgets, approval rules), enforcement and the B17 adversarial suite.
5. Generalize the graph so pipeline stages (`Geometry`, `Mesh`, `Case`, `Solve`, `Verify`) can be declared and planned, with the existing operators as the first stage kind. Keep current recipes and desktop workflows passing.

Exit with an MCP client test that drives inspect → slice → probe → export over stdio, matching CLI output, B09 cancel timing through MCP, and a passing B17 suite for the Phase 05 tools.

Carry-over from Phase 04: release-grade repeat runs on reference configurations move to the Phase 09 entry gate.

See the [Phase 05 status](../docs/product/phase-05-status.md) for implementation evidence. Carried to Phase 06: agent access to adapter-backed formats (OpenFOAM, VTKHDF, Exodus) and isolated-worker B09 timing through MCP both need a filesystem isolation boundary for indirect reads, which the solver connectors also require.
