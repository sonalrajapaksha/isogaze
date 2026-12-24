use super::{
    ChangeRequest, Decision, DesignDocument, DesignParameter, Proposal, ProposalDraft,
    ProposalError, ProposalId, ProposalState, ProposedChange, Staleness, Submitter,
    conflict::{ApprovalConflict, ConflictInput, InputState, KeptVersion, Outcome, Target},
    design::{Design, Replacement, Rewrite},
    rationale,
};
use crate::{
    AgentJournal, SolveError, StageStore,
    engineer_override::{engineer_name, engineer_reason, utc_time},
    gmsh::read_bounded,
    parent_directory,
    pipeline::resolve,
};
use isogaze_core::{
    journal::settle_pending_edit,
    project::sha256_file,
    project_lock::ProjectLock,
    sidecar::{
        keep_copy, open_regular, read_regular, require_regular_or_missing, sync_directory,
        sync_replaced, write_atomic,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Component, Path, PathBuf},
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    documents: Option<Vec<Replacement>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unjournaled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    approved_over: Option<Vec<ConflictInput>>,
}

impl DecidedProposal {
    fn after(mut self, earlier: Vec<Self>) -> Self {
        self.warnings
            .extend(earlier.into_iter().flat_map(Self::finished_messages));
        self
    }

    pub(crate) fn finished_messages(self) -> impl Iterator<Item = String> {
        let finished = format!(
            "Finished the interrupted decision on proposal {}: {}",
            self.proposal.id,
            self.proposal.status.name()
        );
        std::iter::once(finished).chain(self.warnings)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProposalAction {
    Approve,
    Reject,
    Recover,
    Resolve,
}

impl ProposalAction {
    const fn name(self) -> &'static str {
        match self {
            Self::Approve => "proposal_approve",
            Self::Reject => "proposal_reject",
            Self::Recover => "proposal_recover",
            Self::Resolve => "proposal_resolve",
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
        self.journal.append(entry)?;
        self.journal.sync()
    }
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
            if name.starts_with('.') || name.starts_with(STAGED_PREFIX) || name == LOCK_FILE {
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

    fn readable(&self) -> Result<Vec<Proposal>, ProposalError> {
        let listed = self.list()?;
        match listed.unreadable.into_iter().next() {
            Some(error) => Err(error),
            None => Ok(listed.proposals),
        }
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
        self.submit_edit(&draft.rationale, submitted_by, None, |design| {
            design.change(&draft.changes)
        })
    }

    pub(crate) fn documents(&self) -> Result<[String; 3], ProposalError> {
        Design::read(&self.manifest)?.texts()
    }

    pub(crate) fn submit_documents(
        &self,
        documents: Vec<Replacement>,
        rationale: &str,
        submitted_by: Submitter,
    ) -> Result<Proposal, ProposalError> {
        let replacements = documents.clone();
        self.submit_edit(rationale, submitted_by, Some(documents), |design| {
            design.replace(&replacements)
        })
    }

    fn submit_edit(
        &self,
        text: &str,
        submitted_by: Submitter,
        documents: Option<Vec<Replacement>>,
        edit: impl Fn(&Design) -> Result<(Vec<ProposedChange>, Vec<Rewrite>), ProposalError>,
    ) -> Result<Proposal, ProposalError> {
        let rationale = rationale(text)?;
        if !self.exists()? {
            edit(&Design::read(&self.manifest)?)?;
            match fs::create_dir(&self.root) {
                Err(error) if error.kind() != io::ErrorKind::AlreadyExists => {
                    return Err(error.into());
                }
                _ => {}
            }
        }
        let _writing = self.writing()?;
        let existing = self.readable()?;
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
        let (changes, _) = edit(&design)?;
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
                documents: documents.clone(),
                unjournaled: false,
                approved_over: None,
            })?;
            match staged.persist_noclobber(self.file(&proposal.id)) {
                Ok(_) => break,
                Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                    proposal.id = ProposalId::numbered(proposal.id.number() + 1);
                }
                Err(error) => return Err(error.error.into()),
            }
        }
        sync_replaced(&self.file(&proposal.id))?;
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
                settle_pending_edit(project.project_path())?;
                let _running = self.lock()?;
                let _writing = self.writing()?;
                let earlier = self.recover_exclusively()?;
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
                let (changes, rewrites) = match &record.documents {
                    Some(documents) => design.replace(documents)?,
                    None => design.change(&requests)?,
                };
                if changes != record.proposal.changes {
                    return Err(self.damaged(
                        &format!("{}.json", reviewed.id),
                        "its changes do not describe the design",
                    ));
                }
                record.proposal.status = ProposalState::Approved { decision };
                record.rewrites = Some(rewrites);
                self.store_intent(&record)?;
                let decided = self.finish(record, audit)?;
                match decided.proposal.status {
                    ProposalState::Abandoned { ref cause, .. } => Err(ProposalError::Abandoned {
                        id: reviewed.id.clone(),
                        cause: cause.clone(),
                    }),
                    _ => Ok(decided.after(earlier)),
                }
            },
        )
    }

    pub fn reject(
        &self,
        reviewed: &Proposal,
        engineer: &str,
        reason: &str,
    ) -> Result<DecidedProposal, ProposalError> {
        self.audited(
            ProposalAction::Reject,
            &reviewed.id,
            engineer,
            Some(reason),
            |audit| {
                let decision = decision(engineer, Some(reason))?;
                let _project = ProjectLock::try_acquire(&self.manifest)?;
                let _running = self.lock()?;
                let _writing = self.writing()?;
                let earlier = self.recover_exclusively()?;
                let mut record = self.pending(&reviewed.id)?;
                if record.proposal != *reviewed {
                    return Err(ProposalError::ReviewedAnother(reviewed.id.clone()));
                }
                record.proposal.status = ProposalState::Rejected { decision };
                Ok(self.conclude(record, audit)?.after(earlier))
            },
        )
    }

    pub fn interrupted(&self) -> Result<Vec<Proposal>, ProposalError> {
        let mut proposals = self.readable()?;
        proposals.retain(is_approved);
        Ok(proposals)
    }

    pub(crate) fn has_unfinished(&self) -> Result<bool, ProposalError> {
        for proposal in self.readable()? {
            if is_approved(&proposal) || self.record(&proposal.id)?.unjournaled {
                return Ok(true);
            }
        }
        Ok(false)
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
        for proposal in self.readable()? {
            let mut record = self.record(&proposal.id)?;
            let approved = is_approved(&proposal);
            if !approved && !record.unjournaled {
                continue;
            }
            if !approved && self.is_journaled(&proposal) {
                record.unjournaled = false;
                self.save(&record)?;
                continue;
            }
            let mut audit = Audit::open(&self.manifest, ProposalAction::Recover, &proposal.id)
                .map_err(|source| ProposalError::DecisionNotJournaled {
                    id: proposal.id.clone(),
                    state: proposal.status.name(),
                    source,
                })?;
            if approved {
                finished.push(self.finish(record, &mut audit)?);
            } else {
                let decided = self.journal_outcome(record, &mut audit);
                if !decided.warnings.is_empty() {
                    finished.push(decided);
                }
            }
        }
        Ok(finished)
    }

    fn is_journaled(&self, proposal: &Proposal) -> bool {
        AgentJournal::read_tail(&self.manifest, usize::MAX).is_ok_and(|tail| {
            tail.entries.iter().any(|entry| {
                entry.proposal_id.as_deref() == Some(proposal.id.as_str())
                    && entry.decision == proposal.status.name()
                    && entry
                        .summary
                        .as_ref()
                        .is_some_and(|summary| summary["state"] == json!(proposal.status))
            })
        })
    }

    pub(crate) fn replaced_after(&self, document: DesignDocument, sha256: &str) -> bool {
        self.list().is_ok_and(|list| {
            list.proposals.iter().any(|proposal| {
                (is_approved(proposal) || matches!(proposal.status, ProposalState::Applied { .. }))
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
                ProposalError::Interrupted { id: stopped, .. }
                | ProposalError::Conflict { id: stopped, .. }
                    if stopped == id =>
                {
                    "interrupted"
                }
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
        let written = match record.approved_over.take() {
            Some(reviewed) => self.write_approved(&id, &rewrites, &reviewed),
            None => self.write_design(&id, &rewrites),
        };
        written
            .and_then(|cause| {
                let decision = approval_decision(&record)?;
                record.proposal.status = match cause {
                    Some(cause) => ProposalState::Abandoned { decision, cause },
                    None => ProposalState::Applied { decision },
                };
                self.conclude(record, audit)
            })
            .map_err(|error| match error {
                ProposalError::Conflict { .. } => error,
                error => ProposalError::Interrupted {
                    id,
                    cause: error.to_string(),
                },
            })
    }

    fn conclude(
        &self,
        mut record: Record,
        audit: &mut Audit,
    ) -> Result<DecidedProposal, ProposalError> {
        record.unjournaled = true;
        let unsynced = match self.save(&record) {
            Ok(()) => None,
            Err(error) => {
                let stored = self.record(&record.proposal.id);
                if !stored.is_ok_and(|stored| stored.proposal == record.proposal) {
                    return Err(error);
                }
                Some(format!(
                    "The decision is stored, but a power failure could still lose it: {error}"
                ))
            }
        };
        let mut decided = self.journal_outcome(record, audit);
        decided.warnings.extend(unsynced);
        Ok(decided)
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
        loop {
            let targets = self.targets(id, rewrites)?;
            let written = match Outcome::of(&targets) {
                Outcome::Finish => finish_design(&targets)?.then_some(None),
                Outcome::RollBack => roll_back_design(&targets)?.then(|| {
                    Some(format!(
                        "{} changed outside Isogaze before the approval was applied, so none of it was kept",
                        paths_in(&targets, InputState::EditedBeforeReplacement)
                    ))
                }),
                Outcome::Conflict => return Err(self.keep_conflict(id, &targets)?),
            };
            if let Some(cause) = written {
                return Ok(cause);
            }
        }
    }

    fn write_approved(
        &self,
        id: &ProposalId,
        rewrites: &[Rewrite],
        reviewed: &[ConflictInput],
    ) -> Result<Option<String>, ProposalError> {
        let targets = self.targets(id, rewrites)?;
        if !still_reviewed(id, &targets, reviewed)? {
            return Err(self.keep_conflict(id, &targets)?);
        }
        for target in targets
            .iter()
            .filter(|target| target.state != InputState::HoldsApproval)
        {
            write_atomic(&target.path, target.rewrite.after.as_bytes())?;
        }
        Ok(None)
    }

    fn keep_conflict(
        &self,
        id: &ProposalId,
        targets: &[Target],
    ) -> Result<ProposalError, ProposalError> {
        keep_versions(id, targets, true)?;
        let inputs = targets
            .iter()
            .map(|target| format!("{} {}", target.rewrite.path, target.state))
            .collect::<Vec<_>>()
            .join(", ");
        Ok(ProposalError::Conflict {
            id: id.clone(),
            project: self.manifest.clone(),
            inputs,
        })
    }

    pub fn conflict(&self, id: &ProposalId) -> Result<ApprovalConflict, ProposalError> {
        let record = self.record(id)?;
        if !is_approved(&record.proposal) {
            return Err(ProposalError::AlreadyDecided {
                id: id.clone(),
                state: record.proposal.status.name(),
            });
        }
        let targets = self.targets(id, record.rewrites.as_deref().unwrap_or_default())?;
        let undecided = match &record.approved_over {
            Some(reviewed) => !still_reviewed(id, &targets, reviewed)?,
            None => matches!(Outcome::of(&targets), Outcome::Conflict),
        };
        if !undecided {
            return Err(ProposalError::Invalid(format!(
                "the approval of proposal {id} has no conflict, so `isogaze project recover` finishes it"
            )));
        }
        describe_conflict(id, &targets)
    }

    pub fn resolve(
        &self,
        reviewed: &ApprovalConflict,
        keep: KeptVersion,
        engineer: &str,
        reason: &str,
    ) -> Result<DecidedProposal, ProposalError> {
        let id = &reviewed.id;
        self.audited(
            ProposalAction::Resolve,
            id,
            engineer,
            Some(reason),
            |audit| {
                let resolution = decision(engineer, Some(reason))?;
                let _project = ProjectLock::try_acquire(&self.manifest)?;
                let _running = self.lock()?;
                let _writing = self.writing()?;
                self.readable()?;
                if self.conflict(id)? != *reviewed {
                    return Err(ProposalError::ReviewedAnother(id.clone()));
                }
                let mut record = self.record(id)?;
                let targets = self.targets(id, record.rewrites.as_deref().unwrap_or_default())?;
                keep_versions(id, &targets, keep == KeptVersion::Current)?;
                match keep {
                    KeptVersion::Current => {
                        record.proposal.status = ProposalState::Abandoned {
                            decision: approval_decision(&record)?,
                            cause: format!(
                                "{} kept the current files: {}",
                                resolution.engineer,
                                resolution.reason.unwrap_or_default()
                            ),
                        };
                        record.rewrites = None;
                        record.approved_over = None;
                        self.conclude(record, audit)
                    }
                    KeptVersion::Approved => {
                        record.approved_over = Some(reviewed.inputs.clone());
                        self.save(&record)
                            .map_err(|error| ProposalError::Interrupted {
                                id: id.clone(),
                                cause: error.to_string(),
                            })?;
                        self.finish(record, audit)
                    }
                }
            },
        )
    }

    fn targets<'a>(
        &self,
        id: &ProposalId,
        rewrites: &'a [Rewrite],
    ) -> Result<Vec<Target<'a>>, ProposalError> {
        rewrites
            .iter()
            .map(|rewrite| self.inspect(id, rewrite))
            .collect()
    }

    fn inspect<'a>(
        &self,
        id: &ProposalId,
        rewrite: &'a Rewrite,
    ) -> Result<Target<'a>, ProposalError> {
        let directory = parent_directory(&self.manifest);
        let path = directory.join(&rewrite.path);
        let staged = staged_path(&path, id);
        let replaced = !holds(&staged, &rewrite.after)?;
        let edited = if replaced {
            InputState::EditedAfterReplacement
        } else {
            InputState::EditedBeforeReplacement
        };
        let state = match resolve(Path::new(&rewrite.path), directory) {
            Ok(_) if holds(&path, &rewrite.after)? => InputState::HoldsApproval,
            Ok(_) if holds(&path, &rewrite.before)? && replaced => InputState::PutBack,
            Ok(_) if holds(&path, &rewrite.before)? => InputState::NotReplaced,
            Ok(_) => edited,
            Err(SolveError::Io(error)) if error.kind() == io::ErrorKind::NotFound => edited,
            Err(error) => return Err(error.into()),
        };
        Ok(Target {
            rewrite,
            path,
            staged,
            replaced,
            state,
        })
    }

    fn store_intent(&self, record: &Record) -> Result<(), ProposalError> {
        let id = &record.proposal.id;
        let rewrites = record.rewrites.as_deref().unwrap_or_default();
        let Err(error) = self
            .stage_rewrites(id, rewrites)
            .and_then(|()| self.save(record))
        else {
            return Ok(());
        };
        match self.record(id) {
            Ok(stored) if stored.proposal.status == ProposalState::Pending => {
                self.discard_staged(&record.proposal);
                Err(error)
            }
            _ => Err(ProposalError::Interrupted {
                id: id.clone(),
                cause: error.to_string(),
            }),
        }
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
        let bytes = read_regular(&path, RECORD_BYTES)
            .map_err(|error| self.damaged(&name, &error.to_string()))?
            .ok_or_else(|| ProposalError::Unknown(id.clone()))?;
        let record: Record = serde_json::from_slice(&bytes)
            .map_err(|error| self.damaged(&name, &error.to_string()))?;
        if record.version != RECORD_VERSION {
            return Err(self.damaged(&name, "its version is not supported"));
        }
        let approved = is_approved(&record.proposal);
        if record.proposal.id != *id
            || record.rewrites.is_some() != approved
            || (record.approved_over.is_some() && !approved)
        {
            return Err(self.damaged(&name, "its content contradicts its name or state"));
        }
        let inputs = record.proposal.inputs.iter().map(|input| &input.path);
        let rewrites = record
            .rewrites
            .iter()
            .flatten()
            .map(|rewrite| &rewrite.path);
        if !inputs.chain(rewrites).all(|path| is_below(path)) {
            return Err(self.damaged(&name, "it names a file outside the project"));
        }
        Ok(record)
    }

    fn save(&self, record: &Record) -> Result<(), ProposalError> {
        let file = self.file(&record.proposal.id);
        require_regular_or_missing(&file)?;
        self.stage(record)?
            .persist(&file)
            .map_err(|error| error.error)?;
        Ok(sync_replaced(&file)?)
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
        let lock = open_regular(
            OpenOptions::new().create(true).truncate(false).write(true),
            &self.root.join(LOCK_FILE),
        )?;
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

fn approval_decision(record: &Record) -> Result<Decision, ProposalError> {
    record
        .proposal
        .status
        .decision()
        .cloned()
        .ok_or_else(|| ProposalError::Invalid("an approval has no decision".into()))
}

fn is_below(path: &str) -> bool {
    let mut components = Path::new(path).components().peekable();
    components.peek().is_some()
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn paths_in(targets: &[Target], state: InputState) -> String {
    targets
        .iter()
        .filter(|target| target.state == state)
        .map(|target| target.rewrite.path.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn finish_design(targets: &[Target]) -> Result<bool, ProposalError> {
    for target in targets
        .iter()
        .filter(|target| target.state == InputState::NotReplaced)
    {
        if !holds(&target.path, &target.rewrite.before)? {
            return Ok(false);
        }
        rename(&target.staged, &target.path)?;
    }
    Ok(true)
}

fn roll_back_design(targets: &[Target]) -> Result<bool, ProposalError> {
    for target in targets
        .iter()
        .filter(|target| target.state == InputState::HoldsApproval && target.replaced)
    {
        write_staged(&target.staged, &target.path, &target.rewrite.before)?;
        if !holds(&target.path, &target.rewrite.after)? {
            return Ok(false);
        }
        rename(&target.staged, &target.path)?;
    }
    Ok(true)
}

fn still_reviewed(
    id: &ProposalId,
    targets: &[Target],
    reviewed: &[ConflictInput],
) -> Result<bool, ProposalError> {
    let current = describe_conflict(id, targets)?.inputs;
    Ok(current.iter().all(|input| {
        input.state == InputState::HoldsApproval
            || reviewed
                .iter()
                .any(|seen| seen.path == input.path && seen.sha256 == input.sha256)
    }))
}

fn describe_conflict(
    id: &ProposalId,
    targets: &[Target],
) -> Result<ApprovalConflict, ProposalError> {
    let inputs = targets
        .iter()
        .map(|target| {
            let sha256 = match sha256_file(&target.path) {
                Ok(sha256) => Some(sha256),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            Ok(ConflictInput {
                path: target.rewrite.path.clone(),
                state: target.state,
                sha256,
            })
        })
        .collect::<io::Result<_>>()?;
    Ok(ApprovalConflict {
        id: id.clone(),
        inputs,
    })
}

fn keep_versions(
    id: &ProposalId,
    targets: &[Target],
    current_stays_in_place: bool,
) -> Result<(), ProposalError> {
    for target in targets {
        let version = |kind: &str| {
            let name = target
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            target.path.with_file_name(format!("{name}.{id}.{kind}"))
        };
        keep_copy(&version("before"), target.rewrite.before.as_bytes())?;
        keep_copy(&version("approved"), target.rewrite.after.as_bytes())?;
        let edited = matches!(
            target.state,
            InputState::EditedBeforeReplacement | InputState::EditedAfterReplacement
        );
        if !edited {
            continue;
        }
        match fs::metadata(&target.path) {
            Ok(metadata) if metadata.len() > RECORD_BYTES && current_stays_in_place => {}
            Ok(_) => {
                keep_copy(
                    &version("edited"),
                    &read_bounded(&target.path, RECORD_BYTES)?,
                )?;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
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

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
