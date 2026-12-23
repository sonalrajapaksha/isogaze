# ADR 0008. Partitioned execution over standard I/O

## Decision

Schedule HPC-02 in Phase 11. The engineer explicitly invokes
`isogaze partition PLAN.json`. The coordinator starts local `isogaze
partition-worker` processes or invokes the exact SSH program and options
from the plan with the named host and the remote Isogaze executable. Standard
input and output carry a one-request JSON message. Isogaze starts no network
listener. The SSH client handles host verification and credentials.

Start with disjoint owned linear cells and explicit UInt64 `global_point_id`
point fields. Join shared points by identifier. Require identical coordinates
and typed point values at repeated IDs, and reject duplicate cells and schema
mismatches. Coincident points with different IDs remain independent.
Workers remove VTK cells with the duplicate-cell ghost bit before running
a local filter and refuse unknown ghost cell bits.

A partition-local threshold chain can run before the join. Filters that need
neighborhoods or a shared surface execute after the join. The coordinator
reduces canonical point and cell streams in partition order with the same
algorithms as serial execution. It does not add independently rounded worker
totals. Surface integrals are for scalar fields on linear triangles, or quads
split along the first-to-third vertex diagonal.

For pictures, the coordinator extracts the global boundary before splitting
its triangles and quads. Workers share the full surface point bounds and the
same camera. They render opaque pixels and return depth and RGB. The
coordinator keeps the nearest face, resolving equal depths by source order.
The image subset uses uncolored surface rendering without translucent layers,
overlays or axes.

## Limits and evidence

The bounded protocol uses full VTU transfers. It allows eight partitions,
dispatches at most two at once, and caps both worker messages and picture
dimensions. Source mesh and VTU limits still apply. It does not implement
adaptive decomposition, ghost halos, distributed isosurface ownership,
reconnect, checkpointing or a cluster scheduler.

The CLI integration test generates three local partitions with a shared edge
and overlapping depth, then compares complete geometry and fields, statistics,
integral and PNG bytes against one local process. It also checks analytic
surface integrals at two coordinate scales and rejects disagreement at a
shared point. Several real computers were not tested.
