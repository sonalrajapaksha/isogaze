use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use isogaze_core::autosave::{AutosaveError, discard_autosave, load_autosave, write_autosave};
use isogaze_core::filters::FilterChain;
use isogaze_core::journal::{JournalError, ManifestUpdate, replay_journal, require_settled};
use isogaze_core::project::{
    PreviewProject, ProjectError, portable_relative_source_path, sha256_bytes,
};
use isogaze_core::project_lock::{LockState, ProjectLock, ProjectLockError, resolve_project_path};
use isogaze_pipeline::{
    ApprovalConflict, ProposalState, ProposalStore, StageStore, recover_pipeline_project,
};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SaveError {
    #[error(
        "Another program{} is writing to this project, so nothing was saved. Your changes are still open here",
        process(*.pid)
    )]
    Locked { pid: Option<u32> },
    #[error(
        "Nothing was saved, because an earlier change to this project was interrupted ({reason}). Your changes are still open here. Recover the project, then save again"
    )]
    NeedsRecovery { reason: String },
    #[error(
        "Another program changed this project file after you opened it, so nothing was saved. Your changes are still open here"
    )]
    ChangedOnDisk { found: String },
    #[error(
        "A different project file already exists there, so nothing was saved{}",
        if *.has_pipeline {
            ". It has a pipeline that your version does not have"
        } else {
            ""
        }
    )]
    AlreadyExists { found: String, has_pipeline: bool },
    #[error("Nothing was saved: {0}. Your changes are still open here")]
    Other(String),
}

fn process(pid: Option<u32>) -> String {
    pid.map_or_else(String::new, |pid| format!(" (process {pid})"))
}

impl From<ProjectLockError> for SaveError {
    fn from(error: ProjectLockError) -> Self {
        match error {
            ProjectLockError::Locked { pid, .. } => Self::Locked { pid },
            error => Self::Other(error.to_string()),
        }
    }
}

impl From<JournalError> for SaveError {
    fn from(error: JournalError) -> Self {
        match error {
            JournalError::UnrecoveredTail { .. } => Self::NeedsRecovery {
                reason: "the last journal record is incomplete".into(),
            },
            JournalError::PendingEdit => Self::NeedsRecovery {
                reason: "the journal holds a change that is not in the project file yet".into(),
            },
            error => Self::Other(error.to_string()),
        }
    }
}

fn other(error: impl ToString) -> SaveError {
    SaveError::Other(error.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectFile {
    pub path: PathBuf,
    pub digest: String,
}

#[derive(Debug, Clone)]
pub struct Draft {
    pub project: PreviewProject,
    pub source: Option<PathBuf>,
}

impl Draft {
    fn stored_at(self, path: &Path) -> Result<PreviewProject, String> {
        let Some(source) = self.source else {
            return Ok(self.project);
        };
        Ok(PreviewProject {
            source_path: portable_relative_source_path(path, source)
                .map_err(|error| error.to_string())?,
            ..self.project
        })
    }
}

#[derive(Debug, Clone)]
pub struct SaveRequest {
    pub path: PathBuf,
    pub draft: Draft,
    pub opened: Option<ProjectFile>,
    pub replace: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SavedProject {
    pub file: ProjectFile,
    pub project: PreviewProject,
    pub warning: Option<String>,
}

pub(crate) const DESKTOP_VIEW_EXTENSION: &str = "desktop_view";

fn has_pipeline(project: &PreviewProject) -> bool {
    project.extensions.get("pipeline").is_some()
}

fn stores_a_pipeline(stored: &[u8]) -> bool {
    std::str::from_utf8(stored)
        .ok()
        .and_then(|stored| PreviewProject::from_json(stored).ok())
        .is_some_and(|project| has_pipeline(&project))
}

pub fn save_project(request: SaveRequest) -> Result<SavedProject, SaveError> {
    let lock = ProjectLock::try_acquire(&request.path)?;
    let path = lock.project_path().to_path_buf();
    require_settled(&path)?;
    let edits_solved_view = request.draft.source.is_none();
    let mut project = request.draft.stored_at(&path).map_err(SaveError::Other)?;
    let opened = request.opened.filter(|file| file.path == path);
    if edits_solved_view && opened.is_none() {
        return Err(other("Open the solved project before saving its view"));
    }
    let mut replaced = None;
    match fs::read(&path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && !edits_solved_view => {}
        Err(error) => return Err(other(error)),
        Ok(stored) => {
            let digest = sha256_bytes(&stored);
            let unchanged = opened.as_ref().is_some_and(|file| file.digest == digest);
            let agreed = request.replace.as_ref() == Some(&digest);
            replaced = Some(digest.clone());
            if !unchanged && !agreed {
                return Err(match opened {
                    Some(_) => SaveError::ChangedOnDisk { found: digest },
                    None => SaveError::AlreadyExists {
                        found: digest,
                        has_pipeline: !has_pipeline(&project) && stores_a_pipeline(&stored),
                    },
                });
            }
            if opened.is_some() {
                let stored = String::from_utf8(stored).map_err(other)?;
                let drafted = project.clone();
                let stored = PreviewProject::from_json(&stored).map_err(|error| match error {
                    ProjectError::UnsupportedSchemaVersion { .. } => other(error),
                    error => SaveError::NeedsRecovery {
                        reason: format!("the project file is damaged: {error}"),
                    },
                })?;
                if edits_solved_view {
                    if !has_pipeline(&stored) {
                        return Err(other("The project on disk no longer has a solver pipeline"));
                    }
                    project.source_path = stored.source_path;
                    project.source_kind = stored.source_kind;
                    project.source_sha256 = stored.source_sha256;
                }
                project.extensions = stored.extensions;
                let selection_key = isogaze_core::project_source::SOURCE_SELECTION;
                if let Some(selection) = drafted.extensions.get(selection_key) {
                    project
                        .extensions
                        .insert(selection_key, &selection)
                        .map_err(other)?;
                }
                FilterChain::copy(&drafted, &mut project).map_err(other)?;
                if let Some(view) = drafted.extensions.get(DESKTOP_VIEW_EXTENSION) {
                    project
                        .extensions
                        .insert(DESKTOP_VIEW_EXTENSION, &view)
                        .map_err(other)?;
                }
            }
        }
    }
    let update = ManifestUpdate::begin(&lock)?;
    let unsynced = match project.save_atomic(&path) {
        Ok(()) => None,
        Err(error) => match fs::read(&path) {
            Ok(stored) if Some(sha256_bytes(&stored)) != replaced => Some(format!(
                "The project was saved, but a power failure could still lose it: {error}"
            )),
            _ => return Err(other(error)),
        },
    };
    let digest = sha256_bytes(&fs::read(&path).map_err(other)?);
    let unjournaled = update.commit().err().map(|error| {
        format!("The project was saved, but its recovery journal could not be written: {error}")
    });
    let warnings: Vec<_> = unsynced.into_iter().chain(unjournaled).collect();
    let warning = (!warnings.is_empty()).then(|| warnings.join(". "));
    Ok(SavedProject {
        file: ProjectFile { path, digest },
        project,
        warning,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum AutosaveRefusal {
    #[error("another program{} is writing to this project", process(*.pid))]
    Locked { pid: Option<u32> },
    #[error("another autosaved version of this project is waiting for a decision")]
    AnotherIsWaiting,
    #[error("{0}")]
    Failed(String),
}

impl From<ProjectLockError> for AutosaveRefusal {
    fn from(error: ProjectLockError) -> Self {
        match error {
            ProjectLockError::Locked { pid, .. } => Self::Locked { pid },
            error => Self::Failed(error.to_string()),
        }
    }
}

fn autosave_failure(error: AutosaveError) -> AutosaveRefusal {
    AutosaveRefusal::Failed(error.to_string())
}

fn waiting_autosave(path: &Path) -> Result<Option<WaitingAutosave>, AutosaveError> {
    let (record, draft) = match load_autosave(path) {
        Ok(found) => found,
        Err(AutosaveError::NotFound { .. }) => return Ok(None),
        Err(error) => return Err(error),
    };
    let stored = fs::read(path).ok();
    if stored
        .as_deref()
        .is_some_and(|stored| sha256_bytes(stored) == record.manifest_sha256)
    {
        return Ok(None);
    }
    Ok(Some(WaitingAutosave {
        saved_at_ms: record.saved_at_ms,
        file: ProjectFile {
            path: path.to_path_buf(),
            digest: record.base_manifest_sha256,
        },
        draft: Box::new(draft),
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaitingAutosave {
    pub saved_at_ms: u64,
    pub file: ProjectFile,
    pub draft: Box<PreviewProject>,
}

pub fn autosave_project(
    file: &ProjectFile,
    draft: Draft,
    own: Option<u64>,
) -> Result<u64, AutosaveRefusal> {
    let lock = ProjectLock::try_acquire(&file.path)?;
    let path = lock.project_path();
    if waiting_autosave(path)
        .map_err(autosave_failure)?
        .is_some_and(|found| Some(found.saved_at_ms) != own)
    {
        return Err(AutosaveRefusal::AnotherIsWaiting);
    }
    let draft = draft.stored_at(path).map_err(AutosaveRefusal::Failed)?;
    write_autosave(path, &draft, &file.digest)
        .map(|record| record.saved_at_ms)
        .map_err(autosave_failure)
}

pub fn delete_autosave(path: &Path, saved_at_ms: u64) -> Result<(), AutosaveRefusal> {
    let lock = ProjectLock::try_acquire(path)?;
    let path = lock.project_path();
    match load_autosave(path) {
        Err(AutosaveError::NotFound { .. }) => Ok(()),
        Err(error) => Err(autosave_failure(error)),
        Ok((record, _)) if record.saved_at_ms != saved_at_ms => {
            Err(AutosaveRefusal::AnotherIsWaiting)
        }
        Ok(_) => discard_autosave(path).map(drop).map_err(autosave_failure),
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectHealth {
    pub path: PathBuf,
    pub locked: Option<Option<u32>>,
    pub recoverable: Vec<String>,
    pub problems: Vec<String>,
    pub autosave: Option<WaitingAutosave>,
}

pub fn inspect_health(path: &Path) -> ProjectHealth {
    let path = resolve_project_path(path);
    let mut health = ProjectHealth {
        path: path.clone(),
        ..Default::default()
    };
    match ProjectLock::inspect(&path) {
        Ok(LockState::Available) => {}
        Ok(LockState::HeldByOther { pid, .. }) => {
            health.locked = Some(pid);
            return health;
        }
        Err(error) => health.problems.push(error.to_string()),
    }
    inspect_journal(&path, &mut health);
    inspect_proposals(&path, &mut health);
    let store = StageStore::path_for(&path);
    let abandoned = StageStore::inspect_abandoned_containers(&store).len();
    if abandoned > 0 {
        health.recoverable.push(format!(
            "{abandoned} solver container(s) of an interrupted run may still exist. Removing them needs Docker"
        ));
    } else {
        health
            .recoverable
            .extend(StageStore::describe_active_run(&store));
    }
    match waiting_autosave(&path) {
        Ok(found) => health.autosave = found,
        Err(error) => health.problems.push(format!(
            "An autosaved version exists but cannot be read. It was left where it is: {error}"
        )),
    }
    health
}

fn inspect_proposals(path: &Path, health: &mut ProjectHealth) {
    let stored = ProposalStore::new(path)
        .and_then(|proposals| proposals.list().map(|listed| (proposals, listed)));
    let (proposals, listed) = match stored {
        Ok(stored) => stored,
        Err(error) => {
            if path.exists() {
                health.problems.push(error.to_string());
            }
            return;
        }
    };
    for proposal in listed
        .proposals
        .iter()
        .filter(|proposal| matches!(proposal.status, ProposalState::Approved { .. }))
    {
        match proposals.conflict(&proposal.id) {
            Ok(conflict) => health.problems.push(conflict_choice(path, &conflict)),
            Err(_) => health.recoverable.push(format!(
                "The approval of proposal {} was interrupted, so its files can hold old and new values",
                proposal.id
            )),
        }
    }
    health
        .problems
        .extend(listed.unreadable.iter().map(|error| {
            format!("A proposal record cannot be read, so proposals cannot be decided: {error}")
        }));
}

fn conflict_choice(path: &Path, conflict: &ApprovalConflict) -> String {
    let inputs: Vec<_> = conflict
        .inputs
        .iter()
        .map(|input| format!("{} {}", input.path, input.state))
        .collect();
    format!(
        "The approval of proposal {id} was interrupted and an input was edited, so you must choose which version to keep ({}). To keep the files as they are now, run this in a terminal: isogaze proposal resolve {} {id} --keep current --engineer 'Your name' --reason 'Your reason'. To write the approved values instead, use --keep approved. Isogaze first stores every version beside its file",
        inputs.join(", "),
        quoted(path),
        id = conflict.id,
    )
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

fn inspect_journal(path: &Path, health: &mut ProjectHealth) {
    let journal = match replay_journal(path) {
        Ok(journal) => journal,
        Err(error) => {
            health.problems.push(error.to_string());
            return;
        }
    };
    let damage = match fs::read_to_string(path) {
        Ok(stored) => match PreviewProject::from_json(&stored) {
            Ok(_) | Err(ProjectError::UnsupportedSchemaVersion { .. }) => None,
            Err(_) => Some("damaged"),
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some("missing"),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Some("damaged"),
        Err(_) => None,
    };
    if let Some(damage) = damage {
        if journal.latest_project.is_some() {
            health.recoverable.push(format!(
                "The project file is {damage}, and the journal holds its last recorded version. Recovery restores that version and keeps a damaged file under another name"
            ));
        }
        return;
    }
    match require_settled(path).map_err(SaveError::from) {
        Err(SaveError::NeedsRecovery { reason }) => health
            .recoverable
            .push(format!("An earlier change was interrupted: {reason}")),
        Err(error) => health.problems.push(error.to_string()),
        Ok(()) => {}
    }
}

pub fn recover_project(path: &Path) -> Result<String, String> {
    let report = recover_pipeline_project(path, &[]).map_err(|error| error.to_string())?;
    let mut open: Vec<_> = report.failures.iter().map(ToString::to_string).collect();
    if report.journal.manifest_conflict.is_some() {
        open.push(format!(
            "the project file and an interrupted change both hold different work, so neither was changed. To keep the project file as it is, run `isogaze project checkpoint {}`",
            quoted(path)
        ));
    }
    let mut done = Vec::new();
    if let Some(kept) = &report.journal.damaged_manifest {
        done.push(format!("kept the damaged file as {}", kept.display()));
    }
    if report.journal.manifest_restored {
        done.push("restored the project file from the journal".into());
    }
    if report.journal.journal_truncated {
        done.push("removed an incomplete journal record".into());
    }
    for finished in &report.finished_approvals {
        done.push(format!(
            "proposal {} is now {}",
            finished.proposal.id,
            finished.proposal.status.name()
        ));
        done.extend(finished.warnings.iter().cloned());
    }
    if !report.recovered_containers.is_empty() {
        done.push(format!(
            "removed {} abandoned container(s)",
            report.recovered_containers.len()
        ));
    }
    done.extend(report.warnings);
    if !open.is_empty() {
        let finished = if done.is_empty() {
            String::new()
        } else {
            format!(". These steps are done: {}", done.join("; "))
        };
        return Err(format!(
            "Recovery is not complete: {}{finished}",
            open.join("; ")
        ));
    }
    if done.is_empty() {
        done.push("nothing needed recovery".into());
    }
    Ok(format!("Recovered the project: {}", done.join("; ")))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use isogaze_core::autosave::autosave_path_for;
    use isogaze_core::journal::{append_edit, journal_path_for, prior_snapshot_path_for};
    use isogaze_core::workflow::{default_project_for_source, open_source};

    pub(crate) struct Folder(pub PathBuf);

    impl Folder {
        pub(crate) fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("isogaze-desktop-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            let path = path.canonicalize().unwrap();
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
                path.join("cube.vtu"),
            )
            .unwrap();
            Self(path)
        }

        pub(crate) fn manifest(&self) -> PathBuf {
            self.0.join("project.json")
        }

        pub(crate) fn project(&self, name: &str) -> PreviewProject {
            let source = open_source(self.0.join("cube.vtu")).unwrap();
            let mut project = default_project_for_source(&source, self.manifest()).unwrap();
            project.name = name.into();
            project
        }

        pub(crate) fn draft(&self, name: &str) -> Draft {
            Draft {
                project: self.project(name),
                source: Some(self.0.join("cube.vtu")),
            }
        }

        pub(crate) fn save(&self, name: &str) -> ProjectFile {
            save_project(self.request(name, None)).unwrap().file
        }

        fn request(&self, name: &str, opened: Option<ProjectFile>) -> SaveRequest {
            SaveRequest {
                path: self.manifest(),
                draft: self.draft(name),
                opened,
                replace: None,
            }
        }

        pub(crate) fn stored(&self) -> PreviewProject {
            PreviewProject::from_json(&fs::read_to_string(self.manifest()).unwrap()).unwrap()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_save_keeps_the_previous_version_and_leaves_a_settled_project() {
        let folder = Folder::new("save");
        let opened = folder.save("first");
        save_project(folder.request("second", Some(opened))).unwrap();
        assert_eq!(folder.stored().name, "second");
        let previous = fs::read_to_string(prior_snapshot_path_for(&folder.manifest())).unwrap();
        assert_eq!(PreviewProject::from_json(&previous).unwrap().name, "first");
        require_settled(&folder.manifest()).unwrap();
        assert_eq!(replay_journal(&folder.manifest()).unwrap().entries.len(), 2);
        let health = inspect_health(&folder.manifest());
        assert_eq!(
            health,
            ProjectHealth {
                path: folder.manifest(),
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_save_refuses_to_replace_work_of_another_program_until_told_to() {
        let folder = Folder::new("changed");
        let opened = folder.save("opened");
        let mut theirs = folder.project("theirs");
        theirs.extensions.insert("note", "\"new\"").unwrap();
        theirs.save_atomic(folder.manifest()).unwrap();

        let found = sha256_bytes(&fs::read(folder.manifest()).unwrap());
        let mut request = folder.request("mine", Some(opened));
        assert_eq!(
            save_project(request.clone()).unwrap_err(),
            SaveError::ChangedOnDisk {
                found: found.clone()
            }
        );
        assert_eq!(folder.stored().name, "theirs");
        assert_eq!(
            save_project(folder.request("other", None)).unwrap_err(),
            SaveError::AlreadyExists {
                found: found.clone(),
                has_pipeline: false
            }
        );
        request.replace = Some(found);
        save_project(request).unwrap();
        assert_eq!(folder.stored().name, "mine");
        assert_eq!(
            folder.stored().extensions.get("note").as_deref(),
            Some("\"new\"")
        );
    }

    #[test]
    fn a_locked_project_refuses_saves_and_autosaves_and_says_who_writes() {
        let folder = Folder::new("locked");
        let opened = folder.save("saved");
        let lock = ProjectLock::try_acquire(&folder.manifest()).unwrap();
        let pid = Some(std::process::id());
        assert_eq!(
            save_project(folder.request("mine", Some(opened.clone()))).unwrap_err(),
            SaveError::Locked { pid }
        );
        assert_eq!(
            autosave_project(&opened, folder.draft("mine"), None).unwrap_err(),
            AutosaveRefusal::Locked { pid }
        );
        assert_eq!(inspect_health(&folder.manifest()).locked, Some(pid));
        drop(lock);
        assert_eq!(folder.stored().name, "saved");
        assert_eq!(inspect_health(&folder.manifest()).locked, None);
    }

    #[test]
    fn an_interrupted_change_blocks_saving_until_recovery() {
        let folder = Folder::new("recovery");
        let opened = folder.save("saved");
        append_edit(&folder.manifest(), &folder.project("pending"), "edit").unwrap();
        assert!(matches!(
            save_project(folder.request("mine", Some(opened))).unwrap_err(),
            SaveError::NeedsRecovery { .. }
        ));
        assert_eq!(inspect_health(&folder.manifest()).recoverable.len(), 1);
        recover_project(&folder.manifest()).unwrap();
        assert_eq!(folder.stored().name, "pending");
        assert!(inspect_health(&folder.manifest()).recoverable.is_empty());
    }

    #[test]
    fn a_damaged_project_file_is_offered_recovery() {
        let folder = Folder::new("damaged");
        folder.save("saved");
        for damage in [Some("{"), None] {
            match damage {
                Some(text) => fs::write(folder.manifest(), text).unwrap(),
                None => fs::remove_file(folder.manifest()).unwrap(),
            }
            let health = inspect_health(&folder.manifest());
            assert_eq!(health.recoverable.len(), 1, "{health:?}");
            recover_project(&folder.manifest()).unwrap();
            assert_eq!(folder.stored().name, "saved");
        }
    }

    #[test]
    fn a_partial_journal_record_is_offered_recovery() {
        use std::io::Write;
        let folder = Folder::new("partial");
        folder.save("saved");
        fs::OpenOptions::new()
            .append(true)
            .open(journal_path_for(&folder.manifest()))
            .unwrap()
            .write_all(b"{\"sequence\":")
            .unwrap();
        assert_eq!(inspect_health(&folder.manifest()).recoverable.len(), 1);
        recover_project(&folder.manifest()).unwrap();
        assert!(inspect_health(&folder.manifest()).recoverable.is_empty());
    }

    #[test]
    fn looking_at_a_project_changes_nothing() {
        let folder = Folder::new("look");
        folder.save("saved");
        let edited = folder.project("edited");
        append_edit(&folder.manifest(), &edited, "edit").unwrap();
        edited.save_atomic(folder.manifest()).unwrap();
        let journal = || fs::read(journal_path_for(&folder.manifest())).unwrap();
        let before = journal();
        assert!(inspect_health(&folder.manifest()).recoverable.is_empty());
        assert!(journal() == before);
    }

    #[test]
    fn a_recovery_that_stops_part_way_says_what_is_left() {
        let folder = Folder::new("part-way");
        folder.save("saved");
        append_edit(&folder.manifest(), &folder.project("pending"), "edit").unwrap();
        let store = StageStore::path_for(&folder.manifest());
        fs::create_dir(&store).unwrap();
        fs::write(store.join("active-staging.json"), "damaged").unwrap();
        assert_eq!(inspect_health(&folder.manifest()).recoverable.len(), 2);
        let shown = recover_project(&folder.manifest()).unwrap_err();
        assert_eq!(folder.stored().name, "pending");
        for expected in [
            "not complete",
            "active-staging.json",
            "restored the project",
        ] {
            assert!(shown.contains(expected), "{shown}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_save_that_only_missed_its_last_step_is_not_called_unsaved() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new("unsynced");
        let mode = |mode| fs::set_permissions(&folder.0, fs::Permissions::from_mode(mode)).unwrap();
        let request = folder.request("first", None);
        mode(0o300);
        let saved = save_project(request);
        mode(0o700);
        let saved = saved.unwrap();
        assert!(saved.warning.unwrap().contains("The project was saved"));
        assert_eq!(folder.stored().name, "first");
    }

    #[test]
    fn an_autosave_never_replaces_one_that_waits_for_a_decision() {
        let folder = Folder::new("autosave");
        let file = folder.save("saved");
        let first = autosave_project(&file, folder.draft("first"), None).unwrap();
        assert_eq!(
            autosave_project(&file, folder.draft("other"), None).unwrap_err(),
            AutosaveRefusal::AnotherIsWaiting
        );
        assert_eq!(
            delete_autosave(&file.path, first + 1).unwrap_err(),
            AutosaveRefusal::AnotherIsWaiting
        );
        let second = autosave_project(&file, folder.draft("second"), Some(first)).unwrap();
        let waiting = inspect_health(&file.path).autosave.unwrap();
        assert_eq!(waiting.draft.name, "second");
        assert_eq!(waiting.file, file);
        assert_eq!(folder.stored().name, "saved");
        delete_autosave(&file.path, second).unwrap();
        assert_eq!(inspect_health(&file.path).autosave, None);
    }

    #[test]
    fn an_unreadable_autosave_is_reported_and_kept() {
        let folder = Folder::new("bad-autosave");
        let file = folder.save("saved");
        let path = autosave_path_for(&file.path);
        fs::write(&path, "not an autosave").unwrap();
        let health = inspect_health(&file.path);
        assert_eq!((health.autosave, health.problems.len()), (None, 1));
        assert!(autosave_project(&file, folder.draft("mine"), None).is_err());
        assert_eq!(fs::read_to_string(path).unwrap(), "not an autosave");
    }

    #[test]
    fn a_replacement_warns_about_a_pipeline_and_a_newer_project_is_not_called_damaged() {
        let folder = Folder::new("replace-pipeline");
        let mut theirs = folder.project("theirs");
        theirs
            .extensions
            .insert("pipeline", r#"{"mesh":"mesh.json","case":"case.json"}"#)
            .unwrap();
        theirs.save_atomic(folder.manifest()).unwrap();
        let error = save_project(folder.request("mine", None)).unwrap_err();
        assert!(error.to_string().contains("pipeline"), "{error}");

        let file = ProjectFile {
            path: folder.manifest(),
            digest: "before".into(),
        };
        let mut newer: serde_json::Value =
            serde_json::from_slice(&fs::read(folder.manifest()).unwrap()).unwrap();
        newer["schema_version"] = 999.into();
        fs::write(folder.manifest(), newer.to_string()).unwrap();
        let mut request = folder.request("mine", Some(file));
        request.replace = Some(sha256_bytes(&fs::read(folder.manifest()).unwrap()));
        let error = save_project(request).unwrap_err();
        assert!(matches!(error, SaveError::Other(_)), "{error}");
        assert!(!error.to_string().contains("damaged"), "{error}");
    }
}
