use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::journal::{JournalError, append_relink, checkpoint_atomic, settle_pending_edit};
use crate::project::{
    PreviewProject, ProjectError, SourceKind, portable_relative_source_path, sha256_file,
    source_fingerprint,
};

use crate::project_source::SourceSelection;

const MAX_SEARCH_DEPTH: usize = 6;
const MAX_VISITED_ENTRIES: usize = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelinkCandidate {
    pub path: PathBuf,
    pub portable_path: Option<String>,
    pub sha256: String,
    pub fingerprint_matches: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelinkDecision {
    RequireMatchingFingerprint,
    AcceptChangedContent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelinkOutcome {
    pub input: String,
    pub previous_path: String,
    pub new_path: String,
    pub expected_sha256: String,
    pub observed_sha256: String,
    pub content_changed: bool,
}

#[derive(Debug, Error)]
pub enum RelinkError {
    #[error("relink I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("project error: {0}")]
    Project(#[from] ProjectError),
    #[error("journal error: {0}")]
    Journal(#[from] JournalError),
    #[error("relink candidate does not exist or is not a file: {path}")]
    MissingCandidate { path: PathBuf },
    #[error(
        "candidate {path} content differs from expected fingerprint (expected {expected}, observed {observed}); explicit decision required"
    )]
    ContentChangedRequiresDecision {
        path: PathBuf,
        expected: String,
        observed: String,
    },
}

pub fn find_relink_candidates(
    project_path: &Path,
    missing_relative: &str,
    expected_sha256: Option<&str>,
    search_roots: &[PathBuf],
) -> Result<Vec<RelinkCandidate>, RelinkError> {
    find_candidates(
        project_path,
        missing_relative,
        expected_sha256,
        search_roots,
        &|path| fingerprint_any(path).ok(),
    )
}

pub(crate) fn preview_source_candidates(
    project_path: &Path,
    project: &PreviewProject,
    search_roots: &[PathBuf],
) -> Result<Vec<RelinkCandidate>, RelinkError> {
    if project.source_kind != SourceKind::Imported {
        return find_relink_candidates(
            project_path,
            &project.source_path,
            Some(&project.source_sha256),
            search_roots,
        );
    }
    find_candidates(
        project_path,
        &project.source_path,
        Some(&project.source_sha256),
        search_roots,
        &|path| project.fingerprint_at(path).ok(),
    )
}

fn find_candidates(
    project_path: &Path,
    missing_relative: &str,
    expected_sha256: Option<&str>,
    search_roots: &[PathBuf],
    fingerprint: &dyn Fn(&Path) -> Option<String>,
) -> Result<Vec<RelinkCandidate>, RelinkError> {
    let missing_path = Path::new(missing_relative);
    let target_name = missing_path.file_name().and_then(|n| n.to_str());
    let target_ext = missing_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase());

    let mut roots = Vec::new();
    if let Some(parent) = project_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        roots.push(parent.to_path_buf());
    }
    roots.extend(search_roots.iter().cloned());

    let mut seen = BTreeSet::new();
    let mut visited = 0_usize;
    let mut candidates = Vec::new();

    for root in roots {
        if !root.is_dir() {
            continue;
        }
        collect_candidates(
            &root,
            0,
            &mut visited,
            &mut seen,
            target_name,
            target_ext.as_deref(),
            project_path,
            expected_sha256,
            fingerprint,
            &mut candidates,
        );
    }

    candidates.sort_by(|a, b| {
        let a_name = a.path.file_name().and_then(|n| n.to_str()) == target_name;
        let b_name = b.path.file_name().and_then(|n| n.to_str()) == target_name;
        b.fingerprint_matches
            .cmp(&a.fingerprint_matches)
            .then_with(|| b_name.cmp(&a_name))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(candidates)
}

pub fn relink_preview_source(
    project_path: &Path,
    candidate_path: &Path,
    decision: RelinkDecision,
) -> Result<RelinkOutcome, RelinkError> {
    if !candidate_path.is_file() {
        return Err(RelinkError::MissingCandidate {
            path: candidate_path.to_path_buf(),
        });
    }
    settle_pending_edit(project_path)?;
    let raw = fs::read_to_string(project_path).map_err(|source| RelinkError::Io {
        path: project_path.to_path_buf(),
        source,
    })?;
    let mut project = PreviewProject::from_json(&raw)?;
    let expected_sha256 = project.source_sha256.clone();
    let previous_path = project.source_path.clone();

    let observed_sha256 = if project.source_kind == SourceKind::Imported {
        project.fingerprint_at(candidate_path)?
    } else {
        source_fingerprint(candidate_path)?
    };
    let content_changed = observed_sha256 != expected_sha256;
    if content_changed && decision == RelinkDecision::RequireMatchingFingerprint {
        return Err(RelinkError::ContentChangedRequiresDecision {
            path: candidate_path.to_path_buf(),
            expected: expected_sha256,
            observed: observed_sha256,
        });
    }

    let new_path = portable_relative_source_path(project_path, candidate_path)?;
    if project.source_kind != SourceKind::Imported {
        project.source_kind = SourceKind::from_path(candidate_path).ok_or_else(|| {
            ProjectError::UnsafeSourcePath {
                value: candidate_path.display().to_string(),
                reason: "only .vtu and .pvd sources are supported by this project",
            }
        })?;
    }
    if content_changed
        && let Some(mut selection) = SourceSelection::from_project(&project)?
        && let SourceSelection::Adapter { decoded_sha256, .. } = &mut selection
    {
        *decoded_sha256 = None;
        selection.set(&mut project.extensions)?;
    }
    project.source_path = new_path.clone();
    project.source_sha256 = observed_sha256.clone();

    append_relink(
        project_path,
        &project,
        "source",
        &previous_path,
        &new_path,
        content_changed,
    )?;
    checkpoint_atomic(project_path, &project)?;

    Ok(RelinkOutcome {
        input: "source".to_string(),
        previous_path,
        new_path,
        expected_sha256,
        observed_sha256,
        content_changed,
    })
}

#[allow(clippy::too_many_arguments)]
fn collect_candidates(
    dir: &Path,
    depth: usize,
    visited: &mut usize,
    seen: &mut BTreeSet<PathBuf>,
    target_name: Option<&str>,
    target_ext: Option<&str>,
    project_path: &Path,
    expected_sha256: Option<&str>,
    fingerprint: &dyn Fn(&Path) -> Option<String>,
    out: &mut Vec<RelinkCandidate>,
) {
    if depth > MAX_SEARCH_DEPTH || *visited >= MAX_VISITED_ENTRIES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if *visited >= MAX_VISITED_ENTRIES {
            break;
        }
        *visited += 1;
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && (name.starts_with('.') || name.ends_with(".stages"))
            {
                continue;
            }
            collect_candidates(
                &path,
                depth + 1,
                visited,
                seen,
                target_name,
                target_ext,
                project_path,
                expected_sha256,
                fingerprint,
                out,
            );
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let own_record = project_path.file_name().is_some_and(|project| {
            let name = entry.file_name();
            name.to_string_lossy()
                .starts_with(&format!("{}.", project.to_string_lossy()))
        });
        if own_record {
            continue;
        }
        let name_matches = path.file_name().and_then(|n| n.to_str()) == target_name;
        let ext_matches = target_ext.is_some()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .as_deref()
                == target_ext;
        if !name_matches && !ext_matches {
            continue;
        }
        let Ok(canonical) = fs::canonicalize(&path) else {
            continue;
        };
        if !seen.insert(canonical.clone()) {
            continue;
        }
        let Some(sha256) = fingerprint(&canonical) else {
            continue;
        };
        let fingerprint_matches = expected_sha256.is_some_and(|exp| exp == sha256);
        let portable_path = portable_relative_source_path(project_path, &canonical).ok();
        out.push(RelinkCandidate {
            path: canonical,
            portable_path,
            sha256,
            fingerprint_matches,
        });
    }
}

pub fn fingerprint_any(path: &Path) -> Result<String, io::Error> {
    if SourceKind::from_path(path).is_some()
        && let Ok(fp) = source_fingerprint(path)
    {
        return Ok(fp);
    }
    sha256_file(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{default_project_for_source, open_source};

    #[test]
    fn relinks_moved_source_by_fingerprint_and_requires_decision_on_change() {
        let dir = std::env::temp_dir().join(format!("isogaze-relink-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("moved")).unwrap();
        let fixture =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        let original = dir.join("cube.vtu");
        fs::copy(&fixture, &original).unwrap();

        let manifest = dir.join("project.json");
        let source = open_source(&original).unwrap();
        let project = default_project_for_source(&source, &manifest).unwrap();
        project.save_atomic(&manifest).unwrap();

        let moved_same = dir.join("moved/cube.vtu");
        fs::rename(&original, &moved_same).unwrap();

        let candidates = find_relink_candidates(
            &manifest,
            "cube.vtu",
            Some(&project.source_sha256),
            &[dir.join("moved")],
        )
        .unwrap();
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].fingerprint_matches);

        let outcome = relink_preview_source(
            &manifest,
            &moved_same,
            RelinkDecision::RequireMatchingFingerprint,
        )
        .unwrap();
        assert!(!outcome.content_changed);
        assert_eq!(outcome.new_path, "moved/cube.vtu");

        let changed = dir.join("moved/cube-edited.vtu");
        let mut content = fs::read_to_string(&moved_same).unwrap();
        content.push('\n');
        fs::write(&changed, content).unwrap();

        assert!(matches!(
            relink_preview_source(
                &manifest,
                &changed,
                RelinkDecision::RequireMatchingFingerprint
            ),
            Err(RelinkError::ContentChangedRequiresDecision { .. })
        ));

        let accepted =
            relink_preview_source(&manifest, &changed, RelinkDecision::AcceptChangedContent)
                .unwrap();
        assert!(accepted.content_changed);
        assert_eq!(accepted.new_path, "moved/cube-edited.vtu");

        let _ = fs::remove_dir_all(&dir);
    }
}
