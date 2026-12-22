# Phase 08 status

[Phase 08 plan](../../plans/08-design-loop-and-review.md) · [Persistence](../projects/persistence.md) · [Benchmarks](../quality/benchmarks.md) · [Phase 07 status](phase-07-status.md)

## 08C

08C completes pipeline project durability: sequenced project journaling with atomic checkpointing and prior snapshots, single-writer locks, non-destructive autosave (<= 30 s), read-only safe-open that keeps readable parts usable when inputs are missing, candidate/fingerprint relinking with selective stage invalidation, and crash recovery for `isogaze run` and `isogaze agent serve` including orphaned Docker container and staging cleanup.

### Coverage of `persistence.md`

| Requirement from `docs/projects/persistence.md` | Status | Implementation | Proving test(s) |
| --- | --- | --- | --- |
| Versioned JSON manifest with schema validation before live graph construction | Pre-existing | `isogaze_core::project::PreviewProject` (`from_json`, `validate`) | `project::tests::round_trips_valid_project_json_and_rejects_bad_schema_or_paths`, `phase03_openfoam_workflow` |
| Keep optional assets and caches separable from source datasets | Pre-existing | `StageStore` (`<project>.stages/`), `ManifestExtensions` | `phase07_pipeline::a_change_reruns_only_the_stages_it_can_affect` |
| One writer holds a lock or application offers read-only/conflict flow | Added in 08C | `isogaze_core::project_lock::ProjectLock`, `LockState`, `isogaze run` lock acquisition | `project_lock::tests::single_writer_lock_blocks_concurrent_writer_and_recovers_on_drop`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot | Added in 08C | `isogaze_core::journal` (`append_edit`, `append_relink`, `checkpoint_atomic`, `restore_prior_snapshot`) | `journal::tests::journals_checkpoints_replays_and_recovers_partial_tail`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Sequence journal updates and validate replay | Added in 08C | `isogaze_core::journal::replay_journal` (monotonic sequence, hash chain, manifest SHA-256, schema validation) | `journal::tests::corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded` |
| After interrupted writes recover through the last valid entry and report discarded partial writes | Added in 08C | `isogaze_core::journal::recover_journal`, `DiscardedTail`, `isogaze project recover` | `journal::tests::journals_checkpoints_replays_and_recovers_partial_tail`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Keep unresolved sources and nodes visible | Added in 08C | `isogaze_core::safe_open::safe_open`, `isogaze_pipeline::durability::safe_open_pipeline_project` (`usable_parts`, `blocked_parts`, `InputResolution::Missing`) | `safe_open::tests::safe_open_keeps_manifest_usable_when_source_is_missing_and_finds_candidates`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Autosave uncommitted work according to B11 (<= 30 s, never silently replaces saved project) | Added in 08C | `isogaze_core::autosave::AutosaveSession`, `inspect_autosave`, `load_autosave`, `discard_autosave` | `autosave::tests::autosave_respects_interval_and_never_overwrites_saved_manifest`, `phase08_durability::autosave_interval_and_non_destructive_restore` |
| Undo/redo replays project edits and does not undo external files already committed | Pre-existing (in-memory DAG in `isogaze-desktop`) + Added in 08C (journal replay) | `isogaze_core::journal::replay_to_sequence` | `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters | Added in 08C | `safe_open`, `safe_open_pipeline_project`, `isogaze project safe-open` | `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Resolve portable relative references first, then approved search roots and candidate fingerprints | Pre-existing (relative) + Added in 08C (search roots & candidate ranking) | `isogaze_core::relink::find_relink_candidates`, `safe_open` | `relink::tests::relinks_moved_source_by_fingerprint_and_requires_decision_on_change`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| If a source changed, ask before treating it as the prior input and invalidate derived caches | Added in 08C | `RelinkDecision`, `relink_pipeline_input`, `StageStore::invalidate_from` | `phase08_durability::relink_requires_decision_on_content_change_and_invalidates_only_affected_stages` |
| Case documents carry separate version (1 and 2); solve artifact stores `provenance.case` and `provenance.mesh_sha256` | Pre-existing | `isogaze_pipeline::case`, `solution.rs` | `case_document`, `external_mesh`, `phase07_pipeline` |
| Stage store atomic staging, lock, interrupted first-run recovery, `unfinished-run` mark | Pre-existing + Extended in 08C (container staging inside store & orphan container recovery) | `StageStore`, `Docker::recover_orphaned_staging`, `Pipeline::run` | `stage_store::tests::*`, `phase07_pipeline::a_run_recovers_from_an_interrupted_first_run`, `phase08_durability::real_sigkill_during_mesh_and_solve_cleans_containers_and_continues` |
| Preview migrations before replacing the active format and keep originals recoverable | Partial (schema version refusal + `.prev.json` prior snapshot; no v2 manifest format exists yet) | `PreviewProject::from_json`, `prior_snapshot_path_for` | `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |

### Coverage of B11 faults

| B11 fault / criterion | Status | Proving test(s) |
| --- | --- | --- |
| No committed edit loss | Met | `journal::tests::journals_checkpoints_replays_and_recovers_partial_tail`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Autosave interval <= 30 s during edits without replacing saved project | Met | `autosave::tests::autosave_respects_interval_and_never_overwrites_saved_manifest`, `phase08_durability::autosave_interval_and_non_destructive_restore` |
| Kill `isogaze run` (`SIGKILL`) during mesh and during solve | Met | `phase08_durability::real_sigkill_during_mesh_and_solve_cleans_containers_and_continues` |
| Kill MCP client during a solve job | Met | `phase08_durability::real_sigkill_of_mcp_client_and_mcp_server_during_solve` |
| Kill MCP server (`SIGKILL`) during a solve job | Met | `phase08_durability::real_sigkill_of_mcp_client_and_mcp_server_during_solve` |
| Disk-full / write refusal (kernel `RLIMIT_FSIZE`, read-only directory, injected `StorageFull`) | Met | `journal::tests::injected_disk_full_error_propagates_cleanly`, `phase08_durability::disk_refusal_via_rlimit_fsize_and_readonly_dir_preserves_committed_project` |
| Truncated and corrupted journal | Met | `journal::tests::corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| Concurrent writer | Met | `project_lock::tests::single_writer_lock_blocks_concurrent_writer_and_recovers_on_drop`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Moved / changed input with selective stage invalidation | Met | `phase08_durability::relink_requires_decision_on_content_change_and_invalidates_only_affected_stages` |
| Malformed input and unsupported schema versions | Met | `project::tests::round_trips_valid_project_json_and_rejects_bad_schema_or_paths`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Isolated adapter failure | Pre-existing | `phase04_adapter_supervisor`, `phase04_formats_cli` |
| GPU init fallback | Pre-existing | `isogaze_core::gpu` unit tests |
| 8-hour soak | **Not done** (10-minute soak run recorded below; script supports `--duration 28800`) | `tools/soak_b11.py` |

### Library API for desktop workbench (08B)

08C exposes durability primitives in `isogaze-core` and `isogaze-pipeline` without modifying `isogaze-desktop`:

- **Safe-open**:
  - `isogaze_core::safe_open::{safe_open, SafeOpenOptions, SafeOpenReport, InputResolution}`
  - `isogaze_pipeline::{safe_open_pipeline_project, PipelineSafeOpenReport}`
  - Validates manifest, journal, autosave, lock state, and pipeline descriptors (`mesh`, `case`, `geometry`) without starting any solver, script, plugin, or filter. Returns `usable_parts`, `blocked_parts`, `intact_stages`, `abandoned_containers`, and ranked `RelinkCandidate` lists. Does not apply any pending or approved proposals.
- **Autosave**:
  - `isogaze_core::autosave::{AutosaveSession, MAX_AUTOSAVE_INTERVAL, inspect_autosave, load_autosave, discard_autosave, AutosaveStatus, AutosaveRecord}`
  - Enforces interval <= 30 s, writes atomically to `<project>.autosave.json`, never modifies the saved manifest.
- **Relink**:
  - `isogaze_core::relink::{find_relink_candidates, relink_preview_source, RelinkCandidate, RelinkDecision, RelinkOutcome}`
  - `isogaze_pipeline::{relink_pipeline_input, PipelineInputKind, PipelineRelinkOutcome}`
  - Returns `ContentChangedRequiresDecision` with `affected_stages` when candidate content differs and `RelinkDecision::RequireMatchingFingerprint` is passed; invalidates only the affected stages in `StageStore` when `RelinkDecision::AcceptChangedContent` is chosen.
- **Journal, locks, and recovery**:
  - `isogaze_core::project_lock::{ProjectLock, LockState}`
  - `isogaze_core::journal::{append_edit, checkpoint_atomic, replay_journal, recover_journal, replay_to_sequence, restore_prior_snapshot}`
  - `isogaze_pipeline::{recover_pipeline_project, PipelineRecoveryReport, RecoveredStaging}`

### B11 soak run

- **Script**: `python3 tools/soak_b11.py --binary target/debug/isogaze --duration <seconds>` (default `28800` s for 8 hours).
- **8-hour soak**: Not done.
- **10-minute soak** (`--duration 600`, macOS arm64, debug binary):
  - Elapsed: `600.178 s`, `1,528` cycles, `0` failures
  - Operations: `1,528` atomic checkpoints, `1,528` truncated-tail journal recoveries, `1,528` moved-source relinks, `3,056` safe-opens
  - Resource bounds: `0` leftover temp files, max open FDs `5`, max project dir size `215,144` bytes, child max RSS `14,548,992` bytes (~13.9 MiB), harness max RSS `19,152,896` bytes (~18.3 MiB)
