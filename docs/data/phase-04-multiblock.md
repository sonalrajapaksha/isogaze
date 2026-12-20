# VTK multiblock subset

`vtk_multiblock::MultiblockCatalog` discovers local XML `vtkMultiBlockDataSet` manifests with nested `Block` elements and self-closing `DataSet` VTU leaves. Each group and leaf requires a numeric index and can have a name. The full index path identifies the selected leaf. The catalog supports paged expansion and search. The selected leaf supports serial uncompressed ASCII VTU and field projection. Discovery reads the manifest or its index. A selected read opens only that leaf, so other leaf files can be absent.

The parser rejects external and parent-traversal paths, duplicate sibling indices, nesting beyond 64 levels, and leaves that point to files other than VTU. Selected reads also check that symlinks resolve within the manifest directory. Collection nesting through separate VTM files and parallel XML are outside the supported subset. `open_current` binds a catalog to a `SourceGeneration` authority. The source owner signals changes, and `read_block_current` rejects a stale generation. The lower-level `open` and `read_block` APIs leave generation checks to the caller.

The disposable index stores leaves as fixed records and decodes them on demand. Desktop opens use a cache directory outside the source tree. To select the cache directory, set `ISOGAZE_INDEX_CACHE_DIR`. On macOS the default is `~/Library/Caches/isogaze/index`. On other hosts the default is `$XDG_CACHE_HOME/isogaze/index` when set, or `~/.cache/isogaze/index`.

The reader checks the index version, manifest length and modification time, and payload integrity. The desktop parses XML when the index is stale, damaged, or unavailable. The source remains authoritative. A rollback can remove disposable indexes while retaining all source data. [Persistent index evidence](../runtime/phase-04-resource-evidence.md)

The catalog reports manifest bytes. `read_block_with_stats` reports the selected leaf's bytes and file opens. These counters describe reads through the handles. For physical I/O measurements, use the platform benchmark tools.

`open_cancellable` checks cancellation between XML events and buffered reads. The index reader checks it between read chunks and during record validation. Selected reads check cancellation during reads and numeric parsing. A stalled operating-system read bounds how quickly the reader can observe cancellation. Use `open_admitted` and `read_block_admitted` to reserve resources with the catalog or selected payload.
