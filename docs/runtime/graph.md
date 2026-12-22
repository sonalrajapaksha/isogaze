# Graph and temporal planning

[Master §7](../archive/paraview-alternative-master-spec.md) · RUN-01, RUN-02

A graph edit produces an immutable revision with stable node IDs and typed ports. Validate acyclicity and compatibility before installation. Plan backward from each demanded output using time, field projection, ROI, quality and precision. Push reductions of input demand down only when they preserve the requested method. For example, a derivative near an ROI boundary still needs adequate halo input.

Cache keys bind source generations, operation versions, normalized parameters, output port, fields, time, ROI, partitions/halos, backend, precision and quality. Share identical in-flight demands with independent consumer interest. Invalidate affected descendants and leave independent branches reusable. A view-only camera change should leave compute keys intact. Explain cache misses, unsupported combinations, full reads, spill and pass counts.

## Stage declarations and revision plans

`GraphRevision::build_stages` accepts a list of `Stage` declarations keyed by stable `NodeId`. The six kinds are Geometry, Mesh, Case, Solve, Verify and Analysis. Each input names an upstream stage, a zero-based output index and the required `PortType`. Declaration validates stage IDs, references, acyclicity and port compatibility. Ready stages are ordered by ID when dependencies leave a choice.

A `PipelineStage` declares its ordered output types and a cost class. Its author supplies a content signature that changes with the implementation version, parameters or external input identity. Analysis wraps the existing `Operation`, which determines the ports, cost and content signature from its parameters or source generation. Analysis sources have an input cost, no dependencies and a Dataset output. Existing operators have a compute cost and each consumes one Dataset.

`GraphRevision::plan` compares the current revision with an optional prior revision. It lists stage IDs to rerun and prior output ports eligible for reuse, both in dependency order. A new stage, a changed declaration or a changed upstream stage invalidates all its outputs. Removed stages are omitted. With no prior revision, every stage is scheduled. Reuse assumes the caller has retained valid outputs from the prior revision. The plan describes eligibility and leaves artifact storage and execution to the caller.

`GraphRevision::build` maps existing nodes to Analysis stages and preserves their graph signature format. `nodes()` exposes the Analysis nodes for existing callers, and `stages()` exposes the full graph. The planner validates port compatibility for legacy graphs before producing a plan. The executor preserves the legacy input-edge error and supports the existing Analysis operations. Executing a graph that contains Geometry, Mesh, Case, Solve or Verify returns `ExecutionError::Unsupported` with the stage ID and kind.

### Pipeline stage reuse

`isogaze run` declares the five pipeline stages and asks `GraphRevision::plan` which ones to rerun. It declares them one at a time, because the signature of a stage can need the output of the previous one. `Mesh` reads `Geometry`, `Case` reads `Mesh`, `Solve` reads `Case`, and `Verify` reads `Case` and `Solve`.

A signature is a SHA-256 over the stage kind, the Isogaze version, the revision of the stage, the upstream signatures and these inputs. The graph holds its first 64 bits, and the store compares all 256.

| Stage | Inputs in the signature |
| --- | --- |
| `Geometry` | Geometry file name and SHA-256 |
| `Mesh` | Mesh request, gmsh image digest, container platform and mesher script |
| `Case` | Case settings without the verification tolerance, and the mesh digest |
| `Solve` | Solver image digest, container platform, and the digest of the generated input and run script |
| `Verify` | Whole case, applied limits and the mesh quality override |

| Change | Stages that rerun | Containers |
| --- | --- | --- |
| None | None | None |
| Verification tolerance in the case | `Verify` | None |
| Material or load | `Case`, `Solve`, `Verify` | Solver |
| Mesh size | `Mesh`, `Case`, `Solve`, `Verify` | Mesher and solver |
| Geometry file | All | Mesher and solver |

`phase07_pipeline` checks this table against the containers that `docker create` starts. The wall time limit is outside the signature, because it can stop a run but cannot change a completed result. The same holds for the memory and CPU limits of the container, which are constants. A change of the Isogaze version reruns everything. Each stage also has a revision in `StageName::revision`. Raise it when the code of a stage changes what the stage produces from the same inputs. That stage and every later one then run again.

A stage is stored only after it succeeds. Before a stage runs, its record and those of later stages are removed. A failed or cancelled stage therefore leaves nothing to reuse. Before reuse, the store computes the digest of the stored files again. A changed, missing, added or linked file makes that stage and every later one run again. [Stored files](../projects/persistence.md#stage-store)

Publication uses the existing revision ticket. A newer revision invalidates older tickets even when graph signatures match or the newer plan can reuse all outputs.

## Temporal fusion

Group consumers only when source version, data selectors and prerequisites are compatible. Read each legal time/chunk once, execute shared upstream work once, update reducers and release the frame after dependent consumers finish. Track moment state and weights explicitly. Operators with temporal neighborhoods, topology dependence, exact global sort or random access declare their restrictions; surface multipass and spill when required.

Verify graph validation is atomic, cache keys differ when precision or quality changes, demand invalidation stays local, and superseded revisions cannot publish. For compatible sinks, report one source pass plus retries and compare exact against independent runs. Include a deliberately incompatible sink, where the planner explains separate work.
