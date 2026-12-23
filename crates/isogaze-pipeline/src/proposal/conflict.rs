use super::{ProposalId, design::Rewrite};
use serde::{Deserialize, Serialize};
use std::{fmt, path::PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum KeptVersion {
    Current,
    Approved,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputState {
    NotReplaced,
    HoldsApproval,
    EditedBeforeReplacement,
    EditedAfterReplacement,
    PutBack,
}

impl fmt::Display for InputState {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::NotReplaced => "holds the earlier content",
            Self::HoldsApproval => "holds the approved content",
            Self::EditedBeforeReplacement => "was edited before the approval replaced it",
            Self::EditedAfterReplacement => "was edited after the approval replaced it",
            Self::PutBack => "holds the earlier content again, or was never replaced",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictInput {
    pub path: String,
    pub state: InputState,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ApprovalConflict {
    pub id: ProposalId,
    pub inputs: Vec<ConflictInput>,
}

pub(super) struct Target<'a> {
    pub rewrite: &'a Rewrite,
    pub path: PathBuf,
    pub staged: PathBuf,
    pub replaced: bool,
    pub state: InputState,
}

pub(super) enum Outcome {
    Finish,
    RollBack,
    Conflict,
}

impl Outcome {
    pub(super) fn of(targets: &[Target]) -> Self {
        let any = |state| targets.iter().any(|target| target.state == state);
        match (
            any(InputState::EditedBeforeReplacement),
            any(InputState::EditedAfterReplacement),
            any(InputState::PutBack),
        ) {
            (true, false, _) => Self::RollBack,
            (true, true, _) | (false, _, true) => Self::Conflict,
            (false, _, false) => Self::Finish,
        }
    }
}
