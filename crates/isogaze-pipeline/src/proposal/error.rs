use super::{DesignDocument, ProposalId, Staleness};
use crate::SolveError;
use isogaze_core::{journal::JournalError, project::ProjectError, project_lock::ProjectLockError};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ProposalError {
    #[error("the project has no pipeline entry, so it has no design to change")]
    NoPipeline,
    #[error("invalid proposal: {0}")]
    Invalid(String),
    #[error("{document} has no changeable parameter {parameter:?}")]
    UnknownParameter {
        document: DesignDocument,
        parameter: String,
    },
    #[error("{document} {parameter} is {current}, not {stated}")]
    OldValueMismatch {
        document: DesignDocument,
        parameter: String,
        current: String,
        stated: String,
    },
    #[error("the project already has {0} pending proposals, so an engineer must decide some first")]
    TooManyPending(usize),
    #[error("there is no proposal {0}")]
    Unknown(ProposalId),
    #[error("proposal {id} is already {state}")]
    AlreadyDecided { id: ProposalId, state: &'static str },
    #[error(
        "proposal {id} is stale, because these inputs changed after it was submitted: {changed}"
    )]
    Stale { id: ProposalId, changed: Staleness },
    #[error("proposal {0} differs from the one that was reviewed")]
    ReviewedAnother(ProposalId),
    #[error("the approval of proposal {0} is still being applied or was interrupted")]
    ApprovalInProgress(ProposalId),
    #[error(
        "proposal {id} is approved but was not fully applied: {cause}. Fix the cause, then run the project or decide another proposal to finish it"
    )]
    Interrupted { id: ProposalId, cause: String },
    #[error(
        "the approval of proposal {id} was interrupted, and Isogaze cannot tell which version of the inputs you want: {inputs}. Nothing was overwritten. Beside each input, the names that end in .{id}.before, .{id}.approved and .{id}.edited hold its versions. To continue, run `isogaze proposal resolve {} {id} --keep current` or `--keep approved`, with --engineer and --reason",
        quoted(project)
    )]
    Conflict {
        id: ProposalId,
        project: PathBuf,
        inputs: String,
    },
    #[error("proposal {id} was approved but not applied: {cause}")]
    Abandoned { id: ProposalId, cause: String },
    #[error("{} is not a readable proposal record: {reason}. Restore it from a backup. Without one, compare the design inputs with their earlier versions, then move the record to another folder", path.display())]
    Damaged { path: PathBuf, reason: String },
    #[error("the agent journal cannot be written, so nothing was decided: {0}")]
    Journal(std::io::Error),
    #[error(
        "the decision on proposal {id} is stored as {state}, but the agent journal cannot be written, so the decision is not finished: {source}"
    )]
    DecisionNotJournaled {
        id: ProposalId,
        state: &'static str,
        source: std::io::Error,
    },
    #[error(transparent)]
    Locked(#[from] ProjectLockError),
    #[error(transparent)]
    ProjectJournal(#[from] JournalError),
    #[error(transparent)]
    Design(#[from] SolveError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}
