# Durable projects and migration

[Master §9](../../ParaView-Alternative-Master-Spec.md) · PROJ-01, MIG-01

The versioned JSON manifest stores stable IDs, source references/fingerprints, selection, graph/operator versions, quality and precision, view and layout settings, time/camera/color/link state, annotations, export presets and provenance. Keep optional assets and caches separable from source datasets. Validate schema before live graph construction. One writer holds a lock or the application offers a read-only/conflict flow.

Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot. Sequence journal updates and validate replay. After interrupted writes recover through the last valid entry and report discarded partial writes. Keep unresolved sources and nodes visible. Autosave uncommitted work according to B11. Undo/redo replays project edits and does not undo external files already committed.

On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters. Resolve portable relative references first, then approved search roots and candidate fingerprints. If a source changed, ask before treating it as the prior input and invalidate derived caches. Preview migrations before replacing the active format and keep originals recoverable. Test changed source, disk-full, crash before/after commit, concurrent writer, missing plugin and older/newer schema.

Import supported ParaView .pvsm XML mappings into an inert representation, resolving sources, core filter parameters, camera, display and time. Preserve unknown nodes as placeholders and produce a per-node machine-readable compatibility report. Treat ambiguous paths as decisions for the analyst. P1 adds named immutable revisions, portable packages and supported state diff/merge. Trusted script migration is a P1 option that requires a reviewed CLI isolation path. P2 extends to multi-user collaboration.
