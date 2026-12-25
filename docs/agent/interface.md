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
| Name and version | Stable identifier, for example `catalog_inspect@1`. A breaking change gets a new version. |
| Input schema | JSON Schema for arguments. Inputs are parsed into core types at the boundary and rejected before any work starts. |
| Output schema | JSON Schema for the result. Results carry handles, summaries and bounded samples, never full arrays or meshes. |
| Cost class | `instant` (metadata only), `bounded` (admitted under the resource budget), or `long` (job with progress and cancel). |
| Side effects | `none`, `writes-outputs`, `starts-process` or `changes-design`. |
| Permission | The scope entry an agent needs before the tool runs. |

Every result includes the request ID, project revision, source generations, completeness, quality (exact or preview), provenance and warnings, using the fields the [graph](../runtime/graph.md) and [jobs](../runtime/jobs.md) specs define. `long` tools return a job handle at once. Agents poll `job_status` for the current state and call `job_cancel` to stop.

## Phase 05 tools

Phase 05 exposes the capabilities the core already has. Later phases add pipeline and verification tools.

| Tool | Cost | Side effects | Backed by |
| --- | --- | --- | --- |
| `catalog_inspect` | instant | none | `catalog`, `vtk_series`, `vtk_multiblock`, `adapter::inspect_adapter` |
| `dataset_validate` | bounded | none | `validate` CLI path |
| `field_stats` | long | none | Native field streaming or adapter decode, with admission budgets |
| `operator_slice`, `operator_contour`, `operator_threshold`, `operator_probe`, `operator_surface` | bounded | none | `graph::Operation`, `execution::execute_graph_admitted` |
| `operator_chain` | bounded | none | Up to 256 filters in one graph. Each step has an `operation` and an optional `input`: 0 is the file, 1 is the first step. Without an input, a step uses the step before it. The kinds include `clip`, `calculator`, `derivative`, `convert`, `integrate` and `warp`. [Methods](../science/operators.md#clipping-field-maths-and-bent-shapes) |
| `series_history` | long | none | `vtk_series` point history |
| `project_read` | instant | none | `project::LoadedProject` |
| `export_result` | long | writes-outputs | `export` with atomic commit |
| `job_status`, `job_cancel` | instant | none | `graph::CancellationToken`, job queue |

Phase 06 adds `solve_run` (long, starts-process) and the verification tools `verify_run` and `verify_report`. Phase 07 adds `mesh_generate` (long, starts-process) and `case_write` (long, writes-outputs). Phase 08 adds `proposal_submit` (bounded, changes-design) and `proposal_status` (bounded, none). [Design proposals](proposals.md) Phase 12 adds `capability_list` (instant, none), `product_read` (bounded, none) and `product_propose` (bounded, writes-outputs). The last one adds a proposed entry to the project file, so the file must be in a writable root. No tool confirms or withdraws an entry. Phase 13 adds the part tools `part_start` (bounded, writes-outputs), `part_edit` (long, starts-process), `part_look` and `part_read` (bounded, none) and `part_finish` (bounded, changes-design). They work on a draft beside the project file, so that folder must be in a writable root. `part_look` returns its picture as an image block. It also adds `region_read` and `contact_read` (bounded, none), `region_propose` (bounded, writes-outputs), and `contact_propose` and `fluid_extract` (long, starts-process). Phase 14 adds `contact_draft` (long, starts-process), which writes accepted contacts for a case and changes nothing. [Regions, contacts and fluid volumes](../pipeline/regions.md#agent-tools) · [Modelling a part](modelling.md) · [Capability registry](../pipeline/capabilities.md) · [Product model](../pipeline/product-model.md)

## Scope and approval

A project holds an agent scope that the engineer edits in the workbench or with `isogaze agent scope`. The scope lists readable source roots, writable output roots, allowed tools, a compute budget (memory, disk, wall time, concurrent processes), and whether `starts-process` tools need per-call approval.

- A call outside the scope fails with a typed `PermissionDenied` error naming the missing entry.
- `changes-design` tools never act directly. They create a proposal that waits for engineer approval. `proposal_submit` and `part_finish` are the only such tools.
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

## Local project configuration

Add an `agent_scope` object to the saved project JSON before starting `isogaze agent serve --project project.json`. An absent scope grants zero tools. The server snapshots the project and scope at startup. Restart it after editing either.

```json
{
  "agent_scope": {
    "readable_roots": ["data"],
    "writable_roots": ["outputs"],
    "allowed_tools": [
      "catalog_inspect",
      "dataset_validate",
      "field_stats",
      "operator_slice",
      "operator_probe",
      "project_read",
      "export_result",
      "job_status",
      "job_cancel"
    ],
    "budget": {
      "memory_bytes": 536870912,
      "disk_bytes": 16777216,
      "wall_time_ms": 30000,
      "concurrent_processes": 2
    },
    "approval": {
      "starts_process_requires_approval": true,
      "allow_unconfined_adapters": false
    }
  }
}
```

Create the listed directories before serving. Relative roots and tool paths resolve from the directory containing the project manifest. The server and native readers check canonical paths. PVD frame and VTM leaf references also stay within their manifest directories. Exports require an existing authorized parent directory and a new destination. They use the core exact renderer and a private staging directory, followed by atomic publication that refuses an existing destination.

Request arguments are limited to 16 KiB of serialized JSON. Summaries sample at most 256 items per collection. The response byte limit is 256 KiB. Scope budgets narrow the host's resource limits. Native work keeps its concurrency slot until the worker stops. Wall time requests cooperative cancellation and the terminal status follows worker completion. An accepted export commit wins over a cancellation request at its commit boundary.

MCP tool names are unversioned identifiers such as `operator_slice`. The tool list exposes the schema and version together. A long tool returns a job ID in the result's `data` object. Poll `job_status` for the terminal result or error and pass the same ID to `job_cancel`. The server retains up to 256 jobs per session and evicts the oldest finished job when space is needed.

The journal is the adjacent `<project filename>.agent.jsonl` file. Entries share a request ID across receipt and terminal decision, and new entries have a UTC `recorded_at`. Oversized requests record their size in place of their argument payload. Once an export publishes an artifact, a journal append failure appears as a warning on the successful export result. Keep the project directory and journal under engineer control. Saving a loaded project carries its own agent scope and other extension fields forward. Saving back to the original manifest also preserves additional extension keys from disk, while the loaded project determines the entire agent scope. A new project starts with no agent scope. Relative roots resolve from the new manifest directory.

Scoped stdio supports native VTU, PVD and VTM. With process starts authorized, `catalog_inspect`, `dataset_validate`, `field_stats` and the five single-dataset operators also accept OpenFOAM, VTKHDF and Exodus within the adapter's format coverage. Set `approval.starts_process_requires_approval` to `false` in an engineer-controlled manifest to authorize process starts for the permitted tools. Install VTK in the Python environment selected by `ISOGAZE_VTK_PYTHON`. The scoped worker uses Python isolated mode, so use an installation visible to `python -I`. The process reads scoped data and trusted runtime paths, writes to its private staging directory, and has network access disabled. [Filesystem isolation decision](../architecture/decisions/0004-supervised-process-filesystem-isolation.md)

Inspection and validation support explicit adapter format selection. Validation also accepts its existing time, block, object and field selections. Statistics and operators use the adapter's default dataset selection. Adapter statistics decode one projected field and report `tile_kind` as `adapter-decoded`. Stream-specific byte counts, reservations and GPU measurements are null. The adapter worker uses a fixed memory reservation and a file limit, so scope budgets must admit those reservations. [Adapter format coverage](../data/phase-04-vtk-adapter.md)

On hosts without a confinement backend, adapter calls require `approval.allow_unconfined_adapters` in addition to process-start authorization. The server records `unconfined_adapter_approved` under the request ID before the worker can start. Windows also requires process-tree supervision before an approved worker can run. [Platform evidence](../product/phase-06-status.md)

### Phase 06 verification tools

`verify_run` takes `{"path":"result.json"}`, evaluates the normalized solver
evidence and stores the report in the active project. The tool requires the
evidence file and project source in readable roots and the project manifest
in a writable root. `verify_report` takes `{}` and returns the stored report
for the current project source. A stale report returns `SourceChanged`.
Tool receipts and decisions are journaled, including the report verdict in
the successful decision. The returned report and project summary carry the
failure label when verification fails.

If another program holds the project lock, `verify_run` and `solve_run` wait up to
3 seconds for it, and a cancellation ends the wait. If the project is still locked,
`verify_run` returns the computed report with `complete: false` and a warning that
the report was not stored. The project and `verify_report` keep the earlier state.
Run `verify_run` again to store the report.

If `solve_run` cannot store its report, for this or another reason, the `result` in
`job_status` has `complete: false` and a warning with the reason. The solver result
itself is finished, and the artifact holds the report. The outer `complete` of
`job_status` only says that the job ended.

## Mesh and case jobs

| Tool | Arguments | Writes |
| --- | --- | --- |
| `mesh_generate` | `path` to a mesh request, `destination`, optional `export`, `walls` and `wall_time_s` | Mesh artifact at `destination` and solver files in the new directory `export` |
| `case_write` | `path` to a case, `destination`, and `mesh` for a version 2 case | Solver input in the new directory `destination` |

Both return a job handle, and a completed job returns the summary that `isogaze mesh` or `isogaze case write` prints. `mesh_generate` needs process starts to be authorized, as a solver job does. `case_write` starts no process. Each job reserves 512 MiB of memory and 64 MiB of disk.

Requests, cases and meshes must be in readable roots after symlink resolution, and every file in a `polyMesh` directory is checked. The geometry must also stay below the directory of its request. Destinations must be new and in writable roots, and outside the [stage store](../projects/persistence.md#stage-store) and the [proposal store](proposals.md#states-and-recovery). A destination cannot be a design input of the project or a directory that holds one, even if the input is missing. Text in a geometry, request or case file is never treated as an instruction. Unknown fields are refused by name.

`mesh_generate` returns a mesh that fails its quality limits with a warning. `solve_run` refuses that mesh with `InvalidInput`. No tool can record or use an engineer's override, including one that already exists for the mesh.

`wall_time_s` shortens the project's `wall_time_ms` for one job. A larger value returns `BudgetRefused`.

## Solver jobs

Call `solve_run` with `{"path":"data/pipe.json","destination":"outputs/pipe-result.json"}`. Add `mesh` with a `polyMesh` directory or a CalculiX mesh file for a version 2 case, and optionally `wall_time_s`. The project must grant `solve_run`, read access to the case and write access to the destination parent. The owner must authorize process starts with `approval.starts_process_requires_approval: false`. The destination must be new. The agent reserves an equal share of the smaller of the scope and the host for each allowed concurrent process, and applies the project wall-time limit. 256 MiB of each memory share are for the Docker client. A share below 512 MiB of memory or 64 MiB of disk is raised to that size as far as the whole budget allows. The example scope above therefore runs one solve at a time, with 256 MiB for the solver and 16 MiB of disk. Two solves at the same time need at least 1 GiB of memory and 128 MiB of disk. A larger scope gives each solve more, and a scope above the host is reduced to it. [How the share is found](../pipeline/solve-resources.md) Install the pinned image locally before starting the job.

The call returns a job handle. `job_status` can include the latest typed solver progress, and a completed job returns the result path, counts, solver provenance identifiers and compact scientific evidence. The artifact holds the full fields, log and progress history. `job_cancel` acknowledges immediately, and the terminal status follows container removal and staging cleanup. The journal records the request and its terminal decision. [Connector contract and local setup](../pipeline/connectors.md)

`solve_run` includes `verification_verdict` and `verification_report` in its
completed job result and artifact. It stores the report in the active
project, which must be within a writable root. `verify_report` reads the
latest solver report when the project has one, until a later `verify_run`
stores a newer report. After an `isogaze run` that did not finish,
`verify_report` returns `InvalidInput`. The project summary exposes
its verdict as `latest_solve_verification_verdict`.

A confined OpenFOAM read fails when VTK reports a file that it could not
open. Other VTK messages from that read are returned in the result
`warnings`.
