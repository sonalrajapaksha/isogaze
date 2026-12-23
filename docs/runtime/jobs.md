# Jobs, bounded resources and diagnostics

[Master §7](../archive/paraview-alternative-master-spec.md) · RUN-03 through RUN-05

| State | Invariants and permitted transitions |
| --- | --- |
| Queued / planning | Visible job ID, owner and plan revision. Cancel before admission. Return an actionable error on invalid request or lack of a legal plan. |
| Running | Bounded leases allocated; progress/heartbeat and counters available. Progress may be indeterminate. Pause only at safe resumable checkpoints. |
| Cancel requested | Stop new work for that consumer. Shared dependencies continue for other consumers. Drain in-flight device work or isolate a noncooperative worker on its own grace period. |
| Cancelled / completed / failed | Terminal once. Release leases, close handles and recover temp output. Publish completed work only if request revision is still authoritative for that sink. |

Use bounded I/O and work-stealing CPU pools, admission by estimated peak, explicit GPU staging/submission limits and priority for interactive work with background fairness. Propagate backpressure to the reader. Account for caches, native worker allocations, process RSS, mappings, staging and disk spill. Choose legal chunking, eviction, spill or actionable refusal based on measured resources. Track CPU and GPU allocations separately on discrete devices and account for shared memory on unified memory devices.

Cancellation and output commit need a defined atomic boundary. Once a commit is accepted, report the committed outcome. Before commit a cancelled job leaves the prior result and any destination intact. Worker supervisor isolates native allocations and termination. Import failures must not affect unrelated work.

Expose queue delay, elapsed/CPU/GPU, reader calls, physical bytes and decode bytes, allocations, cache behavior, device transfers and per-node plans. Rotating logs stay local. Support bundles show the contents for review and redact credentials and sensitive paths/default data. Validate B03, B09 and B11 with admitted, blocked, shared, late, device-draining and worker-failure cases.

The desktop builds the undeformed outlines for successful warp filters from the committed filter input. The graph job prepares it with a memory reservation before publication. The viewport can toggle the prepared outlines without recomputing mesh edges on the window thread. If the outline exceeds the memory budget, the graph can still publish its filter datasets.
