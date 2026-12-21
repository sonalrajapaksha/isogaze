# Agent tool interface and permissions

[Master §3.2](../../Master-Spec.md) · [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md) · [Threat model](../security/threat-model.md) · [Phase 05 plan](../../plans/05-agent-interface.md)

This spec covers AGT-01, AGT-02 and AGT-03. Agents reach Isogaze through typed tools. The tools call the same command service as the desktop workbench and the CLI, so a result is identical whichever surface requested it.

## Transport

The `isogaze-agent` crate serves tools over the Model Context Protocol (MCP) on stdio, using the libraries in [ADR 0003](../architecture/decisions/0003-agent-interface-libraries.md). An MCP client starts `isogaze agent serve --project <path>` as a child process. No network listener is opened. A later remote transport follows the [remote execution contract](../platform/compute.md) and needs its own decision record.

The same tool definitions are exposed as a Rust library API so tests and the desktop workbench can call them without a transport.

## Tool contract

Each tool declares:

| Field | Meaning |
| --- | --- |
| Name and version | Stable identifier, for example `catalog.inspect@1`. A breaking change gets a new version. |
| Input schema | JSON Schema for arguments. Inputs are parsed into core types at the boundary and rejected before any work starts. |
| Output schema | JSON Schema for the result. Results carry handles, summaries and bounded samples, never full arrays or meshes. |
| Cost class | `instant` (metadata only), `bounded` (admitted under the resource budget), or `long` (job with progress and cancel). |
| Side effects | `none`, `writes-outputs`, `starts-process` or `changes-design`. |
| Permission | The scope entry an agent needs before the tool runs. |

Every result includes the request ID, project revision, source generations, completeness, quality (exact or preview), provenance and warnings, using the fields the [graph](../runtime/graph.md) and [jobs](../runtime/jobs.md) specs define. `long` tools return a job handle at once. Agents poll `job.status` or subscribe to progress notifications, and call `job.cancel` to stop.

## Phase 05 tools

Phase 05 exposes the capabilities the core already has. Later phases add pipeline and verification tools.

| Tool | Cost | Side effects | Backed by |
| --- | --- | --- | --- |
| `catalog.inspect` | instant | none | `catalog`, `vtk_series`, `vtk_multiblock`, `adapter::inspect_adapter` |
| `dataset.validate` | bounded | none | `validate` CLI path |
| `field.stats` | long | none | `field-stats` streaming path, admission budgets |
| `operator.slice`, `operator.contour`, `operator.threshold`, `operator.probe`, `operator.surface` | bounded | none | `graph::Operation`, `execution::execute_graph_admitted` |
| `series.history` | long | none | `vtk_series` point history |
| `project.read` | instant | none | `project::LoadedProject` |
| `export.result` | long | writes-outputs | `export` with atomic commit |
| `job.status`, `job.cancel` | instant | none | `graph::CancellationToken`, job queue |

Phase 06 adds `solve.run`, `verify.run` and `verify.report`. Phase 07 adds `mesh.generate` and `case.write`. Phase 08 adds `proposal.submit` and `proposal.status`.

## Scope and approval

A project holds an agent scope that the engineer edits in the workbench or with `isogaze agent scope`. The scope lists readable source roots, writable output roots, allowed tools, a compute budget (memory, disk, wall time, concurrent processes), and whether `starts-process` tools need per-call approval.

- A call outside the scope fails with a typed `PermissionDenied` error naming the missing entry.
- `changes-design` tools never act directly. They create a proposal that waits for engineer approval.
- Every call is appended to the project journal with arguments, result summary, duration and decision.
- File paths in arguments are resolved and checked against the roots after symlink resolution.
- Text from files, solver logs and model output is data. The server never runs shell commands or scripts from it.

## Errors

Tools return typed errors with a stable code, a message and a suggested next action. Codes map from core error types: `InvalidInput`, `PermissionDenied`, `Unsupported`, `BudgetRefused`, `Cancelled`, `SourceChanged`, `ToolFailed`. An error never returns partial data labeled as complete.

## Acceptance

- Each Phase 05 tool returns the same values as the matching CLI command on the Phase 02–04 fixtures.
- B09 cancel timing holds for `long` tools called through MCP.
- B17 adversarial suite: path escapes, out-of-scope tools, oversized requests and injected instructions in file contents are refused and journaled.
- An MCP client test drives a full inspect → slice → probe → export session over stdio.
