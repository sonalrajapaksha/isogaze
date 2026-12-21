# System architecture and boundary contracts

[Master §4](../../Master-Spec.md) · [Archived master §11](../archive/paraview-alternative-master-spec.md) · [Architecture decisions](decisions/README.md)

```mermaid
flowchart LR
    AGENT[MCP agent] --> TOOLS[isogaze-agent]
    UI[isogaze-desktop] --> CMD[Command service in isogaze-core]
    CLI[isogaze CLI] --> CMD
    TOOLS --> CMD
    CMD --> STATE[Project manifest and journal]
    CMD --> PLAN[Typed pipeline graph]
    PLAN --> RUN[Scheduler and budgets]
    RUN --> SUP[Adapter supervisor]
    SUP --> PIPE[isogaze-pipeline: gmsh, OpenFOAM, CalculiX]
    RUN --> IO[Catalog and readers]
    IO --> DATA[Immutable mesh and field chunks]
    PIPE --> IO
    DATA --> K[Operators]
    K --> VER[isogaze-verify]
    DATA --> VIEW[Render and charts]
    VER --> STATE
```

## Crates

| Crate | Status | Owns | Contract |
| --- | --- | --- | --- |
| `isogaze-core` | Built (Phases 02–04) | Data model, readers, catalog, graph, execution, operators, admission, resources, adapter supervision, projects, publication, export | Catalog precedes payload. Invalid input fails before allocation. Only the current revision publishes. External processes run only under the supervisor. |
| `isogaze` (CLI) | Built | Headless commands and JSON output | Same graph and kernels as the desktop. Stable exit codes, machine-readable stdout. |
| `isogaze-desktop` | Built | Workbench, catalog, outline, render, time, jobs | Renders immutable snapshots. Never blocks on I/O or compute. Gains review panels in Phase 08. |
| `isogaze-agent` | Phase 05 | Tool schemas, boundary parsing, MCP transport, scope enforcement, journal entries | Tools call the command service only. Results carry provenance and quality labels. Out-of-scope calls fail typed. See [agent interface](../agent/interface.md). |
| `isogaze-pipeline` | Phase 06 | Solver, mesher and geometry connectors, case documents | Pinned tool versions, scoped working directories, supervised runs. See [connectors](../pipeline/connectors.md). |
| `isogaze-verify` | Phase 06 | Verification checks and reports | Pure, deterministic checks over exact data with predeclared thresholds. See [verification](../science/verification.md). |

Create a crate only when its first change lands. Split `isogaze-core` only when a boundary above needs it, for example if the agent or pipeline crates would otherwise depend on desktop-only code.

## Shared contracts

The command service owns state changes. The desktop, CLI, Python and agent tools submit equivalent validated commands. A request carries request and session IDs, graph and source generations, the demanded output, fields, time and region, precision, quality, resource budget and cancellation identity. A result returns schema version, typed handles, completeness, effective quality and precision, provenance, verification status, warnings and metrics. Late events and duplicate retries never create extra commits.

Share transferable handles across threads, never thread-unsafe GPU objects. Exact CPU execution stays available when a GPU capability is missing. Record library choices in the [decision register](decisions/README.md).
