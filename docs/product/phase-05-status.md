# Phase 05 agent implementation evidence

[Phase 05 plan](../../plans/05-agent-interface.md) · [Agent interface and configuration](../agent/interface.md) · [Benchmark gates](../quality/benchmarks.md)

| Package | Local commit | Evidence |
| --- | --- | --- |
| 05A | `a3808cc` | `schemas_and_arguments_round_trip` exercises generated schemas, parsing and conversion to the core plane. `generated_outputs_describe_tool_specific_payloads` checks that the MCP schemas name the typed summaries and job handles. |
| 05B | `e8b24d2` | `fixture_tools_return_summary_values_and_journal_requests` covers the library calls, typed errors and journal records. `mcp_stdio_session_matches_cli` compares native Phase 02–03 fixtures and a generated Phase 04 multiblock case against CLI results, including all five operators and the exact export bytes. |
| 05C | `5329d92` | `mcp_stdio_session_matches_cli` starts the binary, negotiates MCP, checks tool schemas, polls job status and runs inspect → slice → probe → export. `mcp_cancel_meets_b09_native_targets` runs 20 MCP cancellations of native field-statistics jobs and checks wall-time refusal. |
| 05D | Scope commit containing this report | `b17_scope_refusals_are_journaled_and_protect_outputs` checks direct, symlink and manifest escapes, tool allowlists, oversized requests, disk and tile budgets, injected file text, approval and protection of existing outputs. `agent_scope_is_required_and_compute_limits_are_enforced` checks fail-closed startup after saving a scope-free project and covers memory and concurrency admission. `project_save_as_preserves_its_scope_and_in_place_save_keeps_new_extensions` checks scope ownership and extension fields through the shared project save path. |

## Measurements and checks

The scoped native B09 sample ran 20 cancellations on a generated 128 MB VTU field. Cancel acknowledged in **0.307 ms p95** and the longest observed stop was **20.056 ms**. The targets are 100 ms p95 and 2 s. The native test measures cancellation through MCP from the cancel call to the first terminal status. Each commit ran formatting, locked workspace Clippy with warnings denied, locked workspace tests and the specification checker.

The TDD schema check initially failed with unresolved agent argument imports and passed after the types were implemented. The first MCP tests exposed cancellation of a job after its request completed. The serve layer now ends its request-cancellation watcher before returning the handle. A separate job-cancel call targets the core token for work already accepted as a job.

## Review fixes

- `project_save_replaces_invalid_manifest_contents` checks replacement of empty, malformed, non-object and non-UTF-8 manifests. `project_save_as_preserves_its_scope_and_in_place_save_keeps_new_extensions` verifies that Save As retains the loaded scope when the destination grants more tools.
- `history_nan_samples_match_the_advertised_schema` checks nullable history samples against the job status schema. `mcp_job_progress_is_reported_through_job_status` checks the MCP job lifecycle and `mcp_stdio_session_matches_cli` checks underscore tool names and native results.
- `committed_export_survives_journal_append_failure` checks the published artifact and result warning. `journal_open_rejects_symlinks_and_nonregular_files` checks journal file handling on Unix. `cycle_error_names_a_cycle_member` checks that graph validation names a member of the cycle.

## Open evidence

- Adapter-backed OpenFOAM, VTKHDF and Exodus parity through MCP requires a filesystem isolation boundary for indirect reads. Scoped calls for these formats currently return `PermissionDenied`. The Phase 05 MCP suite therefore has no isolated worker timing for the B09 5 s target. Existing core supervisor tests cover isolated workers separately.
- Artifact publication requires hard-link support on the output filesystem. Native cancellation is cooperative through core checkpoints. GPU and cluster timing need their respective runtime paths.
- The graph generalization (05E) is in this branch: `dc13ea0` and `92e9c69`, with tests in `crates/isogaze-core/tests/phase05_stages.rs`.
