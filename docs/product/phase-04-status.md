# Phase 04 closeout

Phase 04 delivers selective VTU/PVD and nested multiblock reads, indexed desktop browsing, and configured VTK adapters for OpenFOAM, VTKHDF and Exodus. Resource controls include bounded streaming, admission budgets, and supervised cancellation. The [adapter guide](../data/phase-04-vtk-adapter.md) defines supported variants and setup.

The user accepted the approximately 30 GB OpenFOAM benchmark for this closeout. The 28.97 GB fixture covered 72 partitions and 100 times. All five trials matched the baseline outputs, and the separate trace verified mesh reuse and zero reads of the excluded field named `q`. The fixture was deleted. See the [B04 evidence](../data/phase-04-evidence/openfoam-b04-notes.md) for timings, trace coverage, and limits.

The [resource evidence](../runtime/phase-04-resource-evidence.md) records a 1.92 s p95 for the 1 GiB bounds scan, indexed browsing and isolated cancellation measurements, and a completed 16.25 GiB physical raw stream. Remaining release verification includes full composite bounds and HDF comparisons, native interactive timings, scientific streaming above twice RAM, GPU and hard memory enforcement, and broader cancellation coverage. The [benchmark specification](../quality/benchmarks.md) retains the original release targets.
