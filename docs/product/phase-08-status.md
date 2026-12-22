# Phase 08 status

[Phase 08 plan](../../plans/08-design-loop-and-review.md) · [Persistence](../projects/persistence.md) · [Benchmarks](../quality/benchmarks.md) · [Phase 07 status](phase-07-status.md)

## 08C

08C adds core and pipeline project durability: sequenced project journaling with bounded 32-entry compaction, atomic checkpointing with prior snapshots and conflict detection against unjournaled writes, non-intrusive single-writer locks (`fcntl(F_GETLK)` on Unix), non-destructive autosave library APIs (<= 30 s), read-only safe-open that keeps readable parts usable when inputs are missing, candidate/fingerprint relinking with selective stage invalidation, and crash recovery for `isogaze run` and `isogaze agent serve` including safe orphaned Docker container and staging cleanup.

### Coverage of `persistence.md`

| Requirement from `docs/projects/persistence.md` | Status | Implementation | Proving test(s) |
| --- | --- | --- | --- |
| Versioned JSON manifest with schema validation before live graph construction | Pre-existing | `isogaze_core::project::PreviewProject` (`from_json`, `validate`) | `project::tests::round_trips_valid_project_json_and_rejects_bad_schema_or_paths`, `phase03_openfoam_workflow` |
| Keep optional assets and caches separable from source datasets | Pre-existing | `StageStore` (`<project>.stages/`), `ManifestExtensions` | `phase07_pipeline::a_change_reruns_only_the_stages_it_can_affect` |
| One writer holds a lock or application offers read-only/conflict flow | Added in 08C (CLI + core; proposals wired at merge; desktop open for 08B) | `isogaze_core::project_lock::ProjectLock` (`F_SETLK`/`F_GETLK` on Unix), applied to `isogaze run`, `save-project`, `verify --project`, `solve --project`, `accept-mesh`, `project relink/recover/checkpoint` | `project_lock::tests::single_writer_lock_blocks_concurrent_writer_and_recovers_on_drop`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot | Partly met (CLI manifest writers journaled; desktop saves open for 08B) | `isogaze_core::journal` (`append_edit`, `append_relink`, `checkpoint_atomic` with 32-entry compaction, `restore_prior_snapshot`), wired into `save-project`, `verify --project`, `solve --project`, `isogaze run`, `project relink/checkpoint` | `journal::tests::journals_checkpoints_replays_and_recovers_partial_tail`, `journal::tests::checkpoint_compacts_journal_to_bounded_history`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Sequence journal updates and validate replay | Added in 08C | `isogaze_core::journal::replay_journal` (monotonic sequence, hash chain, bounded 16 MiB read, manifest SHA-256, schema validation) | `journal::tests::corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded` |
| After interrupted writes recover through the last valid entry and report discarded partial writes | Added in 08C | `isogaze_core::journal::recover_journal` (only restores over missing/corrupt or exact pre-edit base manifest; reports `ManifestConflict` over newer unjournaled saves) | `journal::tests::recover_does_not_overwrite_newer_unjournaled_manifest_and_reports_conflict`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Keep unresolved sources and nodes visible | Added in 08C | `isogaze_core::safe_open::safe_open`, `isogaze_pipeline::durability::safe_open_pipeline_project` (`usable_parts`, `blocked_parts`, `InputResolution::Missing`) | `safe_open::tests::safe_open_keeps_manifest_usable_when_source_is_missing_and_finds_candidates`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Autosave uncommitted work according to B11 (<= 30 s, never silently replaces saved project) | Partly met (library API + CLI inspect/restore/discard; desktop wiring open for 08B) | `isogaze_core::autosave::AutosaveSession`, `inspect_autosave`, `load_autosave`, `discard_autosave` | `autosave::tests::autosave_respects_interval_and_never_overwrites_saved_manifest`, `phase08_durability::autosave_interval_and_non_destructive_restore` |
| Undo/redo replays project edits and does not undo external files already committed | Pre-existing (in-memory DAG in `isogaze-desktop`) + Added in 08C (journal replay) | `isogaze_core::journal::replay_to_sequence` | `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters | Added in 08C | `safe_open`, `safe_open_pipeline_project`, `isogaze project safe-open` | `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Resolve portable relative references first, then approved search roots and candidate fingerprints | Pre-existing (relative) + Added in 08C (search roots & candidate ranking) | `isogaze_core::relink::find_relink_candidates`, `safe_open` | `relink::tests::relinks_moved_source_by_fingerprint_and_requires_decision_on_change`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| If a source changed, ask before treating it as the prior input and invalidate derived caches | Added in 08C | `RelinkDecision`, `relink_pipeline_input`, `StageStore::invalidate_from` | `phase08_durability::relink_requires_decision_on_content_change_and_invalidates_only_affected_stages` |
| Case documents carry separate version (1 and 2); solve artifact stores `provenance.case` and `provenance.mesh_sha256` | Pre-existing | `isogaze_pipeline::case`, `solution.rs` | `case_document`, `external_mesh`, `phase07_pipeline` |
| Stage store atomic staging, lock, interrupted first-run recovery, `unfinished-run` mark | Pre-existing + Extended in 08C (owned run-dir name + lock-proven orphan container recovery) | `StageStore`, `Docker::recover_orphaned_staging`, `Pipeline::run` | `stage_store::tests::*`, `phase07_pipeline::a_run_recovers_from_an_interrupted_first_run`, `phase08_durability::real_sigkill_during_mesh_and_solve_cleans_containers_and_continues` |
| Preview migrations before replacing the active format and keep originals recoverable | Partly met (unsupported schema version refusal + `.prev.json` prior snapshot; no v2 manifest format exists yet) | `PreviewProject::from_json`, `prior_snapshot_path_for` | `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |

### Coverage of B11 faults

| B11 fault / criterion | Status | What is covered / open | Proving test(s) |
| --- | --- | --- | --- |
| No committed edit loss | Partly met | CLI manifest writers (`save-project`, `verify --project`, `solve --project`, `isogaze run`, `project relink/checkpoint`) are journaled and conflict-safe; desktop saves remain open for 08B | `journal::tests::*`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Autosave interval <= 30 s during edits without replacing saved project | Partly met | Core `AutosaveSession` and CLI `--status/--restore/--discard` tested; desktop interactive edit loop wiring remains open for 08B | `autosave::tests::autosave_respects_interval_and_never_overwrites_saved_manifest`, `phase08_durability::autosave_interval_and_non_destructive_restore` |
| Kill `isogaze run` (`SIGKILL`) during mesh and during solve | Met | Mesh kill fires when `docker start` begins for gmsh; solve kill waits until OpenFOAM writes `Time = 5` to `solver.log` (active mid-solve computation) before `SIGKILL`. Both verify `unfinished-run`, orphan container removal, staging cleanup, and clean continuation (reusing mesh after solve kill) | `phase08_durability::real_sigkill_during_mesh_and_solve_cleans_containers_and_continues`, `stage_store::tests::active_staging_rejects_absolute_parent_symlink_and_unowned_dirs`, `stage_store::tests::staging_without_lock_file_is_never_treated_as_abandoned`, `stage_store::tests::failed_docker_removal_preserves_staging_dir_and_returns_error` |
| Kill MCP client during a solve job | Met | Closes MCP stdio pipes as `docker start` begins for `solve_run`; verifies `isogaze agent serve` exits cleanly, removes container and staging dir, and writes no partial result | `phase08_durability::real_sigkill_of_mcp_client_and_mcp_server_during_solve` |
| Kill MCP server (`SIGKILL`) during a solve job | Met | Sends `SIGKILL` to `isogaze agent serve` as `docker start` begins for `solve_run`; verifies no partial output, `project recover --staging-root` removes orphan container and staging dir, and manifest stays intact | `phase08_durability::real_sigkill_of_mcp_client_and_mcp_server_during_solve` |
| Disk-full / write refusal | Met | Kernel `RLIMIT_FSIZE` (64 bytes), read-only directory, and injected `io::ErrorKind::StorageFull`; committed project intact and zero temp files left | `journal::tests::injected_disk_full_error_propagates_cleanly`, `phase08_durability::disk_refusal_via_rlimit_fsize_and_readonly_dir_preserves_committed_project` |
| Truncated and corrupted journal | Met | Truncated final line and corrupted final line discarded and reported; corrupted middle line refused with typed error while `.prev.json` remains intact | `journal::tests::corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Concurrent writer | Met | Non-intrusive `ProjectLock::inspect` (`F_GETLK`) reports `held_by_other` without disturbing writers; concurrent `checkpoint` / `run` / `save-project` / `verify --project` / `accept-mesh` refused with exit 6 | `project_lock::tests::single_writer_lock_blocks_concurrent_writer_and_recovers_on_drop`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Moved / changed input with selective stage invalidation | Met | Matching fingerprint invalidates 0 stages; changed `case` invalidates `case..verify` only; changed `geometry` invalidates all stages; refused without explicit `--accept-changed` | `phase08_durability::relink_requires_decision_on_content_change_and_invalidates_only_affected_stages` |
| Malformed input and unsupported schema versions | Met | Typed error and exit code 3 on unsupported schema version | `project::tests::round_trips_valid_project_json_and_rejects_bad_schema_or_paths`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Isolated adapter failure | Pre-existing | Covered in Phase 04 | `phase04_adapter_supervisor`, `phase04_formats_cli` |
| GPU init fallback | Pre-existing | Covered in Phase 04 | `isogaze_core::gpu` unit tests |
| 8-hour soak | **Not done** | Single-project 10-minute soak completed below; script supports `--duration 28800` | `tools/soak_b11.py` |

### Library API for desktop workbench (08B)

08C exposes durability primitives in `isogaze-core` and `isogaze-pipeline` without modifying `isogaze-desktop`:

- **Safe-open**:
  - `isogaze_core::safe_open::{safe_open, SafeOpenOptions, SafeOpenReport, InputResolution}`
  - `isogaze_pipeline::{safe_open_pipeline_project, PipelineSafeOpenReport}`
  - Validates manifest, journal, autosave, lock state (non-intrusively via `F_GETLK` on Unix), and pipeline descriptors (`mesh`, `case`, `geometry`) without starting any solver, script, plugin, or filter. Returns `usable_parts`, `blocked_parts`, `intact_stages`, `abandoned_containers`, and ranked `RelinkCandidate` lists. Does not apply any pending or approved proposals.
- **Autosave**:
  - `isogaze_core::autosave::{AutosaveSession, MAX_AUTOSAVE_INTERVAL, inspect_autosave, load_autosave, discard_autosave, AutosaveStatus, AutosaveRecord}`
  - Enforces interval <= 30 s, writes atomically to `<project>.autosave.json`, never modifies the saved manifest.
- **Relink**:
  - `isogaze_core::relink::{find_relink_candidates, relink_preview_source, RelinkCandidate, RelinkDecision, RelinkOutcome}`
  - `isogaze_pipeline::{relink_pipeline_input, PipelineInputKind, PipelineRelinkOutcome}`
  - Returns `ContentChangedRequiresDecision` with `affected_stages` when candidate content differs and `RelinkDecision::RequireMatchingFingerprint` is passed; invalidates only the affected stages in `StageStore` when `RelinkDecision::AcceptChangedContent` is chosen.
- **Journal, locks, and recovery**:
  - `isogaze_core::project_lock::{ProjectLock, LockState}`
  - `isogaze_core::journal::{append_edit, checkpoint_atomic, replay_journal, recover_journal, replay_to_sequence, restore_prior_snapshot, ManifestConflict, MAX_RETAINED_HISTORY, MAX_JOURNAL_BYTES}`
  - `isogaze_pipeline::{recover_pipeline_project, PipelineRecoveryReport, RecoveredStaging}`

### B11 soak run

- **Script**: `python3 tools/soak_b11.py --binary <path-to-isogaze> --duration <seconds>` (default `28800` s for 8 hours).
- **8-hour soak**: Not done.
- **10-minute single-project soak** (`--duration 600`, macOS arm64, debug binary, one project kept for the entire run):
  - Elapsed: `600.061 s`, `2,180` cycles, `0` failures
  - Operations: `2,180` atomic checkpoints (with 32-entry compaction), `2,180` truncated-tail journal recoveries, `2,180` autosave status/discard checks, `2,180` moved-source relinks, `4,360` safe-opens
  - Stability across 19 periodic samples (26.2 s to 572.5 s): journal stayed bounded at `44,445`–`44,563` bytes (~43.5 KiB), project directory stayed bounded at `64,557`–`64,679` bytes (~63.2 KiB), open FDs constant at `5`, `0` leftover temp files, child max RSS `14,155,776` bytes (~13.5 MiB), harness max RSS `21,168,128` bytes (~20.2 MiB)
  - Not covered by this soak: 8-hour duration, live Docker mesh/solve runs inside the soak loop, and desktop GUI interactive autosave loop.
