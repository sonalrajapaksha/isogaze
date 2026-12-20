# Phase 04 closeout

Phase 04 delivers selective VTU/PVD and nested multiblock reads, indexed desktop browsing, and configured VTK adapters for OpenFOAM, VTKHDF and Exodus. Resource controls include bounded streaming, admission budgets, and supervised cancellation. The [adapter guide](../data/phase-04-vtk-adapter.md) defines supported variants and setup.

The [Phase 04 plan](../../plans/04-ingest.md) requires evidence for B01–B04 and B09 on the implemented paths. The [benchmark specification](../quality/benchmarks.md) defines the release targets and reference-machine requirements.

| Gate | Phase 04 evidence |
| --- | --- |
| B01 | The 1 GiB bounds scan recorded 1.92 s p95. The probes timed preview and exact assembly separately for flat and nested composites above 1.5 GB and compared contiguous, chunked, and compressed image layouts through the production VTKHDF ROI adapter. |
| B02 | At 160,000 leaves, a release build opened a prebuilt packed index and decoded the selected leaf in 3.0 ms median versus 70.8 ms for XML parse, linear selection, and decode over 30 matched trials. In a separate desktop-widget run, the first open built the index in 90.3 ms and the next open used it in 10.6 ms. Earlier native trials measured expand and collapse feedback during a verified active 300 MB leaf read at 77 ms p95 without added load and 90 ms p95 with eight CPU burners. |
| B03 | The production `field-stats` CLI streamed selected arrays from physical 17.61 GB and 26.66 GB ASCII VTUs on an 8 GiB host. It reported exact statistics, measured the shared Metal tile, refused undersized budgets, and recovered on the next request. The [VTU bounds stream](../data/phase-04-evidence/b03-vtu-stream-notes.md) also records the separate point-bounds probe above twice RAM. |
| B04 | The accepted OpenFOAM fixture covered 72 partitions, 100 times, and about 30 GB. On the expanded 30.4 GB allocated fixture, all 15 trials produced the same normalized signature. The selected batch reused topology and opened none of the 21 excluded fields. [OpenFOAM benchmark notes](../data/phase-04-evidence/openfoam-b04-notes.md) |
| B09 | Native cancellation preserved the prior result and closed the file in all 40 trials. With added load, acknowledgement p95 was 60 ms and stop p95 was 238 ms. The supervisor also killed a SIGTERM-ignoring worker, child, and grandchild in about 302 ms under load. |

The [resource evidence](../runtime/phase-04-resource-evidence.md) contains raw results, commands, and measurement limits. Native timing measures changed window pixels. The workload uses CPU decoding and the desktop uploads a texture for presentation. The in-process memory budget is cooperative and the adapter worker limit is sampled. Process-group cancellation covers descendants in the group. The [Phase 07 entry gate](../../plans/07-workstation.md) carries release verification and compatibility variants outside the documented fixture coverage.
