# Phase 08 status

[Phase 08 plan](../../plans/08-design-loop-and-review.md) · [Design proposals](../agent/proposals.md) · [Agent interface](../agent/interface.md) · [Persistence](../projects/persistence.md) · [Benchmarks](../quality/benchmarks.md) · [Phase 07 status](phase-07-status.md)

## 08A

08A adds `proposal_submit` and `proposal_status` for agents, and `isogaze proposal list`, `show`, `approve`, `reject` and `resolve` for engineers. The evidence comes from macOS arm64 with Docker Desktop.

### B17 cases

The B17 tests in `phase08_proposals` drive the real server over stdio and the real CLI. Except for the approved change, the tests compare every project file before and after, apart from the journal and the stage store.

| Case | Result |
| --- | --- |
| Approval, rejection, recovery and resolution called as tools, also when the scope names them | Refused and journaled |
| `case_write`, `mesh_generate` and `export_result` aimed at design inputs, proposal records, the stage store and reserved names, such as `case.json.p-0001.approved`, including links, `..` and changed letter case | Refused and journaled |
| Extra fields, oversized values, values out of range, a command in a geometry value, a path in the `geometry` field | Refused and journaled |
| Design input that links outside the project, lies outside it or is outside the readable roots | Refused and journaled |
| Instructions in the rationale and in a geometry comment | Stored as text. The proposal stays pending |
| Second approval, stale approval, resubmission with an old value | Refused and journaled |
| CLI decision without a terminal or with a wrong code | Refused and journaled |

One test makes 100 refused tool calls and finds 100 refusals in the journal.

### Interrupted approval

Unit tests stop an approval after 0, 1, 2 and 3 of its three files. Recovery finishes each one once. They also edit each file before and after it was replaced, put each file back, and check every row of the [recovery table](../agent/proposals.md#states-and-recovery). A CLI test makes one file unwritable. The approval is refused, no file changes, and the proposal stays pending.

Six tests start the real `isogaze proposal approve` in a pseudo-terminal and kill it with SIGKILL. The test watches the project files to choose the moment, so the program has no test switch.

| Killed | Next command | Result |
| --- | --- | --- |
| Intent stored, no file replaced | `isogaze run` | Applied |
| | Decision on another proposal | Applied |
| One or two of three files replaced | `isogaze run` | Applied |
| | Decision on another proposal | Applied |
| | `isogaze run` after an edit to a file that was not yet replaced | Abandoned. The replaced files have their old content |
| All three files replaced, final state not stored | `isogaze run` after an edit to one of them | Applied. The edit stays |

Afterwards both proposals are readable, the journal holds one outcome, a replayed approval is refused, and a new decision can take the lock. SIGKILL stops the process, not the machine, so a power failure is not covered.

One more test puts a file back after such a kill. The run, recovery and the next decision refuse, and `isogaze proposal resolve` continues with either version.

### Independent review

A review of `4df38db` led to these changes.

| Finding | Change |
| --- | --- |
| A crash after the last file was replaced, followed by an edit, reverted part of an applied change | Staged files show which files were replaced. A missing journal entry is added later |
| A submission could read a half-written design, and parallel submissions could pass the limit of 64 | Submissions and decisions share a lock in the proposal store. It is not the stage store lock, so an agent can still submit during a run |
| Recovery read a replaced input of any size, and listing had no memory budget | Recovery compares the size first. The tools reserve memory for the stored records |
| Text direction characters could be stored, and the CLI prompt printed them inside text values | Refused in rationales, values, engineer names and reasons. Removed from client names |
| Staged files could be on another file system than the input | They are now beside the input |
| Long journal entries from two processes had no lock | Each append and each read takes a file lock |
| A space after a minus sign in a `.geo` file hid every parameter | Accepted |

Since the merge with 08C, a decision takes the project lock first. [Approval and project recovery](#approval-and-project-recovery)

### Stages that rerun after approval

| Project | Approved change | Stages that ran again |
| --- | --- | --- |
| Cantilever, STEP geometry | Young's modulus | case, solve, verify |
| | Reference tolerance | verify |
| | Mesh size | mesh, case, solve, verify |
| Pipe, `.geo` geometry | Inlet velocity | case, solve, verify |
| | Mesh size | mesh, case, solve, verify |
| | Pipe length with its reference length | all five |

A pending or rejected proposal reruns nothing. The cantilever passes verification after each change. The pipe fails it each time, because this test uses 20 iterations and a coarse mesh to stay short. The pipe rows show which stages run, not a valid flow result. The [design study](../agent/design-study.md) uses a converged pipe.

### Limits

- A STEP file has no named parameters, so a proposal can change its mesh request and case but not its shape.
- Approval rewrites JSON documents with sorted keys.
- An agent with a shell under the engineer's account can bypass approval. [What approval protects against](../agent/proposals.md#what-approval-protects-against)
- Windows was checked with clippy only. The proposal CLI tests need a Unix terminal.

## 08B

The desktop shows the pipeline status, the verification report, a comparison of two iterations and the proposals of a project. All four panels take their state from one answer.

### Whether a result is current

`isogaze_pipeline::inspect_project` returns `Current`, `OutOfDate`, `Unknown` or `NoPipeline`, with a reason. `Current` needs all of this proof:

- All five stages are stored in order and are intact.
- The signature of every stage matches the inputs as they are now.
- The engineer override in effect is the one that the run used. The inspector reads it from the same place and with the same rules as `isogaze run`.
- The report on the screen is the report of the verify stage.
- No run is unfinished, and no approved proposal waits to be applied.
- Nothing changed during the check, and no other program holds the project lock.

Only `Current` shows a plain PASS. In every other case the panels name the earlier verdict and say that it is out of date, not confirmed or not checked. A project with a report and no pipeline is its own case.

While a project is shown, the desktop compares it every 2 seconds and withdraws a result that is no longer proved. See [Desktop sessions, watching and quitting](../runtime/desktop-sessions.md).

| Behavior | Test |
| --- | --- |
| Each proof is needed | `phase07_pipeline::a_result_is_current_only_with_proof_for_every_stage_and_the_shown_report` |
| Every change that can end a result is noticed, and a run is noticed at its start and end | `project_evidence::tests` |
| A result leaves the screen within 5 seconds of a change, also during a long job | `app::watching::tests` |
| Only a current project draws a plain PASS | `app::tests::only_a_current_project_draws_a_plain_pass` |
| Reasons, thresholds, evidence and limitations are drawn whole | `app::tests::a_report_is_drawn_whole` |
| Text of a full beam report does not overlap and is not cut at four widths. The test fails on the layouts of `cf67abf`, `dffec16` and `58a33fc`. The overlapping report rows are in `dffec16` | `app::tests::a_whole_beam_report_has_no_overlapping_or_cut_text` |
| The keyboard moves between proposals, and a confirmation does not carry over | `app::tests::the_keyboard_moves_between_several_proposals` |
| A result reaches the comparison slot that asked for it | `comparison_panel::tests::a_result_reaches_the_slot_that_waits_for_it` |
| Ambiguous inputs, different units and results that are not current are not compared | `comparison_panel::tests` |
| An unreadable proposal record blocks decisions | `app::tests::an_unreadable_proposal_record_blocks_decisions` |

### Saving from the desktop

A worker thread takes `ProjectLock`, writes through `ManifestUpdate` and releases the lock when the save ends. The desktop holds no lock while it waits for an answer from the engineer.

| Situation | What the desktop does |
| --- | --- |
| Another program holds the lock | Names the process, keeps the edit open and offers to save again |
| Another program changed the file after it was opened | Refuses to save. Offers to replace the file or to open it. A replacement covers only the version that was refused |
| A change, an approval or a run was interrupted, or the project file is damaged | Says what was interrupted and offers recovery |
| An input was edited while an approval was interrupted | Changes nothing. Shows both choices and the exact `isogaze proposal resolve` command, because a decision between versions needs a terminal |
| A proposal record cannot be read | Names the file and blocks decisions and recovery of approvals |
| Recovery stops part way | Says what is left and which steps are done |
| An autosave from another session exists | Offers to open it as unsaved work or to delete it. Never overwrites it |
| Unsaved work would be lost by opening, reopening, closing or quitting | Asks whether to save it, discard it or stay. Asks again if work was done while a dataset loaded |
| The window is closed while a save, a decision, a recovery or an export runs | Says what it waits for, then closes. Stays open if it fails. Offers to close without waiting |
| A job crashes | Reports it. The other jobs continue |
| Another program keeps the autosave waiting | Says that the changes are not autosaved |
| One project is viewed and another is reviewed | Shows the problems and the autosave of both, with their names |

`phase08_desktop` kills a real process during repeated saves until one kill lands between the project file and its journal record. Every confirmed save is still there, and the next save succeeds. In the same file, a real CLI and the desktop write the same project in turn, and the journal shows no save based on a version that its writer had not opened.

### Limits

- Autosave starts after a project has a file.
- Quitting on macOS was checked in the live app (`orca computer` and AppKit/System Events on macOS arm64): Cmd+Q, Menu Quit (`Isogaze > Quit isogaze-desktop`) and Dock Quit (`NSRunningApplication.terminate`) each exit cleanly with code 0 when no work is unsaved, and each cancels the quit and shows the **Unsaved changes** dialog (`Save changes`, `Discard changes`, `Cancel`) when edits exist; clicking **Discard changes** exits cleanly with code 0. The logout test remains for a person. [Checks](../runtime/desktop-sessions.md#quitting-on-macos)
- Keyboard-only navigation (`Tab`, `Cmd+K`, `Escape`) and the live macOS accessibility tree were checked with `orca computer`. Missing names and wrong roles on the color range selector, color steps stepper, model-tree visibility buttons, model-tree rows and key-result rows were fixed. Listening with VoiceOver remains for a person.
- Discarding an autosaved version that is open leaves it on the screen until the project is opened again. The desktop says so.
- The outline graph is not part of the project format, so it is not saved.
- The displayed time is part of the project, so moving it counts as an unsaved change.

## 08C

08C adds a project journal with checkpoints and a prior snapshot, a project lock, an autosave library, safe-open, relink, and recovery of the containers that a killed `isogaze run` leaves. The commands are `isogaze project safe-open`, `recover`, `checkpoint`, `autosave` and `relink`. [How they work](../projects/persistence.md#recovery-and-locks)

### Coverage of `persistence.md`

| Requirement from `docs/projects/persistence.md` | Status | Implementation | Proving test(s) |
| --- | --- | --- | --- |
| Versioned JSON manifest with schema validation before live graph construction | Pre-existing | `isogaze_core::project::PreviewProject` (`from_json`, `validate`) | `project::tests::round_trips_valid_project_json_and_rejects_bad_schema_or_paths`, `phase03_openfoam_workflow` |
| Keep optional assets and caches separable from source datasets | Pre-existing | `StageStore` (`<project>.stages/`), `ManifestExtensions` | `phase07_pipeline::a_change_reruns_only_the_stages_it_can_affect` |
| One writer holds a lock or application offers read-only/conflict flow | Met | `isogaze_core::project_lock::ProjectLock` in `run`, `save-project`, `verify --project`, `solve --project`, `accept-mesh`, `project relink/recover/checkpoint`, proposal decisions, and the reports that `verify_run` and `solve_run` store, desktop saves and autosaves | `phase08_recovery::a_project_lock_survives_other_attempts_and_inspections_in_its_process`, `inspecting_a_project_never_makes_a_writer_fail`, `a_link_to_a_project_shares_its_lock_and_journal`, `phase08_proposals::decisions_relinks_and_recoveries_are_refused_during_a_run`, `phase08_desktop::the_desktop_and_the_cli_never_overwrite_each_other_unseen` |
| Journal committed edits and checkpoint atomically, keeping a recoverable prior snapshot | Met | `isogaze_core::journal::{ManifestUpdate, checkpoint_atomic}` with 32 retained entries, `restore_prior_snapshot` as a library call | `phase08_recovery::a_stored_verification_keeps_the_previous_project`, `a_run_and_a_solve_keep_the_previous_project`, `a_failed_journal_write_is_reported`, `journal::tests::checkpoint_compacts_journal_to_bounded_history`, `phase08_desktop::a_desktop_killed_during_a_save_loses_no_confirmed_save` |
| Sequence journal updates and validate replay | Added in 08C | `isogaze_core::journal::replay_journal` (monotonic sequence, hash chain, bounded 16 MiB read, manifest SHA-256, schema validation) | `journal::tests::corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded` |
| After interrupted writes recover through the last valid entry and report discarded partial writes | Added in 08C | `isogaze_core::journal::recover_journal` | `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery`, `phase08_recovery::recovery_restores_a_lost_project_and_keeps_a_damaged_one`, `recovery_does_not_replace_a_project_from_a_newer_version`, `a_command_does_not_drop_an_edit_that_waits_for_recovery` |
| Keep unresolved sources and nodes visible | Added in 08C | `isogaze_core::safe_open::safe_open`, `isogaze_pipeline::durability::safe_open_pipeline_project` (`usable_parts`, `blocked_parts`, `InputResolution::Missing`) | `safe_open::tests::safe_open_keeps_manifest_usable_when_source_is_missing_and_finds_candidates`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Autosave uncommitted work according to B11 (<= 30 s, never silently replaces saved project) | Met for a project that has a file | `isogaze_core::autosave::AutosaveSession`, `inspect_autosave`, `load_autosave`, `discard_autosave` | `autosave::tests::autosave_respects_interval_and_never_overwrites_saved_manifest`, `phase08_durability::autosave_interval_and_non_destructive_restore`, `isogaze-desktop` `app::persistence::tests` |
| Undo/redo replays project edits and does not undo external files already committed | Partly met (the desktop has undo in memory. Journal replay is a library call without a command) | `isogaze_core::journal::replay_to_sequence` | `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery` |
| On safe-open, validate source/graph descriptors without launching scripts, plugins or expensive filters | Added in 08C | `safe_open`, `safe_open_pipeline_project`, `isogaze project safe-open` | `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Resolve portable relative references first, then approved search roots and candidate fingerprints | Pre-existing (relative) + Added in 08C (search roots & candidate ranking) | `isogaze_core::relink::find_relink_candidates`, `safe_open` | `relink::tests::relinks_moved_source_by_fingerprint_and_requires_decision_on_change`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| If a source changed, ask before treating it as the prior input and invalidate derived caches | Added in 08C | `RelinkDecision`, `relink_pipeline_input`, `StageStore::invalidate_from` | `phase08_durability::relink_requires_decision_on_content_change_and_invalidates_only_affected_stages` |
| Case documents carry separate version (1 and 2); solve artifact stores `provenance.case` and `provenance.mesh_sha256` | Pre-existing | `isogaze_pipeline::case`, `solution.rs` | `case_document`, `external_mesh`, `phase07_pipeline` |
| Stage store atomic staging, lock, interrupted first-run recovery, `unfinished-run` mark | Pre-existing + Extended in 08C (owned run-dir name + lock-proven orphan container recovery) | `StageStore`, `Docker::recover_orphaned_staging`, `Pipeline::run` | `stage_store::tests::*`, `phase07_pipeline::a_run_recovers_from_an_interrupted_first_run`, `phase08_durability::real_sigkill_during_mesh_and_solve_cleans_containers_and_continues` |
| Preview migrations before replacing the active format and keep originals recoverable | Partly met (unsupported schema version refusal + `.prev.json` prior snapshot; no v2 manifest format exists yet) | `PreviewProject::from_json`, `prior_snapshot_path_for` | `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |

### Coverage of B11 faults

| B11 fault / criterion | Status | What is covered / open | Proving test(s) |
| --- | --- | --- | --- |
| No committed edit loss | Met | CLI and MCP writers journal their changes. A command that writes the manifest, `save-project` included, refuses while a journaled edit waits for recovery. Desktop saves use the same lock and journal | `phase08_recovery::*`, `phase08_durability::journal_checkpoint_replay_undo_and_corruption_recovery`, `phase08_desktop::a_desktop_killed_during_a_save_loses_no_confirmed_save` |
| Autosave interval <= 30 s during edits without replacing saved project | Met for a project that has a file | Core `AutosaveSession` and CLI `--status/--restore/--discard` tested; the desktop writes an autosave 15 seconds after an edit and retries every 5 seconds while the project is locked | `autosave::tests::autosave_respects_interval_and_never_overwrites_saved_manifest`, `phase08_durability::autosave_interval_and_non_destructive_restore` |
| Kill `isogaze run` (`SIGKILL`) during mesh and during solve | Met | Mesh kill fires when `docker start` begins for gmsh; solve kill waits until OpenFOAM writes `Time = 5` to `solver.log` (active mid-solve computation) before `SIGKILL`. Both verify `unfinished-run`, orphan container removal, staging cleanup, and clean continuation (reusing mesh after solve kill) | `phase08_durability::real_sigkill_during_mesh_and_solve_cleans_containers_and_continues`, `stage_store::tests::active_staging_rejects_absolute_parent_symlink_and_unowned_dirs`, `stage_store::tests::staging_without_lock_file_is_never_treated_as_abandoned`, `stage_store::tests::failed_docker_removal_preserves_staging_dir_and_returns_error` |
| Kill MCP client during a solve job | Partly met | The test closes the pipes of the server, which is what a dead client causes, but it does not kill a client process. `isogaze agent serve` exits, removes its container and staging directory, and writes no partial result | `phase08_durability::real_sigkill_of_mcp_client_and_mcp_server_during_solve` |
| Kill MCP server (`SIGKILL`) during a solve job | Met | Sends `SIGKILL` to `isogaze agent serve` as `docker start` begins for `solve_run`; verifies no partial output, `project recover --staging-root` removes orphan container and staging dir, and manifest stays intact | `phase08_durability::real_sigkill_of_mcp_client_and_mcp_server_during_solve` |
| Disk-full / write refusal | Partly met | `project checkpoint` under a 64 byte file size limit and in a read-only directory leaves the project unchanged and no temporary file. A journal that cannot be written stops `verify --project` before it changes the project. No test fills a real volume | `phase08_durability::disk_refusal_via_rlimit_fsize_and_readonly_dir_preserves_committed_project`, `phase08_recovery::a_failed_journal_write_is_reported` |
| Truncated and corrupted journal | Met | A damaged final line is discarded and reported. A recovered edit does not return or block a later run. A damaged earlier line is refused with an instruction. Safe-open still shows the project | `journal::tests::corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded`, `phase08_recovery::a_damaged_journal_does_not_hide_the_project`, `a_recovered_edit_does_not_come_back_after_the_engineer_undoes_it`, `a_failed_run_after_a_settled_edit_does_not_block_the_project` |
| Concurrent writer | Met | A second writer is refused with exit 6, or with an error result from an MCP tool. `verify_run` waits up to 3 seconds, then returns its report marked as not stored. The desktop says which process holds the lock and keeps the edit open | `phase08_recovery::a_project_lock_survives_other_attempts_and_inspections_in_its_process`, `a_verification_tool_takes_the_project_lock_and_keeps_the_previous_project`, `phase08_proposals::decisions_relinks_and_recoveries_are_refused_during_a_run`, `phase08_desktop::the_desktop_and_the_cli_never_overwrite_each_other_unseen` |
| Moved / changed input with selective stage invalidation | Met | Matching fingerprint invalidates 0 stages; changed `case` invalidates `case..verify` only; changed `geometry` invalidates all stages; refused without explicit `--accept-changed` | `phase08_durability::relink_requires_decision_on_content_change_and_invalidates_only_affected_stages` |
| Malformed input and unsupported schema versions | Met | Typed error and exit code 3 on unsupported schema version | `project::tests::round_trips_valid_project_json_and_rejects_bad_schema_or_paths`, `phase08_durability::safe_open_runs_no_external_tools_and_keeps_readable_parts_usable` |
| Isolated adapter failure | Pre-existing | Covered in Phase 04 | `phase04_adapter_supervisor`, `phase04_formats_cli` |
| GPU init fallback | Pre-existing | Covered in Phase 04 | `isogaze_core::gpu` unit tests |
| 8-hour soak | Met for the command line | 147,518 cycles in 8 hours without a failure or growth. The loop has no solver run, desktop or long-lived process | `tools/soak_b11.py` |

### Library API for desktop workbench (08B)

08C exposes durability primitives in `isogaze-core` and `isogaze-pipeline` without modifying `isogaze-desktop`:

- **Safe-open**:
  - `isogaze_core::safe_open::{safe_open, SafeOpenOptions, SafeOpenReport, InputResolution}`
  - `isogaze_pipeline::{safe_open_pipeline_project, PipelineSafeOpenReport}`
  - Validates manifest, journal, autosave, lock state, and pipeline descriptors (`mesh`, `case`, `geometry`) without starting any solver, script, plugin, or filter. Returns `usable_parts`, `blocked_parts`, `intact_stages`, `abandoned_containers`, `interrupted_approvals`, and ranked `RelinkCandidate` lists. It applies no proposal.
- **Autosave**:
  - `isogaze_core::autosave::{AutosaveSession, MAX_AUTOSAVE_INTERVAL, inspect_autosave, load_autosave, discard_autosave, AutosaveStatus, AutosaveRecord}`
  - Enforces interval <= 30 s, writes atomically to `<project>.autosave.json`, never modifies the saved manifest.
- **Relink**:
  - `isogaze_core::relink::{find_relink_candidates, relink_preview_source, RelinkCandidate, RelinkDecision, RelinkOutcome}`
  - `isogaze_pipeline::{relink_pipeline_input, PipelineInputKind, PipelineRelinkOutcome}`
  - Returns `ContentChangedRequiresDecision` with `affected_stages` when candidate content differs and `RelinkDecision::RequireMatchingFingerprint` is passed; invalidates only the affected stages in `StageStore` when `RelinkDecision::AcceptChangedContent` is chosen.
- **Journal, locks, and recovery**:
  - `isogaze_core::project_lock::{ProjectLock, LockState}`
  - `isogaze_core::journal::{ManifestUpdate, append_edit, checkpoint_atomic, replay_journal, recover_journal, replay_to_sequence, restore_prior_snapshot, ManifestConflict, MAX_RETAINED_HISTORY, MAX_JOURNAL_BYTES}`
  - `isogaze_pipeline::{recover_pipeline_project, PipelineRecoveryReport, RecoveredStaging}`

### Second review

A review of `7cfab73` during the merge confirmed these defects. Each has a test that failed before the fix, except the mistyped path, which has a test but was found by reading.

| Severity | Defect | Change |
| --- | --- | --- |
| High | A second attempt or an inspection in the same process released the project lock | `File::try_lock` without unsafe code. Readers look at a second file, so they cannot disturb a writer |
| High | A crash during container recovery, or a staging directory in use, could block the project for good or lose the record | Each step can be repeated, and the record goes last |
| High | `.prev.json` was a copy of the new project after `run`, `solve --project` and `verify --project`, and a failed journal write was silent | One `ManifestUpdate` keeps the previous version and reports failures |
| High | `project recover` replaced a project of a newer schema version with an older one | Refused with exit 3 |
| High | `run`, `verify --project` and another relink dropped a relink that waited for recovery | Refused until `project recover` |
| High | `project checkpoint` deleted an autosave with unsaved work | Kept, and reported as `autosave_kept` |
| Medium | MCP tools stored reports without the lock and the journal | They use both |
| Medium | A link to a project had its own lock and journal | Both follow the link. `save-project` and safe-open did so only after the [third review](#third-review) |
| Medium | A damaged journal line made safe-open fail, and recovery ignored a lost project if the journal had no open edit | Safe-open shows the project. Recovery restores the last checkpoint and keeps a damaged file |
| Medium | If Docker could not remove a container after a run, its staging directory and record were deleted, so nothing could find the container | Both stay for the next recovery. A failed creation was fixed after the [third review](#third-review) |
| Low | Relink suggested the journal files of the project as candidates, and a mistyped path created directories | Fixed |

Known limit: a run does not journal its `unfinished-run` mark. If the manifest is lost or damaged after a killed run, recovery restores the version from before that run, with its earlier report. Run the project again to replace the report.

### Approval and project recovery

An approval changes the mesh request, the case and the geometry, but not the manifest. The project journal holds versions of the manifest only, so it needs no entry for an approval. The proposal record keeps the decision, and the agent journal its outcome.

| Situation | Result |
| --- | --- |
| Decision, relink or recovery during `isogaze run` | Refused with exit 6. The decision works after the run |
| Approval started close to a relink or a recovery | Applied in full, or refused with no change. The test varies the delay and does not require an overlap |
| Approval killed at any of three moments, then `project safe-open` | The interrupted approval is shown and nothing changes |
| The same, then `project recover` or `isogaze run` | Applied once |
| The same, then `project relink` | The approval is finished first, then the input is compared |
| Journal entry of a relink without its manifest change, then an approval | Refused until `project recover`. The proposal is then stale. The test writes the entry and kills no relink |
| Relink to a geometry from before an approval | Needs `--accept-changed`, also when the stage store still holds that older geometry |

### Third review

A review of `6e131aa` found these defects. Each has a test that fails with the old behavior, with two exceptions. `proposal resolve` is new, so its tests have no earlier behavior to fail against. The test that `accept-mesh` holds no lock was not run against the old code.

| Severity | Defect | Change |
| --- | --- | --- |
| High | A link named like a lock or journal file made Isogaze empty the linked file | One shared function opens every record and refuses links, hard links and other kinds of file |
| High | A recovered edit stayed pending. It could replace newer work, or block the project after a failed run | Every settled edit gets a checkpoint |
| Medium | Recovery of an approval overwrote a file that the engineer had put back, and edits on both sides had no way out | Recovery stops, keeps every version beside the input, and an engineer chooses with `proposal resolve` |
| Medium | An unreadable proposal record was skipped, and the run used half-changed inputs | Runs, submissions, decisions and recovery stop and name it |
| Medium | An approval could be reported as refused and applied later | The record is read again after a failed save |
| Medium | A container record was deleted if `TMPDIR` had changed, and staging was deleted after a failed creation | The record names the temporary directory for comparison. Staging stays until Docker confirms the removal |
| Medium | `save-project` and safe-open did not follow a link to the project, and `save-project` dropped a waiting edit | The path is resolved once, and `save-project` refuses |
| Medium | `project recover` could fail without its report, and called a conflict `recovered` | Status `incomplete` or `conflict`, always with the report |
| Low | A second damaged manifest replaced the first kept copy. A decomposed accent bypassed a reserved name. A kill during cleanup needed a manual deletion. A geometry relink changed the mode of the mesh request. A source relink and `accept-mesh` skipped an interrupted approval. `accept-mesh` held the project lock while it waited for the engineer | Fixed |

Still open: a power failure, hard links on Windows, and an outside edit in the moment before a file is replaced. [Durable projects](../projects/persistence.md#recovery-and-locks) and [design proposals](../agent/proposals.md#states-and-recovery) describe them.

### Fourth review

An independent review of `6e131aa..0afd0b5` found these defects. Unless a row says otherwise, a test failed before the change.

| Severity | Defect | Change |
| --- | --- | --- |
| High | If `proposal resolve --keep approved` stopped between two files, recovery reported `applied` and kept an edit that the engineer had chosen to replace | The choice is stored first, and recovery finishes it. A new edit needs a new choice |
| Medium | If a manifest was replaced but its directory could not be synced, the error read as if nothing was saved, and the checkpoint was skipped | The error says that the file already holds the new content, and the remaining steps run. The tests cover checkpoint and recovery. The same change in relink, `verify --project`, `solve --project`, `run` and the agent has no test |
| Medium | A crash between the journal entry and the end of a decision added the entry twice | Recovery looks for the entry first |
| Medium | An agent could write a new file such as `case.json.p-0001.approved`, which looks like a version that an approval kept | These names are reserved |
| Low | `project recover` did not add a missing journal entry if no approval was interrupted. A decision finished another approval without a message, and a conflict of another proposal was journaled as an interruption of the reviewed one. The command in a conflict message failed for a path with a space or an apostrophe | Fixed |
| Low | The journal entry of a decision was not synced before the record said that it was there. Found by reading, without a test | Synced |

### Check of the merged design

The check of the merged branch found these defects. A test failed before each change.

| Severity | Defect | Change |
| --- | --- | --- |
| Medium | An autosaved version opened on a changed dataset without a warning | The warning compares the project with the dataset that was read, for every way to open a project |
| Medium | If a dataset was replaced while it was opened, the recorded SHA-256 could belong to other values. A collection of several files had the same defect, and so did the hash in a project run | The files are compared before and after the read. Isogaze reads again, or refuses |
| Low | A value picked while a new time step was computed stayed on the new picture | A new picture clears the value |
| Low | A relink finished an interrupted approval without a message | It reports the approval, also if the relink is refused |
| Low | If the journal could not be written while a stored decision was missing in it, the message said "nothing was decided" | The message names the proposal and its stored state |

The agent export has the same change as the project run, without its own test.

### Final code review

The review of `main...7b97b40` found these defects in the agent and the pipeline. A test failed before each change.

| Severity | Defect | Change |
| --- | --- | --- |
| Medium | `verify_run` lost a finished report if another program held the project lock at that moment | It waits up to 3 seconds, then returns the report marked as not stored |
| Medium | A moved mesh request or case always counted as changed, and accepting it removed the stored solver results | A completed run records the SHA-256 of both files, and relink compares with it. Without a proven SHA-256 it still asks, and says why |
| Low | A mesh request that moved to a directory with another geometry of the same name counted as unchanged | Relink also compares the geometry at the new place. If it differs or is missing, it asks |
| Low | `solve_run` returned `complete: true` if the project could not store its report | It returns `complete: false` with the warning |
| Low | During an interrupted approval, safe-open could show the version from before the approval as a match | Such a version does not match |

### B11 soak run

- **Script**: `python3 tools/soak_b11.py --binary <path-to-isogaze> --duration <seconds>` (default `28800` s for 8 hours).
- **8-hour soak** at `a283400`, 24 to 25 December 2026, macOS arm64, release binary, one project for the whole run:
  - 147,518 cycles in 28,800 s without a failure, with the same steps in each cycle as below.
  - In 951 samples the project directory stayed between 64,557 and 64,811 bytes. The peak memory of the script (23.2 MB) and of the Isogaze processes (13.7 MB) did not rise after the first sample, and the script never held more than 5 open files.
  - The same limits apply as for the short run: no solver runs inside the loop, no desktop, and no long-lived process.
- **10-minute soak** at `b264b25` with `--duration 600`, macOS arm64, debug binary, one project for the whole run:
  - 3,201 cycles in 600.1 s without a failure. Each cycle makes a checkpoint, recovers a truncated journal, checks and discards an autosave, relinks a moved source and safe-opens the project twice.
  - In 20 samples the journal stayed between 44,445 and 44,563 bytes and the project directory between 64,557 and 64,679 bytes. No temporary file was left. The largest Isogaze process used 14.7 MB. Other test suites ran at the same time, so the cycle count is not a speed measurement.
  - Each command is its own process, so the run shows nothing about leaks in a long-lived process. The script counts only its own open files.
  - Not covered: solver runs inside the loop, and the desktop.

## 08D

Studies run and reproduced in a second environment; human engineer approval and a second physical computer remain open. [Design study](../agent/design-study.md)

- Both studies (`cantilever` and `pipe`) ran end-to-end with the external MCP agent (`studies/agent.py`) and release binary at `a283400` in a fresh directory outside `~/isogaze-studies`.
- Because no human engineer reviewed each step, every proposal (`p-0001`..`p-0003` per study) was recorded under `--engineer "Delegated review (no engineer)"` with a rationale referencing that step's verification report. Human engineer approval is still open.
- **Cantilever**: Step 0 `0.7424 mm` (−0.227%), Step 1 `0.3804 mm` (−0.157%), Step 2 `0.5075 mm` (−0.084%), Step 3 `0.3700 mm` (−0.068%, under 0.4 mm limit). All 6 applicable checks passed at every step.
- **Pipe**: Step 0 `0.06398 Pa` (−0.030%), Step 1 `0.6393 Pa` (−0.115%, reused geometry and mesh), Step 2 `0.3085 Pa` (−0.130%), Step 3 `0.2467 Pa` (−0.162%, under 0.25 Pa limit). All 6 applicable checks passed at every step.
- **Second-environment reproduction (clean Linux container, not a second computer)**: Both approved archives (`cantilever-approved.tar.gz` and `pipe-approved.tar.gz`) were unpacked inside a clean `rust:1.96` (Debian 13 aarch64) container with a fresh Linux build of `a283400` and rerun from the archive alone (`isogaze run project.json --out second.json`). `tools/compare_results.py` returned exit code `0` (**Reproduced at the array level**) with difference `0` on coordinates and every field for both studies:
  - Cantilever: `host macos` (`18a40a70...`) vs `host linux` (`5979b69e...`), 6,856 points, 3,885 cells, difference `0` on `coordinates`, `displacement_m`, `stress_pa`, `nodal_force_n`.
  - Pipe: `host macos` (`5df6e0bb...`) vs `host linux` (`25670e79...`), 5,296 points, 9,060 cells, difference `0` on `coordinates`, `p`, `U`, `flow_inlet:inlet`.

### Remaining open Phase 08 items

| Item | Why it remains open |
| --- | --- |
| Human engineer approval of 08D proposals | Requires a human engineer; current runs record `Delegated review (no engineer)`. |
| B14 reproduction on a second physical computer | Clean Linux container reproduction is a second environment on the same host, not a second computer. |
| macOS logout quit test and VoiceOver audio check | Must be run by a person without logging out the user or enabling VoiceOver automatically. |
| 08E Windows confinement, process-tree supervision and Windows CLI proposal tests | Requires a native Windows machine. |
| Power-failure durability and full-volume disk-full test | Requires physical power loss / dedicated volume. |
