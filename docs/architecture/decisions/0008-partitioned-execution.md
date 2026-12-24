# ADR 0008. Partitioned execution over standard I/O

## Decision

Schedule HPC-02 in Phase 11. The engineer explicitly invokes
`isogaze partition PLAN.json`. The coordinator starts local `isogaze
partition-worker` processes or invokes the exact SSH program and options
from the plan with the named host and the remote Isogaze executable. Standard
input and output carry a one-request JSON message. Isogaze starts no network
listener. The SSH client handles host verification and credentials. The worker keeps its input pipe open while running so that losing the coordinator or the SSH session ends the work. Use SSH client and server keepalives to bound detection when a connection stops delivering bytes.

Start with disjoint owned linear cells and explicit UInt64 `global_point_id`
point fields. Join shared points by identifier. Require identical coordinates
and typed point values at repeated IDs, and reject duplicate cells and schema
mismatches. Coincident points with different IDs remain independent.
Workers remove VTK cells with the duplicate-cell ghost bit before running
a local filter and refuse unknown ghost cell bits.

A partition-local chain can apply thresholds, calculators, point-to-cell
conversion, whole-cell plane clips and explicitly scaled warp. Whole-cell
plane clipping bases its tie tolerance on each cell so the decision agrees
across piece boundaries. Filters that need neighbors, shared point numbering
or the full mesh bounds execute after the join.

A local chain can end with integration. Each worker sends ordered
quadrature terms for its highest-dimensional owned cells. The coordinator
selects the global dimension, checks boundary orientation on the joined
mesh for surface flux and adds the terms in the same cell and sample order
as a serial run. Statistics and the separate scalar surface integral use the
joined point and cell streams. The scalar surface integral supports linear
triangles and quads split along their first-to-third vertex diagonal.

For pictures, the coordinator extracts the global boundary before splitting
its triangles and quads. Workers share the full surface point bounds and the
same camera. They render opaque pixels and return depth and RGB. The
coordinator keeps the nearest face, resolving equal depths by source order.
The image subset uses uncolored surface rendering without translucent layers,
overlays or axes.

## Limits and evidence

The bounded protocol uses full VTU transfers. It allows eight partitions,
dispatches at most two at once, and caps both worker messages and picture
dimensions. Source mesh and VTU limits still apply. Quadrature terms count
toward the worker message limit. A request or reply over that limit of 20 MiB
is refused at once with the limit in the message. A broken process can be
restarted once from its request. Adaptive decomposition, ghost halo exchange, distributed
isosurface ownership, resumable execution and cluster scheduling remain
outside the implementation.

The CLI integration test generates three local partitions with a shared edge
and overlapping depth, then compares complete geometry and fields, statistics,
integral and PNG bytes against one local process. It also checks analytic
surface integrals at two coordinate scales and rejects disagreement at a
shared point. The [manual SSH check](../../delivery/ci.md#partitioning-over-ssh) exercises separate Linux containers on one physical computer. Independent physical computers were not tested.
