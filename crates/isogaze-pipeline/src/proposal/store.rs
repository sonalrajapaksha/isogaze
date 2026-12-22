use super::{
    ChangeRequest, Decision, DesignDocument, DesignParameter, Proposal, ProposalDraft,
    ProposalError, ProposalId, ProposalState, Staleness, Submitter,
    design::{Design, Rewrite},
    rationale,
};
use crate::{
    AgentJournal, SolveError, StageStore,
    engineer_override::{engineer_name, engineer_reason, utc_time},
    gmsh::read_bounded,
    parent_directory,
    pipeline::resolve,
};
use isogaze_core::{journal::require_settled, project_lock::ProjectLock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const SUFFIX: &str = ".proposals";
const RECORD_VERSION: u32 = 1;
const RECORD_BYTES: u64 = 16 * 1024 * 1024;
const STAGED_PREFIX: &str = "staged-";
const LOCK_FILE: &str = "lock";
const ABANDONED_AFTER: Duration = Duration::from_secs(3600);
const MAX_PENDING: usize = 64;
const JOURNALED_CHARACTERS: usize = 2000;

#[derive(Debug, Clone)]
pub struct ProposalStore {
    manifest: PathBuf,
    root: PathBuf,
}

#[derive(Debug, Default)]
pub struct ProposalList {
    pub proposals: Vec<Proposal>,
    pub unreadable: Vec<ProposalError>,
}

#[derive(Debug)]
pub struct DecidedProposal {
    pub proposal: Proposal,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u32,
    proposal: Proposal,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rewrites: Option<Vec<Rewrite>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unjournaled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalAction {
    Approve,
    Reject,
    Recover,
}

impl ProposalAction {
    const fn name(self) -> &'static str {
        match self {
            Self::Approve => "proposal_approve",
            Self::Reject => "proposal_reject",
            Self::Recover => "proposal_recover",
        }
    }
}

struct Audit {
    journal: AgentJournal,
    request_id: u64,
    action: ProposalAction,
    id: ProposalId,
}

impl Audit {
    fn open(manifest: &Path, action: ProposalAction, id: &ProposalId) -> io::Result<Self> {
        Ok(Self {
            journal: AgentJournal::open(manifest)?,
            request_id: AgentJournal::next_request_id(),
            action,
            id: id.clone(),
        })
    }

    fn record(&mut self, decision: &str, key: &str, detail: Value) -> io::Result<()> {
        let mut entry = json!({
            "request_id": self.request_id,
            "actor": "engineer",
            "tool": self.action.name(),
            "proposal_id": self.id,
            "decision": decision,
        });
        entry[key] = detail;
        self.journal.append(entry)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Found {
    Before,
    After,
    Edited,
}

struct Target<'a> {
    rewrite: &'a Rewrite,
    path: PathBuf,
    staged: PathBuf,
    replaced: bool,
    found: Found,
}

impl ProposalStore {
    pub fn new(project: &Path) -> Result<Self, ProposalError> {
        let manifest = project.canonicalize()?;
        Ok(Self {
            root: Self::path_for(&manifest),
            manifest,
        })
    }

    pub fn path_for(project: &Path) -> PathBuf {
        let mut path = project.as_os_str().to_owned();
        path.push(SUFFIX);
        path.into()
    }

    pub fn input_paths(&self) -> Result<Vec<PathBuf>, ProposalError> {
        Ok(Design::read(&self.manifest)?.paths())
    }

    pub fn parameters(&self) -> Result<Vec<DesignParameter>, ProposalError> {
        Design::read(&self.manifest)?.parameters()
    }

    pub fn list(&self) -> Result<ProposalList, ProposalError> {
        let mut found = ProposalList::default();
        if !self.exists()? {
            return Ok(found);
        }
        for entry in fs::read_dir(&self.root)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if name.starts_with(STAGED_PREFIX) || name == LOCK_FILE {
                continue;
            }
            let read = name
                .strip_suffix(".json")
                .and_then(|id| id.parse().ok())
                .ok_or_else(|| self.damaged(&name, "its name is not a proposal ID"))
                .and_then(|id| self.record(&id));
            match read {
                Ok(record) => found.proposals.push(record.proposal),
                Err(error) => found.unreadable.push(error),
            }
        }
        found.proposals.sort_by_key(|proposal| proposal.id.number());
        Ok(found)
    }

    pub fn read(&self, id: &ProposalId) -> Result<Proposal, ProposalError> {
        self.record(id).map(|record| record.proposal)
    }

    pub fn stored_bytes(&self) -> Result<u64, ProposalError> {
        let mut bytes = 0;
        if self.exists()? {
            for entry in fs::read_dir(&self.root)? {
                bytes += entry?.metadata()?.len().min(RECORD_BYTES);
            }
        }
        Ok(bytes)
    }

    pub fn staleness(&self, proposal: &Proposal) -> Staleness {
        Design::read(&self.manifest).map_or_else(
            |_| Staleness {
                project: true,
                documents: vec![
                    DesignDocument::Geometry,
                    DesignDocument::Mesh,
                    DesignDocument::Case,
                ],
            },
            |design| design.staleness(proposal),
        )
    }

    pub fn submit(
        &self,
        draft: ProposalDraft,
        submitted_by: Submitter,
    ) -> Result<Proposal, ProposalError> {
        let rationale = rationale(&draft.rationale)?;
        if !self.exists()? {
            Design::read(&self.manifest)?.change(&draft.changes)?;
            match fs::create_dir(&self.root) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        let _writing = self.writing()?;
        let existing = self.list()?.proposals;
        if let Some(unfinished) = existing.iter().find(|proposal| is_approved(proposal)) {
            return Err(ProposalError::ApprovalInProgress(unfinished.id.clone()));
        }
        let pending = existing
            .iter()
            .filter(|proposal| proposal.status == ProposalState::Pending)
            .count();
        if pending >= MAX_PENDING {
            return Err(ProposalError::TooManyPending(pending));
        }
        let design = Design::read(&self.manifest)?;
        let (changes, _) = design.change(&draft.changes)?;
        let mut proposal = Proposal {
            id: ProposalId::numbered(
                existing.last().map_or(0, |proposal| proposal.id.number()) + 1,
            ),
            project: design.project().clone(),
            inputs: design.revisions(),
            changes,
            rationale,
            submitted_by,
            submitted_at: utc_time(SystemTime::now()),
            status: ProposalState::Pending,
        };
        loop {
            let staged = self.stage(&Record {
                version: RECORD_VERSION,
                proposal: proposal.clone(),
                rewrites: None,
                unjournaled: false,
            })?;
            match staged.persist_noclobber(self.file(&proposal.id)) {
                Ok(_) => break,
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    proposal.id = ProposalId::numbered(proposal.id.number() + 1);
                }
                Err(error) => return Err(error.error.into()),
            }
        }
        sync_directory(&self.root)?;
        Ok(proposal)
    }

    pub fn approve(
        &self,
        reviewed: &Proposal,
        engineer: &str,
        reason: Option<&str>,
    ) -> Result<DecidedProposal, ProposalError> {
        self.audited(
            ProposalAction::Approve,
            &reviewed.id,
            engineer,
            reason,
            |audit| {
                let decision = decision(engineer, reason)?;
                let project = ProjectLock::try_acquire(&self.manifest)?;
                require_settled(project.project_path())?;
                let _running = self.lock()?;
                let _writing = self.writing()?;
                self.recover_exclusively()?;
                let mut record = self.pending(&reviewed.id)?;
                if record.proposal != *reviewed {
                    return Err(ProposalError::ReviewedAnother(reviewed.id.clone()));
                }
                let design = Design::read(&self.manifest)?;
                let changed = design.staleness(&record.proposal);
                if changed.is_stale() {
                    return Err(ProposalError::Stale {
                        id: reviewed.id.clone(),
                        changed,
                    });
                }
                let requests: Vec<_> = record
                    .proposal
                    .changes
                    .iter()
                    .map(|change| ChangeRequest {
                        document: change.document,
                        parameter: change.parameter.clone(),
                        old: change.old.clone(),
                        new: change.new.clone(),
                    })
                    .collect();
                let (changes, rewrites) = design.change(&requests)?;
                if changes != record.proposal.changes {
                    return Err(self.damaged(
                        &format!("{}.json", reviewed.id),
                        "its changes do not describe the design",
                    ));
                }
                record.proposal.status = ProposalState::Approved { decision };
                let staged = self.stage_rewrites(&reviewed.id, &rewrites);
                record.rewrites = Some(rewrites);
                staged
                    .and_then(|()| self.save(&record))
                    .inspect_err(|_| self.discard_staged(&record.proposal))?;
                let decided = self.finish(record, audit)?;
                match decided.proposal.status {
                    ProposalState::Abandoned { ref cause, .. } => Err(ProposalError::Abandoned {
                        id: reviewed.id.clone(),
                        cause: cause.clone(),
                    }),
                    _ => Ok(decided),
                }
            },
        )
    }

    pub fn reject(
        &self,
        id: &ProposalId,
        engineer: &str,
        reason: &str,
    ) -> Result<DecidedProposal, ProposalError> {
        self.audited(
            ProposalAction::Reject,
            id,
            engineer,
            Some(reason),
            |audit| {
                let decision = decision(engineer, Some(reason))?;
                let _project = ProjectLock::try_acquire(&self.manifest)?;
                let _running = self.lock()?;
                let _writing = self.writing()?;
                self.recover_exclusively()?;
                let mut record = self.pending(id)?;
                record.proposal.status = ProposalState::Rejected { decision };
                self.conclude(record, audit)
            },
        )
    }

    pub fn interrupted(&self) -> Result<Vec<Proposal>, ProposalError> {
        let mut proposals = self.list()?.proposals;
        proposals.retain(is_approved);
        Ok(proposals)
    }

    pub fn recover(&self, _lock: &StageStore) -> Result<Vec<DecidedProposal>, ProposalError> {
        if !self.exists()? {
            return Ok(Vec::new());
        }
        let _writing = self.writing()?;
        self.recover_exclusively()
    }

    fn recover_exclusively(&self) -> Result<Vec<DecidedProposal>, ProposalError> {
        self.remove_abandoned_staging()?;
        let mut finished = Vec::new();
        for proposal in self.list()?.proposals {
            let record = self.record(&proposal.id)?;
            let approved = is_approved(&proposal);
            if !approved && !record.unjournaled {
                continue;
            }
            let mut audit = Audit::open(&self.manifest, ProposalAction::Recover, &proposal.id)
                .map_err(ProposalError::Journal)?;
            if approved {
                finished.push(self.finish(record, &mut audit)?);
            } else {
                self.journal_outcome(record, &mut audit);
            }
        }
        Ok(finished)
    }

    pub(crate) fn replaced_after(&self, document: DesignDocument, sha256: &str) -> bool {
        self.list().is_ok_and(|list| {
            list.proposals.iter().any(|proposal| {
                matches!(proposal.status, ProposalState::Applied { .. })
                    && proposal
                        .changes
                        .iter()
                        .any(|change| change.document == document)
                    && proposal
                        .inputs
                        .iter()
                        .any(|input| input.document == document && input.sha256 == sha256)
            })
        })
    }

    pub fn record_refusal(
        &self,
        action: ProposalAction,
        id: &ProposalId,
        cause: &str,
    ) -> Result<(), ProposalError> {
        Audit::open(&self.manifest, action, id)
            .and_then(|mut audit| audit.record("refused", "summary", json!({"message":cause})))
            .map_err(ProposalError::Journal)
    }

    fn audited(
        &self,
        action: ProposalAction,
        id: &ProposalId,
        engineer: &str,
        reason: Option<&str>,
        decide: impl FnOnce(&mut Audit) -> Result<DecidedProposal, ProposalError>,
    ) -> Result<DecidedProposal, ProposalError> {
        let clip = |text: &str| text.chars().take(JOURNALED_CHARACTERS).collect::<String>();
        let mut audit = Audit::open(&self.manifest, action, id).map_err(ProposalError::Journal)?;
        audit
            .record(
                "received",
                "arguments",
                json!({"engineer":clip(engineer),"reason":reason.map(clip)}),
            )
            .map_err(ProposalError::Journal)?;
        decide(&mut audit).inspect_err(|error| {
            let decision = match error {
                ProposalError::Interrupted { .. } => "interrupted",
                _ => "refused",
            };
            let _ = audit.record(decision, "summary", json!({"message":error.to_string()}));
        })
    }

    fn finish(
        &self,
        mut record: Record,
        audit: &mut Audit,
    ) -> Result<DecidedProposal, ProposalError> {
        let id = record.proposal.id.clone();
        let rewrites = record.rewrites.take().unwrap_or_default();
        self.write_design(&id, &rewrites)
            .and_then(|cause| {
                let decision =
                    record.proposal.status.decision().cloned().ok_or_else(|| {
                        ProposalError::Invalid("an approval has no decision".into())
                    })?;
                record.proposal.status = match cause {
                    Some(cause) => ProposalState::Abandoned { decision, cause },
                    None => ProposalState::Applied { decision },
                };
                self.conclude(record, audit)
            })
            .map_err(|error| ProposalError::Interrupted {
                id,
                cause: error.to_string(),
            })
    }

    fn conclude(
        &self,
        mut record: Record,
        audit: &mut Audit,
    ) -> Result<DecidedProposal, ProposalError> {
        record.unjournaled = true;
        self.save(&record)?;
        Ok(self.journal_outcome(record, audit))
    }

    fn journal_outcome(&self, mut record: Record, audit: &mut Audit) -> DecidedProposal {
        self.discard_staged(&record.proposal);
        let status = &record.proposal.status;
        let mut warnings = Vec::new();
        match audit.record(
            status.name(),
            "summary",
            json!({"state":status,"changes":record.proposal.changes}),
        ) {
            Ok(()) => {
                record.unjournaled = false;
                if let Err(error) = self.save(&record) {
                    warnings.push(format!(
                        "The project journal may repeat this decision: {error}"
                    ));
                }
            }
            Err(error) => warnings.push(format!(
                "Could not append to the project journal, so the next run or decision tries again: {error}"
            )),
        }
        DecidedProposal {
            proposal: record.proposal,
            warnings,
        }
    }

    fn write_design(
        &self,
        id: &ProposalId,
        rewrites: &[Rewrite],
    ) -> Result<Option<String>, ProposalError> {
        let targets = rewrites
            .iter()
            .map(|rewrite| self.inspect(id, rewrite))
            .collect::<Result<Vec<_>, _>>()?;
        let edited = |replaced: bool| {
            targets
                .iter()
                .filter(|target| target.found == Found::Edited && target.replaced == replaced)
                .map(|target| target.rewrite.path.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (before, after) = (edited(false), edited(true));
        if before.is_empty() {
            for target in targets
                .iter()
                .filter(|target| target.found == Found::Before)
            {
                if target.replaced {
                    write_staged(&target.staged, &target.path, &target.rewrite.after)?;
                }
                rename(&target.staged, &target.path)?;
            }
            return Ok(None);
        }
        if !after.is_empty() {
            return Err(ProposalError::Invalid(format!(
                "{before} was edited before the approval replaced it, and {after} was edited afterwards. Put the previous content of {before} back"
            )));
        }
        for target in targets
            .iter()
            .filter(|target| target.found == Found::After && target.replaced)
        {
            write_staged(&target.staged, &target.path, &target.rewrite.before)?;
            rename(&target.staged, &target.path)?;
        }
        Ok(Some(format!(
            "{before} changed outside Isogaze before the approval was applied, so none of it was kept"
        )))
    }

    fn inspect<'a>(
        &self,
        id: &ProposalId,
        rewrite: &'a Rewrite,
    ) -> Result<Target<'a>, ProposalError> {
        let directory = parent_directory(&self.manifest);
        let path = directory.join(&rewrite.path);
        let staged = staged_path(&path, id);
        let found = match resolve(Path::new(&rewrite.path), directory) {
            Ok(_) if holds(&path, &rewrite.after)? => Found::After,
            Ok(_) if holds(&path, &rewrite.before)? => Found::Before,
            Ok(_) => Found::Edited,
            Err(SolveError::Io(error)) if error.kind() == io::ErrorKind::NotFound => Found::Edited,
            Err(error) => return Err(error.into()),
        };
        Ok(Target {
            rewrite,
            replaced: !holds(&staged, &rewrite.after)?,
            path,
            staged,
            found,
        })
    }

    fn stage_rewrites(&self, id: &ProposalId, rewrites: &[Rewrite]) -> Result<(), ProposalError> {
        for rewrite in rewrites {
            let path = parent_directory(&self.manifest).join(&rewrite.path);
            let staged = staged_path(&path, id);
            write_staged(&staged, &path, &rewrite.after)?;
            sync_directory(parent_directory(&staged))?;
        }
        Ok(())
    }

    fn discard_staged(&self, proposal: &Proposal) {
        for input in &proposal.inputs {
            let path = parent_directory(&self.manifest).join(&input.path);
            let _ = fs::remove_file(staged_path(&path, &proposal.id));
        }
    }

    fn pending(&self, id: &ProposalId) -> Result<Record, ProposalError> {
        let record = self.record(id)?;
        if record.proposal.status == ProposalState::Pending {
            Ok(record)
        } else {
            Err(ProposalError::AlreadyDecided {
                id: id.clone(),
                state: record.proposal.status.name(),
            })
        }
    }

    fn record(&self, id: &ProposalId) -> Result<Record, ProposalError> {
        let path = self.file(id);
        let name = format!("{id}.json");
        if !self.exists()? {
            return Err(ProposalError::Unknown(id.clone()));
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => return Err(self.damaged(&name, "it is not a regular file")),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err(ProposalError::Unknown(id.clone()));
            }
            Err(error) => return Err(error.into()),
        }
        let record: Record = serde_json::from_slice(&read_bounded(&path, RECORD_BYTES)?)
            .map_err(|error| self.damaged(&name, &error.to_string()))?;
        if record.version != RECORD_VERSION {
            return Err(self.damaged(&name, "its version is not supported"));
        }
        if record.proposal.id != *id || record.rewrites.is_some() != is_approved(&record.proposal) {
            return Err(self.damaged(&name, "its content contradicts its name or state"));
        }
        Ok(record)
    }

    fn save(&self, record: &Record) -> Result<(), ProposalError> {
        self.stage(record)?
            .persist(self.file(&record.proposal.id))
            .map_err(|error| error.error)?;
        sync_directory(&self.root)?;
        Ok(())
    }

    fn stage(&self, record: &Record) -> Result<tempfile::NamedTempFile, ProposalError> {
        let mut staged = self.staging()?;
        let bytes = serde_json::to_vec_pretty(record)
            .map_err(|error| ProposalError::Invalid(error.to_string()))?;
        staged.write_all(&bytes)?;
        staged.as_file().sync_all()?;
        Ok(staged)
    }

    fn staging(&self) -> io::Result<tempfile::NamedTempFile> {
        tempfile::Builder::new()
            .prefix(STAGED_PREFIX)
            .tempfile_in(&self.root)
    }

    fn lock(&self) -> Result<StageStore, ProposalError> {
        Ok(StageStore::open(&StageStore::path_for(&self.manifest))?)
    }

    fn writing(&self) -> Result<File, ProposalError> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join(LOCK_FILE))?;
        lock.lock()?;
        Ok(lock)
    }

    fn exists(&self) -> Result<bool, ProposalError> {
        match fs::symlink_metadata(&self.root) {
            Ok(metadata) if metadata.is_dir() => Ok(true),
            Ok(_) => Err(ProposalError::Damaged {
                path: self.root.clone(),
                reason: "the proposal store must be a directory".into(),
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn remove_abandoned_staging(&self) -> Result<(), ProposalError> {
        if !self.exists()? {
            return Ok(());
        }
        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let old = entry
                .metadata()?
                .modified()?
                .elapsed()
                .is_ok_and(|age| age > ABANDONED_AFTER);
            if old
                && entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(STAGED_PREFIX)
            {
                fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }

    fn file(&self, id: &ProposalId) -> PathBuf {
        self.root.join(format!("{id}.json"))
    }

    fn damaged(&self, name: &str, reason: &str) -> ProposalError {
        ProposalError::Damaged {
            path: self.root.join(name),
            reason: reason.into(),
        }
    }
}

fn is_approved(proposal: &Proposal) -> bool {
    matches!(proposal.status, ProposalState::Approved { .. })
}

fn decision(engineer: &str, reason: Option<&str>) -> Result<Decision, ProposalError> {
    Ok(Decision {
        engineer: engineer_name(engineer).map_err(ProposalError::Invalid)?,
        reason: reason
            .map(engineer_reason)
            .transpose()
            .map_err(ProposalError::Invalid)?,
        decided_at: utc_time(SystemTime::now()),
    })
}

fn staged_path(path: &Path, id: &ProposalId) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!(".{name}.{id}"))
}

fn write_staged(staged: &Path, target: &Path, content: &str) -> io::Result<()> {
    let named =
        |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", staged.display()));
    match fs::remove_file(staged) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(named(error)),
        _ => {}
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(staged)
        .map_err(named)?;
    file.write_all(content.as_bytes())?;
    file.set_permissions(fs::metadata(target)?.permissions())?;
    file.sync_all()
}

fn rename(staged: &Path, target: &Path) -> io::Result<()> {
    fs::rename(staged, target)?;
    sync_directory(parent_directory(target))
}

fn holds(path: &Path, text: &str) -> Result<bool, ProposalError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && metadata.len() == text.len() as u64 => {
            Ok(read_bounded(path, metadata.len())? == text.as_bytes())
        }
        Ok(_) => Ok(false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

#[cfg(unix)]
fn sync_directory(directory: &Path) -> io::Result<()> {
    File::open(directory)?.sync_all()
}

#[cfg(not(unix))]
fn sync_directory(_: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
