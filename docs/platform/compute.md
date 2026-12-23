# Remote and cluster execution

[Master §8](../archive/paraview-alternative-master-spec.md) · HPC-01, HPC-02, OPS-01 · [Master §3.1](../../Master-Spec.md)

## P1 customer-controlled remote worker

Remote workers run on machines the customer controls. They run solver connectors and readers near the data, under the same supervision, budgets and agent scope as local work.

Launch a Linux worker via authenticated SSH or connect to a secured existing service. Negotiate protocol and capabilities, enforce session ownership and approved source roots, and cap request/data volumes separately. Use established authenticated transport. Keep data near compute and send metadata, LOD, tiles or extracts as requested. Local geometry mode handles camera input independently of RPC. Make image streaming a documented mode with latency and bandwidth tradeoffs.

A session exposes authenticated identity, stable ID, sequence and request IDs, heartbeat, expiry and checkpoint. On disconnect preserve local state and show stale status. Reconnect with bounded backoff and reattach to the same authorized session. Replay safely and reconcile events from the last acknowledged sequence. If expired, present recovery from checkpoint with clearly identified new execution. Only an authorized owner can attach, read, cancel or fetch outputs. Verify duplicate handling, version negotiation, expiry, WAN camera responsiveness and upgrade/rollback.

Local or remote watchers ingest completed files or confirmed stable writes, tag incomplete inputs, bound subscriptions and apply an explicit producer/consumer backpressure policy. Keep dropped display previews distinct from unavailable scientific samples.

## P2 cluster and in-situ (backlog)

This section stays as the design reference for backlog work. Live streaming and in-situ coupling (LIVE-01) are retired from the committed roadmap by [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md).

Submit versioned execution plans through Slurm/PBS adapters with explicit rank/CPU/GPU/wall-time quotas. Declare partition mapping, ownership, halos, global reductions and local/global phases by operator. Validate partition interface and serial reference equality before adding load balancing or compositing. For rank failure or cancel, ensure collectives and scheduler reach terminal state and use checkpoint/restart when available. Document support at tested rank sizes and cluster setups using B13.

Integrate with Catalyst/Conduit-compatible APIs or a documented adapter. Negotiate C ABI and frame schemas. Declare ownership/lifetime of buffers, transfer/copy, synchronous/asynchronous behavior, allowed overhead, time limits and drop/block policy. Support controlled trigger extracts, frame replay and representative C/C++/Fortran/Python integration examples. Validate bounded simulation overhead and scientific coverage independently.

## Running a partition plan

`isogaze partition PLAN.json` runs the bounded subset in [ADR 0008](../architecture/decisions/0008-partitioned-execution.md).
A minimal plan joins two local inputs with explicitly assigned global point IDs.

```json
{
  "version": 1,
  "partitions": [
    {"source": "partition-0.vtu"},
    {"source": "partition-1.vtu"}
  ],
  "filters": [],
  "global_filters": [],
  "statistics": [{"name": "pressure", "association": "point"}],
  "output": "joined.vtu"
}
```

Set `filters` to a linked chain of thresholds, calculators, point-to-cell
conversion, whole-cell plane clips, or warp with an explicit scale. It can
end with `integrate`. Workers calculate quadrature terms for their owned
cells, and the coordinator adds the terms in serial order. The
`local_integral` report contains those measures.

Use `global_filters` for cell-to-point conversion, gradients, streamlines,
contouring a slice, clips that split cells, box and sphere clips, and
automatic warp scaling. These run on the joined dataset with the serial
operators. A plan placing one of them in `filters` is refused before workers
start. The `global_filters` report contains the joined filter results.

Both chains start from source node 1 and their final node must produce a
dataset. Workers remove duplicate VTK ghost cells and discard points used
only by those cells before filtering. Use `surface_integrals` for selected
scalar fields on a surface and `picture` with `path`, `width` and `height`
for a depth-composited PNG.

Add `"ssh":{"command":["ssh","-o","BatchMode=yes"],"host":"engineer@worker1","executable":"/usr/local/bin/isogaze"}`
to an entry to run it on a nominated host. Use the source path as seen by
that host and the same Isogaze protocol version on all workers.
Several real computers were not tested.

A disconnected worker is restarted once with the same request. A second
interruption identifies the failing partition and ends the run. A worker
that responds with a dataset or filter error ends the run immediately.
Mesh and picture outputs are published after all partition work completes.
