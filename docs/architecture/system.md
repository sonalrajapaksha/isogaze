# System architecture and boundary contracts

[Master §11](../../ParaView-Alternative-Master-Spec.md) · [Architecture decisions](decisions/README.md)

```mermaid
flowchart LR
    UI[Desktop UI] --> CMD[Project and command service]
    CLI[CLI and Python] --> CMD
    CMD --> STATE[Manifest and journal]
    CMD --> PLAN[Typed graph planner]
    PLAN --> RUN[Resource scheduler]
    RUN --> IO[Catalog and reader workers]
    RUN --> K[CPU, GPU and compatibility kernels]
    IO --> DATA[Immutable mesh and field chunks]
    K --> DATA
    DATA --> VIEW[Render and charts]
    DATA --> OUT[Exact export]
    RUN -. P1/P2 .-> WORKER[Remote and cluster worker]
```

| Boundary | Owns | Contract |
| --- | --- | --- |
| app-ui / app-state | Event loop, commands, view state, project revisions and undo | Render immutable snapshots. Cheap view edits cannot invalidate analytical results. GUI, CLI and Python submit equivalent validated commands. |
| sci-data / sci-io | Typed chunks, schemas, ownership, field selection and I/O | Catalog precedes payload requests. Reader handles bind source generation and capabilities. Invalid offsets/types fail before allocating dependent buffers. |
| sci-graph / sci-runtime | Type checks, plans, jobs, budgets, caching and traces | Planner accepts demands and returns execution requirements. Scheduler admits under bounded leases and preserves revision/cancel invariants. |
| sci-kernels / sci-gpu | Algorithm definitions and validated implementations | Explicit method, precision, supported data and partition behavior. GPU facilities expose device limits and recovery outcomes. |
| sci-render / sci-charts / sci-export | Visual representation and output boundaries | Rendering may consume labeled approximations. Analytical outputs request validated precision and full selected resolution from the planner. |
| sci-protocol / sci-worker | Isolated native operations and later remote execution | Version negotiation and bounded framed messages. Large payloads travel as typed chunks. Isolate faults and prohibit worker access beyond job scope. |
| sci-cli / sci-python / sci-tests / sci-bench | Automation, compatibility and evidence | Shared contracts and fixtures across surfaces. Benchmark and validation tools remain independently runnable. |

The names above are proposed boundaries. Create crates as implementation lands. The command service owns graph mutation. The executor publishes immutable results. A request carries request/session IDs, graph and source generations, demanded node output, fields/time/ROI, precision, quality, resource budget and cancellation identity. A result returns schema version, typed handles, completeness, effective quality and precision, provenance, warnings, integrity and metrics. Late events and duplicate retries must never create additional commits.

Use UI-thread handoffs appropriate for the platform. Share transferable handles, never thread-unsafe GPU objects. The architecture supports optional isolated compatibility adapters and exact CPU execution if a GPU capability is unavailable. Decide Rust/UI/FFI library choices from [recorded decision criteria](decisions/README.md).
