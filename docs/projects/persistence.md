# Durable projects

[Master §3.1](../../Master-Spec.md) · [Archived master §9](../archive/paraview-alternative-master-spec.md) · PROJ-01

The versioned JSON manifest stores stable IDs, pipeline stages, case documents, verification reports, agent scope, proposals and approvals, source references/fingerprints, selection, graph/operator versions, quality and precision, view and layout settings, time/camera/color/link state, annotations, export presets and provenance. Keep optional assets and caches separable from source datasets. Validate schema before live graph construction. One writer holds a lock or the application offers a read-only/conflict flow.

Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot. Sequence journal updates and validate replay. After interrupted writes recover through the last valid entry and report discarded partial writes. Keep unresolved sources and nodes visible. Autosave uncommitted work according to B11. Undo/redo replays project edits and does not undo external files already committed.

On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters. Resolve portable relative references first, then approved search roots and candidate fingerprints. If a source changed, ask before treating it as the prior input and invalidate derived caches. Preview migrations before replacing the active format and keep originals recoverable. Test changed source, disk-full, crash before/after commit, concurrent writer, missing plugin and older/newer schema.

Case documents carry their own version, separate from the manifest schema. Readers accept versions 1 and 2 and refuse others by name. A solve artifact stores the exact case document of either version under `provenance.case`. For a version 2 case it also stores `provenance.mesh_sha256`, the digest of the source mesh, because the document names regions without identifying the mesh. A version 1 artifact has no such field. [Case document](../pipeline/connectors.md#case-document)

ParaView state import (MIG-01) is retired by [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md). P1 adds named immutable revisions, portable packages and supported state diff and merge. P2 extends to multi-user collaboration.
