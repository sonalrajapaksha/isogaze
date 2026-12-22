# Durable projects

[Master §3.1](../../Master-Spec.md) · [Archived master §9](../archive/paraview-alternative-master-spec.md) · PROJ-01

The versioned JSON manifest stores stable IDs, pipeline stages, case documents, verification reports, agent scope, source references/fingerprints, selection, graph/operator versions, quality and precision, view and layout settings, time/camera/color/link state, annotations, export presets and provenance. Keep optional assets and caches separable from source datasets. Validate schema before live graph construction. One writer holds a lock or the application offers a read-only/conflict flow.

Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot. Sequence journal updates and validate replay. After interrupted writes recover through the last valid entry and report discarded partial writes. Keep unresolved sources and nodes visible. Autosave uncommitted work according to B11. Undo/redo replays project edits and does not undo external files already committed.

On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters. Resolve portable relative references first, then approved search roots and candidate fingerprints. If a source changed, ask before treating it as the prior input and invalidate derived caches. Preview migrations before replacing the active format and keep originals recoverable. Test changed source, disk-full, crash before/after commit, concurrent writer, missing plugin and older/newer schema.

Case documents carry their own version, separate from the manifest schema. Readers accept versions 1 and 2 and refuse others by name. A solve artifact stores the exact case document of either version under `provenance.case`. For a version 2 case it also stores `provenance.mesh_sha256`, the digest of the source mesh, because the document names regions without identifying the mesh. A version 1 artifact has no such field. [Case document](../pipeline/connectors.md#case-document)

## Stage store

`isogaze run project.json` keeps the output of each stage in `project.json.stages` beside the manifest.

| Path | Content |
| --- | --- |
| `record.json` | Signature and content digest of each completed stage |
| `geometry/` | Copy of the geometry that the mesher read |
| `mesh/` | Mesh artifact and solver export |
| `case/` | Generated solver input and run script |
| `solve/` | Solution with fields, evidence, log and provenance |
| `verify/` | Verification report |

The store holds one result per stage. Going back to an earlier parameter value runs the stage again. Each stage is written to a temporary directory and moved into place, and the record is replaced atomically. One run at a time holds the lock. A directory with that name that is not a stage store is left unchanged. A first run that stops before it writes `record.json` leaves only the lock and temporary `staged-` entries, and the next run recovers that directory.

The digests detect damage. They do not prove who wrote a file, because anyone who can edit the store can also edit the record. The MCP tools refuse to write there. The store can be deleted at any time, and the next run rebuilds it. The manifest keeps the latest report under `latest_solve_verification`.

After `isogaze run` takes the lock, it replaces that report with an `unfinished-run` mark before it does anything else. Only a run that produces a report replaces the mark, so a refused, failed, cancelled or killed run never leaves an old pass as the current report. While the mark is there, `isogaze verify project.json` exits with 2 and `verify_report` returns `InvalidInput`. Neither falls back to the older `verification_report`. An unchanged run restores its report from the store.

## Proposal store

`project.json.proposals` beside the manifest holds one record for each design proposal and its decision. `isogaze run` finishes an interrupted approval after it takes the stage store lock and before it reads the design. Keep the directory with the project, because it is the record of who approved each change. [Design proposals](../agent/proposals.md)

## Mesh quality overrides

Mesh quality overrides are not part of the project. They live in the engineer's own state directory, so a copied project does not carry them. [Overrides](../pipeline/connectors.md#accept-a-mesh-that-fails-its-limits)

ParaView state import (MIG-01) is retired by [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md). P1 adds named immutable revisions, portable packages and supported state diff and merge. P2 extends to multi-user collaboration.
