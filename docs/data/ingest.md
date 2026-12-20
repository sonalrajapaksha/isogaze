# Catalog, selective ingest and storage

[Master §4](../archive/paraview-alternative-master-spec.md) · DAT-03, DAT-04

Discover sources using bounded sniffing and a reader decision. Return paged hierarchy, times, fields and bounds independently of full mesh decoding. Discovery may be partial. Collect only metadata justified by the scope. Confirm inferred file-series mapping with the analyst. OpenFOAM indexes regions, processors, time directories, patches and topology generations without decoding excluded fields.

Reader requests carry dataset generation, array projection, requested times, blocks, region/ROI, precision, and a resource and cancellation context. Return the actual coverage and whether projection was pushed down. For containers use chunk-aware selective reads where legal. Use mapping for compatible contiguous files only. For poorly indexed or nonseekable data, explain full scans or the optional versioned analysis-cache conversion and estimated cost.

Cache keys bind source identity, schema, reader/version, partition, method and precision. Watchers invalidate generations on meaningful changes and require stable files or completion markers. Source remains authoritative. Leases distinguish mapped bytes, resident/staging bytes and disk budgets. Readers reject overflowing extents, cycles, escapes and oversized decode before allocating. Path and reference handling follows the [threat model](../security/threat-model.md).

Acceptance measures directory enumerations, source visits, bytes read and decoded, topology reuse and active revision. Test corrupt compression, incomplete collections, moved references, edits during in-flight reads, network file latency and opening data larger than RAM. P1 extends to scoped remote and object ranges, locality reporting and reconnect-aware subscriptions.
