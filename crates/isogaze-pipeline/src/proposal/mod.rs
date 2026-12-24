mod conflict;
mod design;
mod error;
mod parameter;
mod store;

use crate::engineer_override::alters_display;
pub use conflict::{ApprovalConflict, ConflictInput, InputState, KeptVersion};
pub(crate) use design::Replacement;
pub use error::ProposalError;
pub use parameter::{ChangeRequest, DesignParameter, DesignValue, ParameterValue, ProposedChange};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{fmt, path::Path};
pub use store::{DecidedProposal, ProposalAction, ProposalList, ProposalStore};

const RATIONALE_CHARACTERS: usize = 4000;
const CLIENT_CHARACTERS: usize = 128;
const ID_PREFIX: &str = "p-";
const ID_BYTES: usize = 16;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DesignDocument {
    Geometry,
    Mesh,
    Case,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DesignInputs {
    pub values: Vec<DesignValue>,
    pub documents: Vec<DocumentRevision>,
}

pub fn design_inputs(project: &Path) -> Result<DesignInputs, ProposalError> {
    design::Design::read(&project.canonicalize()?)?.inputs()
}

impl fmt::Display for DesignDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(match self {
            Self::Geometry => "geometry",
            Self::Mesh => "mesh",
            Self::Case => "case",
        })
    }
}

#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct ProposalId(String);

impl ProposalId {
    pub(crate) fn numbered(number: u64) -> Self {
        Self(format!("{ID_PREFIX}{number:04}"))
    }

    pub(crate) fn number(&self) -> u64 {
        self.0[ID_PREFIX.len()..].parse().unwrap_or_default()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ProposalId {
    type Error = ProposalError;

    fn try_from(text: String) -> Result<Self, ProposalError> {
        let canonical = text.len() <= ID_BYTES
            && text
                .strip_prefix(ID_PREFIX)
                .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()))
                .and_then(|digits| digits.parse().ok())
                .is_some_and(|number| Self::numbered(number).0 == text);
        if canonical {
            Ok(Self(text))
        } else {
            Err(ProposalError::Invalid(format!(
                "a proposal ID looks like {}",
                Self::numbered(1)
            )))
        }
    }
}

impl std::str::FromStr for ProposalId {
    type Err = ProposalError;

    fn from_str(text: &str) -> Result<Self, ProposalError> {
        text.to_owned().try_into()
    }
}

impl From<ProposalId> for String {
    fn from(id: ProposalId) -> Self {
        id.0
    }
}

impl fmt::Display for ProposalId {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRevision {
    pub name: String,
    pub manifest: String,
    pub pipeline_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DocumentRevision {
    pub document: DesignDocument,
    pub path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Submitter {
    pub client: String,
    pub request_id: u64,
}

impl Submitter {
    pub fn new(client: &str, request_id: u64) -> Self {
        Self {
            client: client
                .chars()
                .filter(|letter| !alters_display(*letter))
                .take(CLIENT_CHARACTERS)
                .collect(),
            request_id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub engineer: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub decided_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProposalState {
    Pending,
    Approved { decision: Decision },
    Applied { decision: Decision },
    Rejected { decision: Decision },
    Abandoned { decision: Decision, cause: String },
}

impl ProposalState {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved { .. } => "approved",
            Self::Applied { .. } => "applied",
            Self::Rejected { .. } => "rejected",
            Self::Abandoned { .. } => "abandoned",
        }
    }

    pub fn decision(&self) -> Option<&Decision> {
        match self {
            Self::Pending => None,
            Self::Approved { decision }
            | Self::Applied { decision }
            | Self::Rejected { decision }
            | Self::Abandoned { decision, .. } => Some(decision),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Proposal {
    pub id: ProposalId,
    pub project: ProjectRevision,
    pub inputs: Vec<DocumentRevision>,
    pub changes: Vec<ProposedChange>,
    pub rationale: String,
    pub submitted_by: Submitter,
    pub submitted_at: String,
    pub status: ProposalState,
}

#[derive(Debug, Clone)]
pub struct ProposalDraft {
    pub changes: Vec<ChangeRequest>,
    pub rationale: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Staleness {
    pub project: bool,
    pub documents: Vec<DesignDocument>,
}

impl Staleness {
    pub fn is_stale(&self) -> bool {
        self.project || !self.documents.is_empty()
    }
}

impl fmt::Display for Staleness {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        let mut names: Vec<_> = self.documents.iter().map(ToString::to_string).collect();
        if self.project {
            names.insert(0, "project pipeline".into());
        }
        formatter.write_str(&names.join(", "))
    }
}

fn rationale(text: &str) -> Result<String, ProposalError> {
    let text = text.trim();
    let control = |letter: char| alters_display(letter) && letter != '\n';
    if text.is_empty() || text.chars().count() > RATIONALE_CHARACTERS || text.chars().any(control) {
        return Err(ProposalError::Invalid(format!(
            "the rationale needs 1 to {RATIONALE_CHARACTERS} characters without control or text direction characters"
        )));
    }
    Ok(text.into())
}
