use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use thiserror::Error;

use crate::journal::MAX_JOURNAL_BYTES;
use crate::project::{PreviewProject, ProjectError, sha256_bytes};
use crate::project_lock::{resolve_project_path, unix_timestamp_ms};
use crate::sidecar::{read_regular, replace_regular};

pub const AUTOSAVE_VERSION: u32 = 1;
pub const MAX_AUTOSAVE_INTERVAL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutosaveRecord {
    pub version: u32,
    pub saved_at_ms: u64,
    pub base_manifest_sha256: String,
    pub manifest_json: String,
    pub manifest_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutosaveStatus {
    pub path: PathBuf,
    pub saved_at_ms: u64,
    pub base_manifest_sha256: String,
    pub matches_current_manifest: bool,
    pub differs_from_saved: bool,
}

#[derive(Debug, Error)]
pub enum AutosaveError {
    #[error("autosave interval {requested_ms} ms must be between 1 ms and {max_ms} ms")]
    InvalidInterval { requested_ms: u128, max_ms: u128 },
    #[error("autosave I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("project validation error: {0}")]
    Project(#[from] ProjectError),
    #[error("malformed autosave at {path}: {reason}")]
    Malformed { path: PathBuf, reason: String },
    #[error("autosave not found at {path}")]
    NotFound { path: PathBuf },
}

pub fn autosave_path_for(project_path: &Path) -> PathBuf {
    let mut path = project_path.as_os_str().to_owned();
    path.push(".autosave.json");
    PathBuf::from(path)
}

#[derive(Debug)]
pub struct AutosaveSession {
    project_path: PathBuf,
    interval: Duration,
    last_saved_at: Option<Instant>,
    dirty_draft: Option<PreviewProject>,
    base_manifest_sha256: String,
}

impl AutosaveSession {
    pub fn new(project_path: PathBuf, interval: Duration) -> Result<Self, AutosaveError> {
        if interval.is_zero() || interval > MAX_AUTOSAVE_INTERVAL {
            return Err(AutosaveError::InvalidInterval {
                requested_ms: interval.as_millis(),
                max_ms: MAX_AUTOSAVE_INTERVAL.as_millis(),
            });
        }
        let project_path = resolve_project_path(&project_path);
        let base_manifest_sha256 = current_manifest_sha256(&project_path).unwrap_or_default();
        Ok(Self {
            project_path,
            interval,
            last_saved_at: None,
            dirty_draft: None,
            base_manifest_sha256,
        })
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    pub fn mark_dirty(&mut self, draft: PreviewProject) {
        self.dirty_draft = Some(draft);
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty_draft.is_some()
    }

    pub fn tick(&mut self, now: Instant) -> Result<bool, AutosaveError> {
        if self.dirty_draft.is_none() {
            return Ok(false);
        }
        if let Some(last) = self.last_saved_at
            && now.saturating_duration_since(last) < self.interval
        {
            return Ok(false);
        }
        self.flush_now(now)
    }

    pub fn flush_now(&mut self, now: Instant) -> Result<bool, AutosaveError> {
        let Some(draft) = &self.dirty_draft else {
            return Ok(false);
        };
        write_autosave(&self.project_path, draft, &self.base_manifest_sha256)?;
        self.last_saved_at = Some(now);
        Ok(true)
    }

    pub fn clear_after_commit(&mut self) -> Result<(), AutosaveError> {
        self.dirty_draft = None;
        self.last_saved_at = None;
        self.base_manifest_sha256 = current_manifest_sha256(&self.project_path).unwrap_or_default();
        let _ = discard_autosave(&self.project_path)?;
        Ok(())
    }
}

pub fn write_autosave(
    project_path: &Path,
    draft: &PreviewProject,
    base_manifest_sha256: &str,
) -> Result<AutosaveRecord, AutosaveError> {
    let manifest_json = draft.to_json()?;
    let manifest_sha256 = sha256_bytes(manifest_json.as_bytes());
    let saved_at_ms = unix_timestamp_ms();
    let payload = json!({
        "version": AUTOSAVE_VERSION,
        "saved_at_ms": saved_at_ms,
        "base_manifest_sha256": base_manifest_sha256,
        "manifest_json": manifest_json,
        "manifest_sha256": manifest_sha256,
    })
    .to_string();
    let path = autosave_path_for(project_path);
    replace_regular(&path, payload.as_bytes()).map_err(|source| AutosaveError::Io {
        path: path.clone(),
        source,
    })?;
    Ok(AutosaveRecord {
        version: AUTOSAVE_VERSION,
        saved_at_ms,
        base_manifest_sha256: base_manifest_sha256.to_owned(),
        manifest_json,
        manifest_sha256,
    })
}

pub fn load_autosave(
    project_path: &Path,
) -> Result<(AutosaveRecord, PreviewProject), AutosaveError> {
    let path = autosave_path_for(project_path);
    let raw = match read_regular(&path, MAX_JOURNAL_BYTES) {
        Ok(Some(raw)) => raw,
        Ok(None) => return Err(AutosaveError::NotFound { path }),
        Err(source) => return Err(AutosaveError::Io { path, source }),
    };
    let value: Value = serde_json::from_slice(&raw).map_err(|err| AutosaveError::Malformed {
        path: path.clone(),
        reason: err.to_string(),
    })?;
    let version = value
        .get("version")
        .and_then(|v| v.as_u64())
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| AutosaveError::Malformed {
            path: path.clone(),
            reason: "missing version".to_string(),
        })?;
    if version != AUTOSAVE_VERSION {
        return Err(AutosaveError::Malformed {
            path: path.clone(),
            reason: format!("unsupported autosave version {version}"),
        });
    }
    let saved_at_ms = value
        .get("saved_at_ms")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| AutosaveError::Malformed {
            path: path.clone(),
            reason: "missing saved_at_ms".to_string(),
        })?;
    let base_manifest_sha256 = value
        .get("base_manifest_sha256")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AutosaveError::Malformed {
            path: path.clone(),
            reason: "missing base_manifest_sha256".to_string(),
        })?
        .to_owned();
    let manifest_json = value
        .get("manifest_json")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AutosaveError::Malformed {
            path: path.clone(),
            reason: "missing manifest_json".to_string(),
        })?
        .to_owned();
    let manifest_sha256 = value
        .get("manifest_sha256")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AutosaveError::Malformed {
            path: path.clone(),
            reason: "missing manifest_sha256".to_string(),
        })?
        .to_owned();
    if sha256_bytes(manifest_json.as_bytes()) != manifest_sha256 {
        return Err(AutosaveError::Malformed {
            path,
            reason: "autosave checksum mismatch".to_string(),
        });
    }
    let project = PreviewProject::from_json(&manifest_json)?;
    Ok((
        AutosaveRecord {
            version,
            saved_at_ms,
            base_manifest_sha256,
            manifest_json,
            manifest_sha256,
        },
        project,
    ))
}

pub fn inspect_autosave(project_path: &Path) -> Result<Option<AutosaveStatus>, AutosaveError> {
    let path = autosave_path_for(project_path);
    let record = match load_autosave(project_path) {
        Ok((record, _)) => record,
        Err(AutosaveError::NotFound { .. }) => return Ok(None),
        Err(error) => return Err(error),
    };
    let current = current_manifest_sha256(project_path);
    let matches_current_manifest = current
        .as_deref()
        .is_some_and(|sha| sha == record.base_manifest_sha256);
    let differs_from_saved = current
        .as_deref()
        .is_none_or(|sha| sha != record.manifest_sha256);
    Ok(Some(AutosaveStatus {
        path,
        saved_at_ms: record.saved_at_ms,
        base_manifest_sha256: record.base_manifest_sha256,
        matches_current_manifest,
        differs_from_saved,
    }))
}

pub fn discard_autosave(project_path: &Path) -> Result<bool, AutosaveError> {
    let path = autosave_path_for(project_path);
    match fs::remove_file(&path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(AutosaveError::Io { path, source }),
    }
}

fn current_manifest_sha256(project_path: &Path) -> Option<String> {
    let raw = fs::read(project_path).ok()?;
    Some(sha256_bytes(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Association;
    use crate::project::{
        ContourSpec, ManifestExtensions, PROJECT_SCHEMA_VERSION, QualityMode, SliceSpec,
        SourceKind, ThresholdSpec,
    };

    fn sample_project(name: &str) -> PreviewProject {
        PreviewProject {
            schema_version: PROJECT_SCHEMA_VERSION,
            name: name.to_string(),
            source_path: "cube.vtu".to_string(),
            source_kind: SourceKind::Vtu,
            source_sha256: "b".repeat(64),
            selected_frame_index: 0,
            selected_time: None,
            display_field: "pressure".to_string(),
            display_association: Association::Point,
            quality: QualityMode::Exact,
            slice: SliceSpec {
                field: "pressure".to_string(),
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            },
            contour: ContourSpec {
                field: "pressure".to_string(),
                isovalue: 100.0,
            },
            threshold: ThresholdSpec {
                field: "pressure".to_string(),
                minimum: 90.0,
                maximum: 110.0,
            },
            probe_point: [0.5, 0.5, 0.5],
            history_field: "pressure".to_string(),
            extensions: ManifestExtensions::default(),
        }
    }

    #[test]
    fn autosave_respects_interval_and_never_overwrites_saved_manifest() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-autosave-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("project.json");

        let saved = sample_project("saved");
        saved.save_atomic(&manifest).unwrap();
        let saved_bytes = fs::read(&manifest).unwrap();

        assert!(matches!(
            AutosaveSession::new(manifest.clone(), Duration::from_secs(31)),
            Err(AutosaveError::InvalidInterval { .. })
        ));

        let mut session = AutosaveSession::new(manifest.clone(), Duration::from_secs(30)).unwrap();
        let t0 = Instant::now();
        assert!(!session.tick(t0).unwrap());

        let draft = sample_project("uncommitted-draft");
        session.mark_dirty(draft.clone());
        assert!(session.tick(t0).unwrap());
        assert!(!session.tick(t0 + Duration::from_secs(10)).unwrap());
        assert!(session.tick(t0 + Duration::from_secs(30)).unwrap());

        assert_eq!(fs::read(&manifest).unwrap(), saved_bytes);

        let status = inspect_autosave(&manifest).unwrap().unwrap();
        assert!(status.matches_current_manifest);
        assert!(status.differs_from_saved);
        let (_, loaded) = load_autosave(&manifest).unwrap();
        assert_eq!(loaded, draft);

        session.clear_after_commit().unwrap();
        assert!(inspect_autosave(&manifest).unwrap().is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
