use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::autosave::{AutosaveError, AutosaveStatus, inspect_autosave};
use crate::journal::{ReplayOutcome, replay_journal};
use crate::project::{PreviewProject, ProjectError, source_fingerprint};
use crate::project_lock::{LockState, ProjectLock, ProjectLockError, resolve_project_path};
use crate::relink::{RelinkCandidate, RelinkError, find_relink_candidates};

#[derive(Debug, Clone, Default)]
pub struct SafeOpenOptions {
    pub search_roots: Vec<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputResolution {
    Resolved {
        path: PathBuf,
        sha256: String,
    },
    Changed {
        path: PathBuf,
        expected_sha256: String,
        observed_sha256: String,
    },
    Missing {
        expected_path: PathBuf,
        candidates: Vec<RelinkCandidate>,
    },
    Invalid {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SafeOpenReport {
    pub project_path: PathBuf,
    pub project: PreviewProject,
    pub lock_state: LockState,
    pub journal: ReplayOutcome,
    pub autosave: Option<AutosaveStatus>,
    pub source: InputResolution,
    pub usable_parts: Vec<String>,
    pub blocked_parts: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Error)]
pub enum SafeOpenError {
    #[error("failed to read project manifest {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("project manifest error: {0}")]
    Project(#[from] ProjectError),
    #[error(
        "project manifest error: {0}. `isogaze project recover` restores the last version in the project journal and keeps the damaged file"
    )]
    Restorable(#[source] ProjectError),
    #[error("lock inspection failed: {0}")]
    Lock(#[from] ProjectLockError),
    #[error("autosave inspection failed: {0}")]
    Autosave(#[from] AutosaveError),
    #[error("relink search failed: {0}")]
    Relink(#[from] RelinkError),
}

pub fn safe_open(
    project_path: impl AsRef<Path>,
    options: &SafeOpenOptions,
) -> Result<SafeOpenReport, SafeOpenError> {
    let project_path = resolve_project_path(project_path.as_ref());
    let raw = fs::read(&project_path).map_err(|source| SafeOpenError::Io {
        path: project_path.clone(),
        source,
    })?;
    let project = PreviewProject::from_json(&String::from_utf8_lossy(&raw)).map_err(|error| {
        let restorable = !matches!(error, ProjectError::UnsupportedSchemaVersion { .. })
            && replay_journal(&project_path).is_ok_and(|replay| replay.latest_project.is_some());
        if restorable {
            SafeOpenError::Restorable(error)
        } else {
            error.into()
        }
    })?;
    let lock_state = ProjectLock::inspect(&project_path)?;
    let mut warnings = Vec::new();
    let mut usable_parts = vec!["manifest".to_string()];
    let mut blocked_parts = Vec::new();
    let journal = match replay_journal(&project_path) {
        Ok(journal) => {
            usable_parts.push("journal".to_string());
            journal
        }
        Err(error) => {
            blocked_parts.push("journal".to_string());
            warnings.push(format!("the project journal is unreadable: {error}"));
            ReplayOutcome::default()
        }
    };
    let autosave = match inspect_autosave(&project_path) {
        Ok(status) => status,
        Err(err) => {
            warnings.push(format!("autosave is unreadable: {err}"));
            None
        }
    };

    if matches!(lock_state, LockState::HeldByOther { .. }) {
        warnings.push("project is currently locked by another writer; opened read-only".into());
    }
    if let Some(tail) = &journal.discarded_tail {
        warnings.push(format!(
            "journal has a partial final entry at line {} ({}) that will be discarded on recovery",
            tail.line_number, tail.reason
        ));
    }
    if journal.uncheckpointed_count > 0 {
        warnings.push(format!(
            "journal contains {} uncheckpointed edit(s) beyond checkpoint sequence {}",
            journal.uncheckpointed_count, journal.checkpoint_sequence
        ));
    }
    if let Some(auto) = &autosave
        && auto.differs_from_saved
    {
        warnings.push("an uncommitted autosave exists alongside the saved project".into());
    }

    let project_dir = project_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let expected_source = project_dir.join(&project.source_path);

    let source = match fs::metadata(&expected_source) {
        Ok(meta) if meta.is_file() => match source_fingerprint(&expected_source) {
            Ok(observed) if observed == project.source_sha256 => InputResolution::Resolved {
                path: expected_source,
                sha256: observed,
            },
            Ok(observed) => {
                warnings.push("preview source content changed since the project was saved".into());
                InputResolution::Changed {
                    path: expected_source,
                    expected_sha256: project.source_sha256.clone(),
                    observed_sha256: observed,
                }
            }
            Err(err) => InputResolution::Invalid {
                reason: err.to_string(),
            },
        },
        Ok(_) => InputResolution::Invalid {
            reason: "resolved source path is not a regular file".into(),
        },
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let candidates = find_relink_candidates(
                &project_path,
                &project.source_path,
                Some(&project.source_sha256),
                &options.search_roots,
            )?;
            warnings.push(format!(
                "preview source {} is missing ({} relink candidate(s) found)",
                project.source_path,
                candidates.len()
            ));
            InputResolution::Missing {
                expected_path: expected_source,
                candidates,
            }
        }
        Err(err) => InputResolution::Invalid {
            reason: err.to_string(),
        },
    };

    match &source {
        InputResolution::Resolved { .. } => usable_parts.push("preview_source".to_string()),
        InputResolution::Changed { .. } => {
            usable_parts.push("preview_source_requires_decision".to_string());
        }
        InputResolution::Missing { .. } | InputResolution::Invalid { .. } => {
            blocked_parts.push("preview_source".to_string());
        }
    }

    Ok(SafeOpenReport {
        project_path,
        project,
        lock_state,
        journal,
        autosave,
        source,
        usable_parts,
        blocked_parts,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{default_project_for_source, open_source};

    #[test]
    fn safe_open_keeps_manifest_usable_when_source_is_missing_and_finds_candidates() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-safe-open-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("alt")).unwrap();
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        let original = dir.join("cube.vtu");
        fs::copy(&fixture, &original).unwrap();

        let manifest = dir.join("project.json");
        let source = open_source(&original).unwrap();
        let project = default_project_for_source(&source, &manifest).unwrap();
        project.save_atomic(&manifest).unwrap();

        fs::rename(&original, dir.join("alt/cube.vtu")).unwrap();

        let report = safe_open(
            &manifest,
            &SafeOpenOptions {
                search_roots: vec![dir.join("alt")],
            },
        )
        .unwrap();
        assert!(report.usable_parts.contains(&"manifest".to_string()));
        assert!(report.blocked_parts.contains(&"preview_source".to_string()));
        match report.source {
            InputResolution::Missing { candidates, .. } => {
                assert_eq!(candidates.len(), 1);
                assert!(candidates[0].fingerprint_matches);
            }
            other => panic!("expected Missing, got {other:?}"),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
