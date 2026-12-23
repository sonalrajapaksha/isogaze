use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use thiserror::Error;

use crate::project::{PreviewProject, ProjectError, sha256_bytes};
use crate::project_lock::{ProjectLock, beside, unix_timestamp_ms};
use crate::sidecar::{keep_copy, open_regular, read_regular, replace_regular};

pub const MAX_JOURNAL_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_RETAINED_HISTORY: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JournalEntryKind {
    Edit {
        summary: String,
    },
    Checkpoint {
        manifest_sha256: String,
    },
    Relink {
        input: String,
        previous_path: String,
        new_path: String,
        content_changed: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    pub sequence: u64,
    pub timestamp_ms: u64,
    pub kind: JournalEntryKind,
    pub base_manifest_sha256: String,
    pub manifest_json: String,
    pub manifest_sha256: String,
    pub prev_entry_sha256: String,
    pub entry_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscardedTail {
    pub line_number: usize,
    pub byte_offset: u64,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestConflict {
    pub disk_sha256: String,
    pub expected_base_sha256: String,
    pub journal_latest_sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReplayOutcome {
    pub entries: Vec<JournalEntry>,
    pub latest_project: Option<PreviewProject>,
    pub latest_sequence: u64,
    pub checkpoint_sequence: u64,
    pub uncheckpointed_count: usize,
    pub discarded_tail: Option<DiscardedTail>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointResult {
    pub sequence: u64,
    pub manifest_sha256: String,
    pub prior_snapshot_saved: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecoveryResult {
    pub replay: ReplayOutcome,
    pub journal_truncated: bool,
    pub manifest_restored: bool,
    pub manifest_conflict: Option<ManifestConflict>,
    pub damaged_manifest: Option<PathBuf>,
}

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("journal I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(
        "journal {path} exceeds the {limit_bytes}-byte read limit. Move the .journal.jsonl file beside the project to another folder to start a new journal. The project file stays as it is"
    )]
    SizeLimitExceeded { path: PathBuf, limit_bytes: u64 },
    #[error("project validation error: {0}")]
    Project(#[from] ProjectError),
    #[error("{0}")]
    ManifestNotSynced(ProjectError),
    #[error(
        "corrupt journal entry at line {line_number}: {reason}. Move the .journal.jsonl file beside the project to another folder to start a new journal. The project file stays as it is"
    )]
    CorruptEntry { line_number: usize, reason: String },
    #[error(
        "journal sequence gap at line {line_number}: expected {expected}, found {actual}. Move the .journal.jsonl file beside the project to another folder to start a new journal. The project file stays as it is"
    )]
    SequenceGap {
        line_number: usize,
        expected: u64,
        actual: u64,
    },
    #[error(
        "the project journal ends in a partial entry at line {line_number}: {reason}. Run `isogaze project recover` first"
    )]
    UnrecoveredTail { line_number: usize, reason: String },
    #[error(
        "the project journal holds an edit that is not in the project file yet. Run `isogaze project recover` first. If that reports a conflict, `isogaze project checkpoint` keeps the project file as it is"
    )]
    PendingEdit,
    #[error("journal sequence {0} not found")]
    SequenceNotFound(u64),
    #[error("prior snapshot does not exist at {path}")]
    MissingPriorSnapshot { path: PathBuf },
}

pub fn journal_path_for(project_path: &Path) -> PathBuf {
    beside(project_path, ".journal.jsonl")
}

pub fn prior_snapshot_path_for(project_path: &Path) -> PathBuf {
    beside(project_path, ".prev.json")
}

pub fn damaged_manifest_path_for(project_path: &Path) -> PathBuf {
    beside(project_path, ".damaged.json")
}

#[derive(Debug)]
pub struct ManifestUpdate<'a> {
    project_path: &'a Path,
    base_manifest_sha256: String,
    prior_snapshot_saved: bool,
}

impl<'a> ManifestUpdate<'a> {
    pub fn begin(lock: &'a ProjectLock) -> Result<Self, JournalError> {
        settle_pending_edit(lock.project_path())?;
        let prior_snapshot_saved = save_prior_snapshot_if_present(lock.project_path())?;
        Ok(Self {
            prior_snapshot_saved,
            ..Self::resume(lock)?
        })
    }

    pub fn resume(lock: &'a ProjectLock) -> Result<Self, JournalError> {
        settle_pending_edit(lock.project_path())?;
        Ok(Self {
            project_path: lock.project_path(),
            base_manifest_sha256: current_manifest_sha256(lock.project_path())?,
            prior_snapshot_saved: false,
        })
    }

    pub fn commit(self) -> Result<CheckpointResult, JournalError> {
        checkpoint_stored_manifest(
            self.project_path,
            self.base_manifest_sha256,
            self.prior_snapshot_saved,
        )
    }
}

pub fn require_settled(project_path: &Path) -> Result<(), JournalError> {
    edit_without_checkpoint(project_path).map(drop)
}

pub fn settle_pending_edit(project_path: &Path) -> Result<(), JournalError> {
    match edit_without_checkpoint(project_path)? {
        Some(edit) => {
            checkpoint_stored_manifest(project_path, edit.base_manifest_sha256, false).map(drop)
        }
        None => Ok(()),
    }
}

fn edit_without_checkpoint(project_path: &Path) -> Result<Option<JournalEntry>, JournalError> {
    let mut replay = replay_journal(project_path)?;
    require_complete(&replay)?;
    let latest = replay
        .entries
        .pop()
        .filter(|_| replay.uncheckpointed_count > 0);
    match latest {
        Some(latest) if current_manifest_sha256(project_path)? != latest.manifest_sha256 => {
            Err(JournalError::PendingEdit)
        }
        latest => Ok(latest),
    }
}

fn require_complete(replay: &ReplayOutcome) -> Result<(), JournalError> {
    match &replay.discarded_tail {
        Some(tail) => Err(JournalError::UnrecoveredTail {
            line_number: tail.line_number,
            reason: tail.reason.clone(),
        }),
        None => Ok(()),
    }
}

pub fn append_edit(
    project_path: &Path,
    project: &PreviewProject,
    summary: impl Into<String>,
) -> Result<JournalEntry, JournalError> {
    let base_sha = current_manifest_sha256(project_path)?;
    append_entry(
        project_path,
        project,
        base_sha,
        JournalEntryKind::Edit {
            summary: summary.into(),
        },
    )
}

pub fn append_relink(
    project_path: &Path,
    project: &PreviewProject,
    input: impl Into<String>,
    previous_path: impl Into<String>,
    new_path: impl Into<String>,
    content_changed: bool,
) -> Result<JournalEntry, JournalError> {
    let base_sha = current_manifest_sha256(project_path)?;
    append_entry(
        project_path,
        project,
        base_sha,
        JournalEntryKind::Relink {
            input: input.into(),
            previous_path: previous_path.into(),
            new_path: new_path.into(),
            content_changed,
        },
    )
}

pub fn checkpoint_atomic(
    project_path: &Path,
    project: &PreviewProject,
) -> Result<CheckpointResult, JournalError> {
    require_complete(&replay_journal(project_path)?)?;
    let base_sha = current_manifest_sha256(project_path)?;
    let prior_snapshot_saved = save_prior_snapshot_if_present(project_path)?;
    let unsynced = replace_manifest(project_path, project)?;
    let checkpoint = append_checkpoint(project_path, project, base_sha, prior_snapshot_saved)?;
    unsynced.map_or(Ok(checkpoint), Err)
}

fn replace_manifest(
    project_path: &Path,
    project: &PreviewProject,
) -> Result<Option<JournalError>, JournalError> {
    match project.save_atomic(project_path) {
        Ok(()) => Ok(None),
        Err(error @ ProjectError::ReplacedNotSynced(_)) => {
            Ok(Some(JournalError::ManifestNotSynced(error)))
        }
        Err(error) => Err(error.into()),
    }
}

fn checkpoint_stored_manifest(
    project_path: &Path,
    base_manifest_sha256: String,
    prior_snapshot_saved: bool,
) -> Result<CheckpointResult, JournalError> {
    let raw = fs::read_to_string(project_path).map_err(|source| JournalError::Io {
        path: project_path.to_path_buf(),
        source,
    })?;
    append_checkpoint(
        project_path,
        &PreviewProject::from_json(&raw)?,
        base_manifest_sha256,
        prior_snapshot_saved,
    )
}

fn append_checkpoint(
    project_path: &Path,
    project: &PreviewProject,
    base_manifest_sha256: String,
    prior_snapshot_saved: bool,
) -> Result<CheckpointResult, JournalError> {
    let manifest_sha256 = sha256_bytes(project.to_json()?.as_bytes());
    let entry = append_entry(
        project_path,
        project,
        base_manifest_sha256,
        JournalEntryKind::Checkpoint {
            manifest_sha256: manifest_sha256.clone(),
        },
    )?;
    Ok(CheckpointResult {
        sequence: entry.sequence,
        manifest_sha256,
        prior_snapshot_saved,
    })
}

pub fn restore_prior_snapshot(project_path: &Path) -> Result<PreviewProject, JournalError> {
    let prev_path = prior_snapshot_path_for(project_path);
    match read_regular(&prev_path, MAX_JOURNAL_BYTES) {
        Ok(Some(raw)) => Ok(PreviewProject::from_json(&String::from_utf8_lossy(&raw))?),
        Ok(None) => Err(JournalError::MissingPriorSnapshot { path: prev_path }),
        Err(source) => Err(JournalError::Io {
            path: prev_path,
            source,
        }),
    }
}

pub fn replay_journal(project_path: &Path) -> Result<ReplayOutcome, JournalError> {
    let path = journal_path_for(project_path);
    match read_regular(&path, MAX_JOURNAL_BYTES) {
        Ok(Some(bytes)) => parse_journal_bytes(&bytes),
        Ok(None) => Ok(ReplayOutcome::default()),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
            Err(JournalError::SizeLimitExceeded {
                path,
                limit_bytes: MAX_JOURNAL_BYTES,
            })
        }
        Err(source) => Err(JournalError::Io { path, source }),
    }
}

pub fn recover_journal(project_path: &Path) -> Result<RecoveryResult, JournalError> {
    let journal_path = journal_path_for(project_path);
    let replay = replay_journal(project_path)?;
    let manifest = read_manifest(project_path)?;
    let mut journal_truncated = false;
    if let Some(tail) = &replay.discarded_tail {
        let file =
            open_regular(OpenOptions::new().write(true), &journal_path).map_err(|source| {
                JournalError::Io {
                    path: journal_path.clone(),
                    source,
                }
            })?;
        file.set_len(tail.byte_offset)
            .map_err(|source| JournalError::Io {
                path: journal_path.clone(),
                source,
            })?;
        file.sync_all().map_err(|source| JournalError::Io {
            path: journal_path,
            source,
        })?;
        journal_truncated = true;
    }

    let mut manifest_restored = false;
    let mut manifest_conflict = None;
    let mut damaged_manifest = None;
    let mut settled = false;
    let mut unsynced = None;
    let found_sha256 = manifest.sha256();
    match (manifest, &replay.latest_project, replay.entries.last()) {
        (StoredManifest::Valid(disk_sha), Some(latest), Some(latest_entry))
            if replay.uncheckpointed_count > 0 =>
        {
            let expected_base = replay
                .entries
                .iter()
                .find(|entry| entry.sequence > replay.checkpoint_sequence)
                .map_or("", |entry| entry.base_manifest_sha256.as_str());
            if disk_sha == latest_entry.manifest_sha256 {
                settled = true;
            } else if disk_sha == expected_base {
                save_prior_snapshot_if_present(project_path)?;
                unsynced = replace_manifest(project_path, latest)?;
                manifest_restored = true;
            } else {
                manifest_conflict = Some(ManifestConflict {
                    disk_sha256: disk_sha,
                    expected_base_sha256: expected_base.to_owned(),
                    journal_latest_sha256: latest_entry.manifest_sha256.clone(),
                });
            }
        }
        (StoredManifest::Valid(_), _, _) => {}
        (StoredManifest::Missing, Some(latest), _) => {
            unsynced = replace_manifest(project_path, latest)?;
            manifest_restored = true;
        }
        (StoredManifest::Damaged { bytes, .. }, Some(latest), _) => {
            let name = damaged_manifest_path_for(project_path);
            let kept = keep_copy(&name, &bytes)
                .map_err(|source| JournalError::Io { path: name, source })?;
            unsynced = replace_manifest(project_path, latest)?;
            manifest_restored = true;
            damaged_manifest = Some(kept);
        }
        (StoredManifest::Missing, None, _) => {
            return Err(JournalError::Io {
                path: project_path.to_path_buf(),
                source: io::ErrorKind::NotFound.into(),
            });
        }
        (StoredManifest::Damaged { error, .. }, None, _) => return Err(error.into()),
    }

    if manifest_restored || settled {
        checkpoint_stored_manifest(project_path, found_sha256, false)?;
    }
    if let Some(error) = unsynced {
        return Err(error);
    }

    Ok(RecoveryResult {
        replay,
        journal_truncated,
        manifest_restored,
        manifest_conflict,
        damaged_manifest,
    })
}

pub fn replay_to_sequence(
    project_path: &Path,
    target_sequence: u64,
) -> Result<PreviewProject, JournalError> {
    let outcome = replay_journal(project_path)?;
    let entry = outcome
        .entries
        .iter()
        .find(|e| e.sequence == target_sequence)
        .ok_or(JournalError::SequenceNotFound(target_sequence))?;
    Ok(PreviewProject::from_json(&entry.manifest_json)?)
}

enum StoredManifest {
    Missing,
    Damaged { bytes: Vec<u8>, error: ProjectError },
    Valid(String),
}

impl StoredManifest {
    fn sha256(&self) -> String {
        match self {
            Self::Valid(sha256) => sha256.clone(),
            Self::Missing | Self::Damaged { .. } => String::new(),
        }
    }
}

fn read_manifest(project_path: &Path) -> Result<StoredManifest, JournalError> {
    let bytes = match fs::read(project_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(StoredManifest::Missing);
        }
        Err(source) => {
            return Err(JournalError::Io {
                path: project_path.to_path_buf(),
                source,
            });
        }
    };
    match PreviewProject::from_json(&String::from_utf8_lossy(&bytes)) {
        Ok(project) => Ok(StoredManifest::Valid(sha256_bytes(
            project.to_json()?.as_bytes(),
        ))),
        Err(error @ ProjectError::UnsupportedSchemaVersion { .. }) => Err(error.into()),
        Err(error) => Ok(StoredManifest::Damaged { bytes, error }),
    }
}

fn current_manifest_sha256(project_path: &Path) -> Result<String, JournalError> {
    read_manifest(project_path).map(|manifest| manifest.sha256())
}

fn append_entry(
    project_path: &Path,
    project: &PreviewProject,
    base_manifest_sha256: String,
    kind: JournalEntryKind,
) -> Result<JournalEntry, JournalError> {
    let manifest_json = project.to_json()?;
    let manifest_sha256 = sha256_bytes(manifest_json.as_bytes());
    let outcome = replay_journal(project_path)?;
    require_complete(&outcome)?;
    let sequence = outcome.latest_sequence + 1;
    let prev_entry_sha256 = outcome
        .entries
        .last()
        .map_or_else(String::new, |e| e.entry_sha256.clone());
    let timestamp_ms = unix_timestamp_ms();
    let entry_sha256 = compute_entry_sha256(
        sequence,
        timestamp_ms,
        &kind,
        &base_manifest_sha256,
        &manifest_sha256,
        &prev_entry_sha256,
    );
    let entry = JournalEntry {
        sequence,
        timestamp_ms,
        kind,
        base_manifest_sha256,
        manifest_json,
        manifest_sha256,
        prev_entry_sha256,
        entry_sha256,
    };
    store_entry(project_path, &outcome.entries, &entry)?;
    Ok(entry)
}

fn store_entry(
    project_path: &Path,
    earlier: &[JournalEntry],
    entry: &JournalEntry,
) -> Result<(), JournalError> {
    let path = journal_path_for(project_path);
    let failed = |source| JournalError::Io {
        path: path.clone(),
        source,
    };
    let line = serialize_entry(entry);
    let mut file =
        open_regular(OpenOptions::new().create(true).append(true), &path).map_err(failed)?;
    let length = file.metadata().map_err(failed)?.len();
    let added = line.len() as u64 + 1;
    if added > MAX_JOURNAL_BYTES {
        return Err(JournalError::SizeLimitExceeded {
            path,
            limit_bytes: MAX_JOURNAL_BYTES,
        });
    }
    if earlier.len() < MAX_RETAINED_HISTORY && length + added <= MAX_JOURNAL_BYTES {
        return write_entry_line(&mut file, &line)
            .and_then(|()| file.sync_all())
            .map_err(|source| {
                let _ = file.set_len(length);
                failed(source)
            });
    }
    drop(file);
    let mut kept = vec![line];
    let mut bytes = added;
    for entry in earlier.iter().rev().take(MAX_RETAINED_HISTORY - 1) {
        let line = serialize_entry(entry);
        bytes += line.len() as u64 + 1;
        if bytes > MAX_JOURNAL_BYTES {
            break;
        }
        kept.push(line);
    }
    kept.reverse();
    replace_regular(&path, (kept.join("\n") + "\n").as_bytes()).map_err(failed)
}

pub(crate) fn write_entry_line(writer: &mut impl Write, line: &str) -> io::Result<()> {
    writer.write_all(line.as_bytes())?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn save_prior_snapshot_if_present(project_path: &Path) -> Result<bool, JournalError> {
    if !project_path.exists() {
        return Ok(false);
    }
    let raw = fs::read_to_string(project_path).map_err(|source| JournalError::Io {
        path: project_path.to_path_buf(),
        source,
    })?;
    if PreviewProject::from_json(&raw).is_err() {
        return Ok(false);
    }
    let prev_path = prior_snapshot_path_for(project_path);
    replace_regular(&prev_path, raw.as_bytes()).map_err(|source| JournalError::Io {
        path: prev_path,
        source,
    })?;
    Ok(true)
}

fn compute_entry_sha256(
    sequence: u64,
    timestamp_ms: u64,
    kind: &JournalEntryKind,
    base_manifest_sha256: &str,
    manifest_sha256: &str,
    prev_entry_sha256: &str,
) -> String {
    let payload = json!({
        "sequence": sequence,
        "timestamp_ms": timestamp_ms,
        "kind": kind_to_json(kind),
        "base_manifest_sha256": base_manifest_sha256,
        "manifest_sha256": manifest_sha256,
        "prev_entry_sha256": prev_entry_sha256,
    })
    .to_string();
    sha256_bytes(payload.as_bytes())
}

fn kind_to_json(kind: &JournalEntryKind) -> Value {
    match kind {
        JournalEntryKind::Edit { summary } => json!({
            "type": "edit",
            "summary": summary,
        }),
        JournalEntryKind::Checkpoint { manifest_sha256 } => json!({
            "type": "checkpoint",
            "manifest_sha256": manifest_sha256,
        }),
        JournalEntryKind::Relink {
            input,
            previous_path,
            new_path,
            content_changed,
        } => json!({
            "type": "relink",
            "input": input,
            "previous_path": previous_path,
            "new_path": new_path,
            "content_changed": content_changed,
        }),
    }
}

fn kind_from_json(value: &Value) -> Result<JournalEntryKind, String> {
    let kind_type = value
        .get("type")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "missing kind.type".to_string())?;
    match kind_type {
        "edit" => {
            let summary = value
                .get("summary")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing edit summary".to_string())?
                .to_owned();
            Ok(JournalEntryKind::Edit { summary })
        }
        "checkpoint" => {
            let manifest_sha256 = value
                .get("manifest_sha256")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing checkpoint manifest_sha256".to_string())?
                .to_owned();
            Ok(JournalEntryKind::Checkpoint { manifest_sha256 })
        }
        "relink" => {
            let input = value
                .get("input")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing relink input".to_string())?
                .to_owned();
            let previous_path = value
                .get("previous_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing relink previous_path".to_string())?
                .to_owned();
            let new_path = value
                .get("new_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "missing relink new_path".to_string())?
                .to_owned();
            let content_changed = value
                .get("content_changed")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| "missing relink content_changed".to_string())?;
            Ok(JournalEntryKind::Relink {
                input,
                previous_path,
                new_path,
                content_changed,
            })
        }
        other => Err(format!("unsupported journal entry kind '{other}'")),
    }
}

fn serialize_entry(entry: &JournalEntry) -> String {
    json!({
        "sequence": entry.sequence,
        "timestamp_ms": entry.timestamp_ms,
        "kind": kind_to_json(&entry.kind),
        "base_manifest_sha256": entry.base_manifest_sha256,
        "manifest_json": entry.manifest_json,
        "manifest_sha256": entry.manifest_sha256,
        "prev_entry_sha256": entry.prev_entry_sha256,
        "entry_sha256": entry.entry_sha256,
    })
    .to_string()
}

fn parse_journal_bytes(bytes: &[u8]) -> Result<ReplayOutcome, JournalError> {
    let mut entries: Vec<JournalEntry> = Vec::new();
    let mut latest_project = None;
    let mut checkpoint_sequence = 0_u64;
    let mut discarded_tail = None;

    let mut offset = 0_usize;
    let mut line_number = 0_usize;
    while offset < bytes.len() {
        line_number += 1;
        let line_start = offset;
        let newline_pos = bytes[offset..].iter().position(|&b| b == b'\n');
        let (line_bytes, next_offset, has_newline) = match newline_pos {
            Some(rel) => (&bytes[offset..offset + rel], offset + rel + 1, true),
            None => (&bytes[offset..], bytes.len(), false),
        };
        let is_last_line = next_offset >= bytes.len();
        offset = next_offset;

        if line_bytes.is_empty() && has_newline {
            continue;
        }

        let expected_sequence = entries.last().map(|e| e.sequence + 1);
        let expected_prev = entries.last().map(|e| e.entry_sha256.as_str());

        if !has_newline {
            discarded_tail = Some(DiscardedTail {
                line_number,
                byte_offset: line_start as u64,
                reason: "unterminated final journal record (missing newline)".to_string(),
            });
            break;
        }

        match parse_and_validate_line(line_bytes, expected_sequence, expected_prev) {
            Ok((entry, project)) => {
                if matches!(entry.kind, JournalEntryKind::Checkpoint { .. }) {
                    checkpoint_sequence = entry.sequence;
                }
                entries.push(entry);
                latest_project = Some(project);
            }
            Err(LineError::SequenceGap { expected, actual }) => {
                if is_last_line {
                    discarded_tail = Some(DiscardedTail {
                        line_number,
                        byte_offset: line_start as u64,
                        reason: format!(
                            "sequence mismatch on final record: expected {expected}, found {actual}"
                        ),
                    });
                    break;
                }
                return Err(JournalError::SequenceGap {
                    line_number,
                    expected,
                    actual,
                });
            }
            Err(LineError::Corrupt(reason)) => {
                if is_last_line {
                    discarded_tail = Some(DiscardedTail {
                        line_number,
                        byte_offset: line_start as u64,
                        reason,
                    });
                    break;
                }
                return Err(JournalError::CorruptEntry {
                    line_number,
                    reason,
                });
            }
        }
    }

    let latest_sequence = entries.last().map_or(0, |e| e.sequence);
    let uncheckpointed_count = entries
        .iter()
        .filter(|e| e.sequence > checkpoint_sequence)
        .count();

    Ok(ReplayOutcome {
        entries,
        latest_project,
        latest_sequence,
        checkpoint_sequence,
        uncheckpointed_count,
        discarded_tail,
    })
}

enum LineError {
    Corrupt(String),
    SequenceGap { expected: u64, actual: u64 },
}

fn parse_and_validate_line(
    line_bytes: &[u8],
    expected_sequence: Option<u64>,
    expected_prev: Option<&str>,
) -> Result<(JournalEntry, PreviewProject), LineError> {
    let text = std::str::from_utf8(line_bytes)
        .map_err(|_| LineError::Corrupt("invalid UTF-8 in journal line".to_string()))?;
    let value: Value = serde_json::from_str(text)
        .map_err(|err| LineError::Corrupt(format!("malformed JSON: {err}")))?;
    let sequence = value
        .get("sequence")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| LineError::Corrupt("missing sequence".to_string()))?;
    if sequence == 0 {
        return Err(LineError::SequenceGap {
            expected: 1,
            actual: 0,
        });
    }
    if let Some(expected) = expected_sequence
        && sequence != expected
    {
        return Err(LineError::SequenceGap {
            expected,
            actual: sequence,
        });
    }
    let timestamp_ms = value
        .get("timestamp_ms")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| LineError::Corrupt("missing timestamp_ms".to_string()))?;
    let kind_val = value
        .get("kind")
        .ok_or_else(|| LineError::Corrupt("missing kind".to_string()))?;
    let kind = kind_from_json(kind_val).map_err(LineError::Corrupt)?;
    let base_manifest_sha256 = value
        .get("base_manifest_sha256")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_owned();
    let manifest_json = value
        .get("manifest_json")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LineError::Corrupt("missing manifest_json".to_string()))?
        .to_owned();
    let manifest_sha256 = value
        .get("manifest_sha256")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LineError::Corrupt("missing manifest_sha256".to_string()))?
        .to_owned();
    let prev_entry_sha256 = value
        .get("prev_entry_sha256")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LineError::Corrupt("missing prev_entry_sha256".to_string()))?
        .to_owned();
    let entry_sha256 = value
        .get("entry_sha256")
        .and_then(|v| v.as_str())
        .ok_or_else(|| LineError::Corrupt("missing entry_sha256".to_string()))?
        .to_owned();

    if let Some(expected_prev) = expected_prev {
        if prev_entry_sha256 != expected_prev {
            return Err(LineError::Corrupt(
                "previous entry hash chain mismatch".to_string(),
            ));
        }
    } else if sequence == 1 && !prev_entry_sha256.is_empty() {
        return Err(LineError::Corrupt(
            "sequence 1 must have empty prev_entry_sha256".to_string(),
        ));
    }
    let observed_manifest_sha256 = sha256_bytes(manifest_json.as_bytes());
    if observed_manifest_sha256 != manifest_sha256 {
        return Err(LineError::Corrupt(
            "manifest_sha256 does not match manifest_json".to_string(),
        ));
    }
    let expected_entry_sha256 = compute_entry_sha256(
        sequence,
        timestamp_ms,
        &kind,
        &base_manifest_sha256,
        &manifest_sha256,
        &prev_entry_sha256,
    );
    if entry_sha256 != expected_entry_sha256 {
        return Err(LineError::Corrupt(
            "entry_sha256 checksum mismatch".to_string(),
        ));
    }
    let project = PreviewProject::from_json(&manifest_json)
        .map_err(|err| LineError::Corrupt(format!("invalid project manifest: {err}")))?;

    Ok((
        JournalEntry {
            sequence,
            timestamp_ms,
            kind,
            base_manifest_sha256,
            manifest_json,
            manifest_sha256,
            prev_entry_sha256,
            entry_sha256,
        },
        project,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Association;
    use crate::project::{
        ContourSpec, ManifestExtensions, PROJECT_SCHEMA_VERSION, QualityMode, SliceSpec,
        SourceKind, ThresholdSpec,
    };

    fn sample_project(name: &str, offset: f64) -> PreviewProject {
        PreviewProject {
            schema_version: PROJECT_SCHEMA_VERSION,
            name: name.to_string(),
            source_path: "cube.vtu".to_string(),
            source_kind: SourceKind::Vtu,
            source_sha256: "a".repeat(64),
            selected_frame_index: 0,
            selected_time: None,
            display_field: "pressure".to_string(),
            display_association: Association::Point,
            quality: QualityMode::Exact,
            slice: SliceSpec {
                field: "pressure".to_string(),
                normal: [0.0, 0.0, 1.0],
                offset,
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
    fn journals_checkpoints_replays_and_recovers_partial_tail() {
        let dir = std::env::temp_dir().join(format!("isogaze-journal-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("project.json");

        let p1 = sample_project("v1", 0.25);
        p1.save_atomic(&manifest).unwrap();
        let e1 = append_edit(&manifest, &p1, "initial").unwrap();
        assert_eq!(e1.sequence, 1);

        let p2 = sample_project("v2", 0.5);
        let cp = checkpoint_atomic(&manifest, &p2).unwrap();
        assert_eq!(cp.sequence, 2);
        assert!(cp.prior_snapshot_saved);
        assert_eq!(restore_prior_snapshot(&manifest).unwrap(), p1);

        let p3 = sample_project("v3", 0.75);
        let e3 = append_edit(&manifest, &p3, "move slice").unwrap();
        assert_eq!(e3.sequence, 3);

        let mut jfile = OpenOptions::new()
            .append(true)
            .open(journal_path_for(&manifest))
            .unwrap();
        jfile.write_all(b"{\"sequence\":4,\"truncated").unwrap();
        drop(jfile);

        let replay = replay_journal(&manifest).unwrap();
        assert_eq!(replay.latest_sequence, 3);
        assert_eq!(replay.checkpoint_sequence, 2);
        assert_eq!(replay.uncheckpointed_count, 1);
        assert!(replay.discarded_tail.is_some());
        assert_eq!(replay.latest_project.as_ref(), Some(&p3));

        assert!(matches!(
            append_edit(&manifest, &p3, "blocked by tail"),
            Err(JournalError::UnrecoveredTail { line_number: 4, .. })
        ));

        let recovered = recover_journal(&manifest).unwrap();
        assert!(recovered.journal_truncated);
        assert!(recovered.manifest_restored);
        assert!(recovered.manifest_conflict.is_none());
        assert_eq!(
            PreviewProject::from_json(&fs::read_to_string(&manifest).unwrap()).unwrap(),
            p3
        );
        assert_eq!(replay_to_sequence(&manifest, 1).unwrap(), p1);
        assert_eq!(replay_to_sequence(&manifest, 2).unwrap(), p2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_middle_entry_is_rejected_while_corrupt_final_entry_is_discarded() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-journal-corrupt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("project.json");

        let p1 = sample_project("v1", 0.1);
        let p2 = sample_project("v2", 0.2);
        let p3 = sample_project("v3", 0.3);
        append_edit(&manifest, &p1, "one").unwrap();
        append_edit(&manifest, &p2, "two").unwrap();
        append_edit(&manifest, &p3, "three").unwrap();

        let jpath = journal_path_for(&manifest);
        let original = fs::read_to_string(&jpath).unwrap();
        let mut lines: Vec<String> = original.lines().map(str::to_owned).collect();

        let mut bad_last = lines.clone();
        bad_last[2] = bad_last[2].replacen("\"three\"", "\"tampered\"", 1);
        fs::write(&jpath, format!("{}\n", bad_last.join("\n"))).unwrap();
        let replay = replay_journal(&manifest).unwrap();
        assert_eq!(replay.latest_sequence, 2);
        assert!(replay.discarded_tail.is_some());

        lines[1] = lines[1].replacen("\"two\"", "\"tampered\"", 1);
        fs::write(&jpath, format!("{}\n", lines.join("\n"))).unwrap();
        assert!(matches!(
            replay_journal(&manifest),
            Err(JournalError::CorruptEntry { line_number: 2, .. })
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn injected_disk_full_error_propagates_cleanly() {
        struct FullDisk;
        impl Write for FullDisk {
            fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                Err(io::Error::new(
                    io::ErrorKind::StorageFull,
                    "no space left on device",
                ))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut writer = FullDisk;
        let err = write_entry_line(&mut writer, "{}").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
    }

    #[test]
    fn recover_does_not_overwrite_newer_unjournaled_manifest_and_reports_conflict() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-journal-conflict-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("project.json");

        let p1 = sample_project("v1", 0.1);
        p1.save_atomic(&manifest).unwrap();
        let p2 = sample_project("v2-journaled", 0.2);
        append_edit(&manifest, &p2, "edit v2").unwrap();

        let p_newer = sample_project("v3-external-save", 0.9);
        p_newer.save_atomic(&manifest).unwrap();

        let recovered = recover_journal(&manifest).unwrap();
        assert!(!recovered.manifest_restored);
        assert!(recovered.manifest_conflict.is_some());
        assert_eq!(
            PreviewProject::from_json(&fs::read_to_string(&manifest).unwrap()).unwrap(),
            p_newer
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checkpoint_compacts_journal_to_bounded_history() {
        let dir =
            std::env::temp_dir().join(format!("isogaze-journal-compact-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("project.json");

        for i in 0..45_u32 {
            let p = sample_project(&format!("v{i}"), 0.1 + (i as f64) * 0.01);
            checkpoint_atomic(&manifest, &p).unwrap();
        }
        let replay = replay_journal(&manifest).unwrap();
        assert_eq!(replay.latest_sequence, 45);
        assert_eq!(replay.entries.len(), MAX_RETAINED_HISTORY);
        assert_eq!(replay.entries.first().unwrap().sequence, 14);
        assert_eq!(replay.entries.last().unwrap().sequence, 45);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_manifest_that_was_replaced_but_not_synced_is_checkpointed_and_named() {
        use std::os::unix::fs::PermissionsExt;
        for recovering in [false, true] {
            let root = tempfile::tempdir().unwrap();
            let manifest = root.path().join("project.json");
            let stored = sample_project("stored", 0.5);
            if recovering {
                checkpoint_atomic(&manifest, &sample_project("before", 0.1)).unwrap();
                append_edit(&manifest, &stored, "edit").unwrap();
                fs::remove_file(&manifest).unwrap();
            }
            let mode = |mode| {
                fs::set_permissions(root.path(), fs::Permissions::from_mode(mode)).unwrap();
            };
            mode(0o300);
            let error = if recovering {
                recover_journal(&manifest).map(|_| ()).unwrap_err()
            } else {
                checkpoint_atomic(&manifest, &stored)
                    .map(|_| ())
                    .unwrap_err()
            };
            mode(0o700);
            let raw = fs::read_to_string(&manifest).unwrap();
            assert_eq!(PreviewProject::from_json(&raw).unwrap(), stored);
            assert!(
                error.to_string().contains("already holds the new content"),
                "{error}"
            );
            let replay = replay_journal(&manifest).unwrap();
            assert_eq!(replay.uncheckpointed_count, 0);
            assert_eq!(replay.latest_project, Some(stored));
        }
    }
}
