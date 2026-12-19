# Phase 10 — Distributed compute and rendering

Requires Phase 09. Use [cluster contracts](../docs/platform/compute.md) and [scientific validation](../docs/quality/validation.md).

1. Implement MPI-compatible ranks, scheduler adapters, partition placement/halo exchange, resource limits and fault-aware collective cancellation.
2. Validate selected operators, reductions, data and sort-last compositing against serial references. Separate startup, control-plane, transfer and compute measurement.
3. Produce B13 at 1/4/16/64 ranks on declared hardware, validate job failure and restarts, and document scaling and limits by workload.

Exit with reproducible distributed results, supported deployment recipes and tested rollback to compatible worker versions. Unsupported operations stay in validated execution modes with an explicit explanation.
