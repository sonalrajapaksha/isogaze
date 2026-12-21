# Phase 05 agent implementation evidence

[Phase 05 plan](../../plans/05-agent-interface.md) · [Agent interface and configuration](../agent/interface.md) · [Benchmark gates](../quality/benchmarks.md)

| Package | Local commit | Evidence |
| --- | --- | --- |
| 05A | `a3808cc` | `schemas_and_arguments_round_trip` exercises generated schemas, parsing and conversion to the core plane. `generated_outputs_describe_tool_specific_payloads` checks that the MCP schemas name the typed summaries and job handles. |
| 05B | `e8b24d2` | `fixture_tools_return_summary_values_and_journal_requests` covers the library calls, typed errors and journal records. `mcp_stdio_session_matches_cli` compares native Phase 02–03 fixtures and a generated Phase 04 multiblock case against CLI results, including all five operators and the exact export bytes. |
| 05C | `5329d92` | `mcp_stdio_session_matches_cli` starts the binary, negotiates MCP, checks tool schemas, receives progress and runs inspect → slice → probe → export. `mcp_cancel_meets_b09_native_targets` runs 20 MCP cancellations of native field-statistics jobs and checks wall-time refusal. |
| 05D | Scope commit containing this report | `b17_scope_refusals_are_journaled_and_protect_outputs` checks direct, symlink and manifest escapes, tool allowlists, oversized requests, disk and tile budgets, injected file text, approval and protection of existing outputs. `agent_scope_is_required_and_compute_limits_are_enforced` checks fail-closed startup after saving a scope-free project and covers memory and concurrency admission. `cli_and_shared_project_saves_preserve_manifest_extensions` checks CLI and desktop shared-core saves, nested extension fields, large integers, and preservation of scope removal. |

## Measurements and checks

The scoped native B09 sample ran 20 cancellations on a generated 128 MB VTU field. Cancel acknowledged in **0.307 ms p95** and the longest observed stop was **20.056 ms**. The targets are 100 ms p95 and 2 s. The native test measures cancellation through MCP from the cancel call to the first terminal status. Each commit ran formatting, locked workspace Clippy with warnings denied, locked workspace tests and the specification checker.

The TDD schema check initially failed with unresolved agent argument imports and passed after the types were implemented. The first MCP tests exposed cancellation of a job after its request completed. The serve layer now ends its request-cancellation watcher before returning the handle. A separate job-cancel call targets the core token for work already accepted as a job.

## Open evidence

- Adapter-backed OpenFOAM, VTKHDF and Exodus parity through MCP requires a filesystem isolation boundary for indirect reads. Scoped calls for these formats currently return `PermissionDenied`. The Phase 05 MCP suite therefore has no isolated worker timing for the B09 5 s target. Existing core supervisor tests cover isolated workers separately.
- Artifact publication requires hard-link support on the output filesystem. Native cancellation is cooperative through core checkpoints. GPU and cluster timing need their respective runtime paths.
- The graph generalization is a separate work package.
