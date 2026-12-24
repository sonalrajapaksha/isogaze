# Durable projects

[Master §3.1](../../Master-Spec.md) · [Archived master §9](../archive/paraview-alternative-master-spec.md) · PROJ-01

The versioned JSON manifest stores stable IDs, pipeline stages, case documents, verification reports, agent scope, source references/fingerprints, selection, graph/operator versions, quality and precision, view and layout settings, time/camera/color/link state, annotations, export presets and provenance. Keep optional assets and caches separable from source datasets. Validate schema before live graph construction. One writer holds a lock or the application offers a read-only/conflict flow.

Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot. Sequence journal updates and validate replay. After interrupted writes recover through the last valid entry and report discarded partial writes. Keep unresolved sources and nodes visible. Autosave uncommitted work according to B11. Undo/redo replays project edits and does not undo external files already committed.

On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters. Resolve portable relative references first, then approved search roots and candidate fingerprints. If a source changed, ask before treating it as the prior input and invalidate derived caches. Preview migrations before replacing the active format and keep originals recoverable. Test changed source, disk-full, crash before/after commit, concurrent writer, missing plugin and older/newer schema.

Case documents carry their own version, separate from the manifest schema. Readers accept versions 1 and 2 and refuse others by name. A solve artifact stores the exact case document of either version under `provenance.case`. For a version 2 case it also stores `provenance.mesh_sha256`, the digest of the source mesh, because the document names regions without identifying the mesh. A version 1 artifact has no such field. [Case document](../pipeline/connectors.md#case-document)

## Imported mesh projects

Projects saved from native mesh or VTK-adapter readers use manifest schema 2. Schema 1 is still used for existing VTU, PVD and solved case projects. A reader that only supports schema 1 refuses schema 2 as a newer version. Schema 2 records the source path relative to the project, the reader and format, and the selected frame. For VTM, the desktop shows one leaf at a time and the project records that leaf's index path, name when present, and file reference from the collection. After a reorder, the original name and file must identify a single leaf if its old index has changed. A VTK-adapter selection records its catalog block name and index when present, and its physical time. The project cannot supply adapter paths, executable names, field projections, or free-form VTK options.

The fingerprint covers the standalone input, the selected VTM manifest and leaf, or the parallel VTK manifest and validated pieces. For OpenFOAM it covers the case marker, regular files under `constant`, `system`, numeric time directories and `processorN` directories. Paths within the case and lengths delimit the content. Isogaze bounds the scan to 32,768 entries, 32 directory levels and 4 GiB of file bytes. The case fingerprint ignores files alongside those input trees, including the project and its journal. Symbolic links in the scanned trees are refused.

The adapter also records the digest of its bounded decoded output. This detects output changes caused by files referenced by readers such as XDMF. The metadata-only check compares the file fingerprint. The desktop and headless project runs compare the decoded output as well, so a different VTK release can report a change if it writes different VTU bytes.

If the source moved, the desktop asks for the new location and checks the fingerprint before relinking. You can also run `isogaze project relink project.json --input source --target /path/to/the/moved/file`. Choose to accept changed content only if you intend to use the replacement dataset. Save, close prompts, autosave and recovery use the same project journal as for other datasets.

While a dataset is open, the desktop checks its source file in the background. It also watches PVD frames, the selected VTM leaf, parallel VTK pieces, and the OpenFOAM case inputs described above. If a watched item moves or changes, the desktop warns and keeps the last loaded data on screen. Reopen the source to read the new data. Additional files opened internally by compatibility readers such as XDMF are checked through the decoded fingerprint when reopening a saved project.

## Projects with a product model

The first requirement, assumption or claim moves the manifest to schema 3 and keeps the old file as `project.json.schema-1.json` or `project.json.schema-2.json`. The source rules of schemas 1 and 2 still apply. If a workbench that opened the project earlier saves it, the entries on disk stay. [Product model](../pipeline/product-model.md)

## Dataset hash

The SHA-256 of an open dataset belongs to the values that were read. Isogaze compares the size, times and identity of each file before and after it hashes and reads the dataset. For a `.pvd` collection this covers the collection and every frame. If a file changed, Isogaze reads again, three times at most, and then refuses with a message that names the dataset. A project run and an export report the hash of the dataset that they read.

On Windows the check uses only the size and times. A program that replaces a file and keeps all of these is not detected there.

## Stage store

`isogaze run project.json` keeps the output of each stage in `project.json.stages` beside the manifest.

| Path | Content |
| --- | --- |
| `record.json` | Signature and content digest of each completed stage |
| `inputs.json` | SHA-256 of the mesh request and the case that the last completed run read, and of the `record.json` that it belongs to |
| `geometry/` | Copy of the geometry that the mesher read |
| `mesh/` | Mesh artifact and solver export |
| `case/` | Generated solver input and run script |
| `solve/` | Solution with fields, evidence, log and provenance |
| `verify/` | Verification report |

The store holds one result per stage. Going back to an earlier parameter value runs the stage again. Each stage is written to a temporary directory and moved into place, and the record is replaced atomically. One run at a time holds the lock. A directory with that name that is not a stage store is left unchanged. A first run that stops before it writes `record.json` leaves only the lock and temporary `staged-` entries, and the next run recovers that directory.

The digests detect damage. They do not prove who wrote a file, because anyone who can edit the store can also edit the record. The MCP tools refuse to write there. The store can be deleted at any time, and the next run rebuilds it. The manifest keeps the latest report under `latest_solve_verification`.

After `isogaze run` takes the lock, it replaces that report with an `unfinished-run` mark before it does anything else. Only a run that produces a report replaces the mark, so a refused, failed, cancelled or killed run never leaves an old pass as the current report. While the mark is there, `isogaze verify project.json` exits with 2 and `verify_report` returns `InvalidInput`. Neither falls back to the older `verification_report`. An unchanged run restores its report from the store.

### Moved inputs

`isogaze project relink` keeps the stored stages only if the linked file has the same content as the file it replaces. If the old file is missing, Isogaze compares with the stage store: with the copy in `geometry/`, or with the SHA-256 in `inputs.json`.

`inputs.json` counts only while `record.json` is the one it names, so a later partial run or a removed stage makes it invalid. A SHA-256 from before an approved proposal does not count either, even if the approval was interrupted. A project from an older version has no `inputs.json` until its next completed run.

A mesh request names its geometry relative to its own directory. Relink therefore also compares the geometry at the new place with the copy in `geometry/`, or with the geometry beside the old request if there is no accepted copy. If the geometry differs or is missing, the mesh request counts as changed, even if its own content is the same.

Without a proven SHA-256, relink says so, does not link the file and exits with 6. With `--accept-changed` it links the file and removes the stages that the input affects.

## Proposal store

`project.json.proposals` beside the manifest holds one record for each design proposal and its decision. `isogaze run`, `isogaze project recover`, a relink and the next decision finish an interrupted approval before they use the design. Keep the directory with the project, because it is the record of who approved each change. [Design proposals](../agent/proposals.md)

## Recovery and locks

A command that writes the manifest takes the project lock, then the stage store lock, then the proposal store lock. It never waits for the first two. If another process holds one, the command is refused. Only the agent tools `verify_run` and `solve_run` wait, for up to 3 seconds. [Agent interface](../agent/interface.md#phase-06-verification-tools)

| File beside `project.json` | Content |
| --- | --- |
| `.lock` | Lock of the writer. The file stays when nobody holds it |
| `.lock.holder` | Process ID and start time of the writer. Safe-open looks only at this file, so it cannot make a writer fail |
| `.lock.writer` | Windows only. Holds the process ID and start time, because Windows does not let anyone read a locked file |
| `.journal.jsonl` | The last 32 versions of the manifest, each with a digest of the entry before it |
| `.prev.json` | The manifest before the last change. A run that follows an unfinished run keeps the version from before the unfinished one |
| `.autosave.json` | Unsaved work |
| `.schema-1.json`, `.schema-2.json` | The manifest before its first product model entry. A different one gets a new name |
| `.damaged.json` | An unreadable manifest that `isogaze project recover` replaced. A different one gets a new name, such as `.damaged-2.json` |

MCP tools refuse to write to these names.

A link to `project.json` leads to one project: Isogaze finds the real file first and uses the records beside it. The records themselves must be regular files. If a lock, a journal, an autosave, a kept manifest, a proposal record or a stage store record is a link, a hard link or another kind of file, the command stops, names it and leaves its target unchanged. On Windows a hard link is not detected.

If a command stops with "Run `isogaze project recover` first", the journal holds an edit that is not in the manifest, or ends in a partial entry. Recovery completes the edit or removes the partial entry, then adds a checkpoint, so the same edit cannot return later. If the manifest was edited in between, recovery reports the status `conflict`, leaves the manifest unchanged and exits with 6. `isogaze project checkpoint` then keeps the manifest as it is and drops the waiting edit.

`isogaze project recover` also finishes an interrupted approval and removes the containers and temporary files of a killed run. If one of these steps fails, recovery still tries the others. It then prints what it did with the status `incomplete`, lists the errors under `failures` and exits with the code of the first one.

`project.json.stages/active-staging.json` names the directory of a killed run until everything in it is removed. It also names the temporary directory that the run used. Isogaze only compares that path and never deletes through it. If the current temporary directory is another one, recovery stops and asks you to set `TMPDIR`.

`isogaze project safe-open` changes nothing. It shows waiting edits, partial entries, unsaved work, interrupted approvals, unreadable proposal records and abandoned containers. If the manifest itself is unreadable, it says whether `isogaze project recover` can restore it.

After a rename, Isogaze syncs the file and its directory. A power failure can still lose the last change if the disk ignores a sync, and on Windows, where the directory is not synced. A manifest that is older than the last checkpoint is not reported. No test cuts the power.

If a file was replaced but the sync of its directory failed, the error says that the file already holds the new content. The command still finishes the steps that belong to it, such as the checkpoint, and then exits with an error. Do not read it as "not saved". Check the disk, then save again.

`isogaze agent serve`, `isogaze solve` and `isogaze mesh` do not record their temporary directories. After a kill, run `isogaze project recover project.json --staging-root <directory>` with the directory that holds the `isogaze-solve-` or `isogaze-mesh-` directory.

The desktop uses the same lock and journal as the CLI. See [Saving from the desktop](../product/phase-08-status.md#saving-from-the-desktop).

## Mesh quality overrides

Mesh quality overrides are not part of the project. They live in the engineer's own state directory, so a copied project does not carry them. [Overrides](../pipeline/connectors.md#accept-a-mesh-that-fails-its-limits)

ParaView state import (MIG-01) is retired by [ADR 0002](../architecture/decisions/0002-local-agentic-simulation-platform.md). P1 adds named immutable revisions, portable packages and supported state diff and merge. P2 extends to multi-user collaboration.
