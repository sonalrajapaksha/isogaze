# Graph and temporal planning

[Master §7](../archive/paraview-alternative-master-spec.md) · RUN-01, RUN-02

A graph edit produces an immutable revision with stable node IDs and typed ports. Validate acyclicity and compatibility before installation. Plan backward from each demanded output using time, field projection, ROI, quality and precision. Push reductions of input demand down only when they preserve the requested method. For example, a derivative near an ROI boundary still needs adequate halo input.

Cache keys bind source generations, operation versions, normalized parameters, output port, fields, time, ROI, partitions/halos, backend, precision and quality. Share identical in-flight demands with independent consumer interest. Invalidate affected descendants and leave independent branches reusable. A view-only camera change should leave compute keys intact. Explain cache misses, unsupported combinations, full reads, spill and pass counts.

## Temporal fusion

Group consumers only when source version, data selectors and prerequisites are compatible. Read each legal time/chunk once, execute shared upstream work once, update reducers and release the frame after dependent consumers finish. Track moment state and weights explicitly. Operators with temporal neighborhoods, topology dependence, exact global sort or random access declare their restrictions; surface multipass and spill when required.

Verify graph validation is atomic, cache keys differ when precision or quality changes, demand invalidation stays local, and superseded revisions cannot publish. For compatible sinks, report one source pass plus retries and compare exact against independent runs. Include a deliberately incompatible sink, where the planner explains separate work.
