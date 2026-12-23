use std::path::{Path, PathBuf};

use isogaze_core::autosave::{AutosaveError, discard_autosave, inspect_autosave, load_autosave};
use isogaze_core::journal::{JournalError, checkpoint_atomic};
use isogaze_core::project::PreviewProject;
use isogaze_core::project_lock::{LockState, ProjectLock, ProjectLockError, resolve_project_path};
use isogaze_core::relink::RelinkDecision;
use isogaze_core::safe_open::{InputResolution, SafeOpenOptions};
use isogaze_pipeline::{
    PipelineDurabilityError, PipelineInputKind, recover_pipeline_project, relink_pipeline_input,
    safe_open_pipeline_project,
};
use serde_json::{Value, json};

use crate::{
    CliError, EXIT_INVALID_INPUT, EXIT_REFUSED, EXIT_RUNTIME_IO, EXIT_UNSUPPORTED,
    pipeline::runtime, proposal::proposal_error,
};

const PROJECT_USAGE: &str = "usage: isogaze project safe-open <project.json> [--search-root <dir>]... | isogaze project recover <project.json> [--staging-root <dir>]... | isogaze project checkpoint <project.json> | isogaze project autosave <project.json> (--status | --discard | --restore <out.json>) | isogaze project relink <project.json> --input <source|mesh|case|geometry> --target <path> [--accept-changed]";

const MANIFEST_CONFLICT: &str = "the project file was edited while a journaled edit waited, so it was left as it is. Run `isogaze project checkpoint` to keep the project file and drop the waiting edit";

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let Some((action, rest)) = args.split_first() else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    match action.as_str() {
        "safe-open" => safe_open_cmd(rest),
        "recover" => recover_cmd(rest),
        "checkpoint" => checkpoint_cmd(rest),
        "autosave" => autosave_cmd(rest),
        "relink" => relink_cmd(rest),
        _ => Err(CliError::invalid(PROJECT_USAGE)),
    }
}

fn safe_open_cmd(args: &[String]) -> Result<(), CliError> {
    let Some((path, rest)) = args.split_first() else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    let mut search_roots = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--search-root" => {
                let Some(dir) = rest.get(i + 1) else {
                    return Err(CliError::invalid(PROJECT_USAGE));
                };
                search_roots.push(PathBuf::from(dir));
                i += 2;
            }
            _ => return Err(CliError::invalid(PROJECT_USAGE)),
        }
    }
    let report = safe_open_pipeline_project(Path::new(path), &SafeOpenOptions { search_roots })
        .map_err(from_durability)?;
    let lock = match &report.core.lock_state {
        LockState::Available => json!({"state": "available"}),
        LockState::HeldByOther {
            pid,
            acquired_at_ms,
        } => json!({
            "state": "held_by_other",
            "pid": pid,
            "acquired_at_ms": acquired_at_ms,
        }),
    };
    let discarded = report.core.journal.discarded_tail.as_ref().map(|tail| {
        json!({
            "line_number": tail.line_number,
            "byte_offset": tail.byte_offset,
            "reason": tail.reason,
        })
    });
    let autosave = report.core.autosave.as_ref().map(|a| {
        json!({
            "path": a.path,
            "saved_at_ms": a.saved_at_ms,
            "base_manifest_sha256": a.base_manifest_sha256,
            "matches_current_manifest": a.matches_current_manifest,
            "differs_from_saved": a.differs_from_saved,
        })
    });
    println!(
        "{}",
        json!({
            "project_path": report.core.project_path,
            "name": report.core.project.name,
            "schema_version": report.core.project.schema_version,
            "lock": lock,
            "journal": {
                "latest_sequence": report.core.journal.latest_sequence,
                "checkpoint_sequence": report.core.journal.checkpoint_sequence,
                "uncheckpointed_count": report.core.journal.uncheckpointed_count,
                "discarded_tail": discarded,
            },
            "autosave": autosave,
            "source": resolution_json(&report.core.source),
            "pipeline_present": report.pipeline_present,
            "mesh_request": report.mesh_request.as_ref().map(resolution_json),
            "case_document": report.case_document.as_ref().map(resolution_json),
            "geometry": report.geometry.as_ref().map(resolution_json),
            "intact_stages": report.intact_stages,
            "abandoned_containers": report.abandoned_containers,
            "interrupted_approvals": report.interrupted_approvals,
            "usable_parts": report.usable_parts,
            "blocked_parts": report.blocked_parts,
            "warnings": report.warnings,
        })
    );
    Ok(())
}

fn recover_cmd(args: &[String]) -> Result<(), CliError> {
    let Some((path, rest)) = args.split_first() else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    let mut staging_roots = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--staging-root" => {
                let Some(dir) = rest.get(i + 1) else {
                    return Err(CliError::invalid(PROJECT_USAGE));
                };
                staging_roots.push(PathBuf::from(dir));
                i += 2;
            }
            _ => return Err(CliError::invalid(PROJECT_USAGE)),
        }
    }
    let report =
        recover_pipeline_project(Path::new(path), &staging_roots).map_err(from_durability)?;
    let discarded = report.journal.replay.discarded_tail.as_ref().map(|tail| {
        json!({
            "line_number": tail.line_number,
            "byte_offset": tail.byte_offset,
            "reason": tail.reason,
        })
    });
    let conflict = report.journal.manifest_conflict.as_ref().map(|c| {
        json!({
            "disk_sha256": c.disk_sha256,
            "expected_base_sha256": c.expected_base_sha256,
            "journal_latest_sha256": c.journal_latest_sha256,
        })
    });
    let finished: Vec<_> = report
        .finished_approvals
        .iter()
        .map(|decided| {
            json!({
                "proposal_id": decided.proposal.id,
                "state": decided.proposal.status.name(),
                "warnings": decided.warnings,
            })
        })
        .collect();
    let status = if !report.failures.is_empty() {
        "incomplete"
    } else if conflict.is_some() {
        "conflict"
    } else {
        "recovered"
    };
    let failures: Vec<_> = report.failures.iter().map(ToString::to_string).collect();
    println!(
        "{}",
        json!({
            "status": status,
            "failures": failures,
            "latest_sequence": report.journal.replay.latest_sequence,
            "checkpoint_sequence": report.journal.replay.checkpoint_sequence,
            "discarded_tail": discarded,
            "journal_truncated": report.journal.journal_truncated,
            "manifest_restored": report.journal.manifest_restored,
            "manifest_conflict": conflict,
            "damaged_manifest": report.journal.damaged_manifest,
            "finished_approvals": finished,
            "stage_store_recovered": report.stage_store_recovered,
            "intact_stages": report.intact_stages,
            "recovered_containers": report.recovered_containers,
            "warnings": report.warnings,
        })
    );
    if let Some(error) = report.failures.into_iter().next() {
        return Err(CliError {
            message: failures.join("\n"),
            ..from_durability(error)
        });
    }
    if conflict.is_some() {
        return Err(CliError {
            code: EXIT_REFUSED,
            message: MANIFEST_CONFLICT.into(),
        });
    }
    Ok(())
}

fn checkpoint_cmd(args: &[String]) -> Result<(), CliError> {
    let [path] = args else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    let project_path = Path::new(path).canonicalize().map_err(runtime)?;
    let project_path = project_path.as_path();
    let _lock = ProjectLock::try_acquire(project_path).map_err(from_lock)?;
    let raw = std::fs::read_to_string(project_path).map_err(|error| CliError {
        code: EXIT_RUNTIME_IO,
        message: error.to_string(),
    })?;
    let project = PreviewProject::from_json(&raw).map_err(CliError::from_project)?;
    let result = checkpoint_atomic(project_path, &project).map_err(from_journal)?;
    let autosave = inspect_autosave(project_path);
    let autosave_kept = match &autosave {
        Ok(Some(status)) => status.differs_from_saved,
        Ok(None) => false,
        Err(_) => true,
    };
    if !autosave_kept {
        discard_autosave(project_path).map_err(from_autosave)?;
    }
    println!(
        "{}",
        json!({
            "status": "checkpointed",
            "sequence": result.sequence,
            "manifest_sha256": result.manifest_sha256,
            "prior_snapshot_saved": result.prior_snapshot_saved,
            "autosave_kept": autosave_kept,
        })
    );
    Ok(())
}

fn autosave_cmd(args: &[String]) -> Result<(), CliError> {
    let Some((path, rest)) = args.split_first() else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    let project_path = resolve_project_path(Path::new(path));
    let project_path = project_path.as_path();
    match rest {
        [flag] if flag == "--status" => {
            let status = inspect_autosave(project_path).map_err(from_autosave)?;
            let value = status.map(|s| {
                json!({
                    "present": true,
                    "path": s.path,
                    "saved_at_ms": s.saved_at_ms,
                    "base_manifest_sha256": s.base_manifest_sha256,
                    "matches_current_manifest": s.matches_current_manifest,
                    "differs_from_saved": s.differs_from_saved,
                })
            });
            println!("{}", value.unwrap_or_else(|| json!({"present": false})));
            Ok(())
        }
        [flag] if flag == "--discard" => {
            let _lock = ProjectLock::try_acquire(project_path).map_err(from_lock)?;
            let removed = discard_autosave(project_path).map_err(from_autosave)?;
            println!("{}", json!({"discarded": removed}));
            Ok(())
        }
        [flag, out] if flag == "--restore" => {
            let dest = Path::new(out);
            if dest.symlink_metadata().is_ok() {
                return Err(CliError {
                    code: EXIT_REFUSED,
                    message: format!(
                        "{} already exists; restore to a new path to avoid overwriting the saved project",
                        dest.display()
                    ),
                });
            }
            let (_, project) = load_autosave(project_path).map_err(from_autosave)?;
            project.save_atomic(dest).map_err(CliError::from_project)?;
            println!("{}", json!({"restored_to": dest}));
            Ok(())
        }
        _ => Err(CliError::invalid(PROJECT_USAGE)),
    }
}

fn relink_cmd(args: &[String]) -> Result<(), CliError> {
    let Some((path, rest)) = args.split_first() else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    let mut input = None;
    let mut target = None;
    let mut accept_changed = false;
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--input" => {
                let Some(val) = rest.get(i + 1) else {
                    return Err(CliError::invalid(PROJECT_USAGE));
                };
                input = Some(PipelineInputKind::parse(val).ok_or_else(|| {
                    CliError::invalid(format!(
                        "unknown --input '{val}'; expected source, mesh, case, or geometry"
                    ))
                })?);
                i += 2;
            }
            "--target" => {
                let Some(val) = rest.get(i + 1) else {
                    return Err(CliError::invalid(PROJECT_USAGE));
                };
                target = Some(PathBuf::from(val));
                i += 2;
            }
            "--accept-changed" => {
                accept_changed = true;
                i += 1;
            }
            _ => return Err(CliError::invalid(PROJECT_USAGE)),
        }
    }
    let (Some(input), Some(target)) = (input, target) else {
        return Err(CliError::invalid(PROJECT_USAGE));
    };
    let decision = if accept_changed {
        RelinkDecision::AcceptChangedContent
    } else {
        RelinkDecision::RequireMatchingFingerprint
    };
    let outcome = relink_pipeline_input(Path::new(path), input, &target, decision)
        .map_err(from_durability)?;
    println!("{}", json!(outcome));
    Ok(())
}

fn resolution_json(resolution: &InputResolution) -> Value {
    match resolution {
        InputResolution::Resolved { path, sha256 } => json!({
            "status": "resolved",
            "path": path,
            "sha256": sha256,
        }),
        InputResolution::Changed {
            path,
            expected_sha256,
            observed_sha256,
        } => json!({
            "status": "changed",
            "path": path,
            "expected_sha256": expected_sha256,
            "observed_sha256": observed_sha256,
        }),
        InputResolution::Missing {
            expected_path,
            candidates,
        } => json!({
            "status": "missing",
            "expected_path": expected_path,
            "candidates": candidates.iter().map(|c| json!({
                "path": c.path,
                "portable_path": c.portable_path,
                "sha256": c.sha256,
                "fingerprint_matches": c.fingerprint_matches,
            })).collect::<Vec<_>>(),
        }),
        InputResolution::Invalid { reason } => json!({
            "status": "invalid",
            "reason": reason,
        }),
    }
}

pub(crate) fn from_lock(error: ProjectLockError) -> CliError {
    let code = match error {
        ProjectLockError::Locked { .. } => EXIT_REFUSED,
        ProjectLockError::Io { .. } => EXIT_RUNTIME_IO,
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

pub(crate) fn from_journal(error: JournalError) -> CliError {
    let code = match error {
        JournalError::Io { .. } => EXIT_RUNTIME_IO,
        JournalError::PendingEdit | JournalError::UnrecoveredTail { .. } => EXIT_REFUSED,
        JournalError::Project(ref p) | JournalError::ManifestNotSynced(ref p) => {
            return CliError::from_project_ref(p);
        }
        _ => EXIT_INVALID_INPUT,
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

fn from_autosave(error: AutosaveError) -> CliError {
    let code = match error {
        AutosaveError::Io { .. } | AutosaveError::NotFound { .. } => EXIT_RUNTIME_IO,
        _ => EXIT_INVALID_INPUT,
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

fn from_durability(error: PipelineDurabilityError) -> CliError {
    let code = match error {
        PipelineDurabilityError::Lock(ProjectLockError::Locked { .. })
        | PipelineDurabilityError::ContentChangedRequiresDecision { .. }
        | PipelineDurabilityError::GeometryChangedRequiresDecision { .. }
        | PipelineDurabilityError::Relink(
            isogaze_core::relink::RelinkError::ContentChangedRequiresDecision { .. },
        ) => EXIT_REFUSED,
        PipelineDurabilityError::SafeOpen(isogaze_core::safe_open::SafeOpenError::Project(
            isogaze_core::project::ProjectError::UnsupportedSchemaVersion { .. },
        ))
        | PipelineDurabilityError::Project(
            isogaze_core::project::ProjectError::UnsupportedSchemaVersion { .. },
        ) => EXIT_UNSUPPORTED,
        PipelineDurabilityError::Io { .. }
        | PipelineDurabilityError::SafeOpen(isogaze_core::safe_open::SafeOpenError::Io {
            ..
        })
        | PipelineDurabilityError::Lock(ProjectLockError::Io { .. }) => EXIT_RUNTIME_IO,
        PipelineDurabilityError::Solve(err) => return CliError::from_case(err),
        PipelineDurabilityError::Proposal(err) => return proposal_error(err),
        PipelineDurabilityError::Journal(err)
        | PipelineDurabilityError::Relink(isogaze_core::relink::RelinkError::Journal(err)) => {
            return from_journal(err);
        }
        PipelineDurabilityError::AfterFinishedApproval { finished, source } => {
            let refused = from_durability(*source);
            return CliError {
                message: format!("{}. {}", refused.message, finished.join(". ")),
                ..refused
            };
        }
        _ => EXIT_INVALID_INPUT,
    };
    CliError {
        code,
        message: error.to_string(),
    }
}
