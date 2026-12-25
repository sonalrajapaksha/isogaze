mod contact_draft;
mod contacts;
mod judge;
mod region_change;
mod store;
#[cfg(test)]
mod tests;

pub use contact_draft::{
    ChosenContact, ContactDraft, accepted_contacts, draft_contacts, found_contacts,
};
pub use contacts::{
    AssemblyContact, ContactChoice, ContactView, contact_views, require_solvable_contacts,
};
pub use judge::{ClaimEvidence, ClaimState};
pub use region_change::RegionChange;
pub use store::{ProductStore, ProductUpdate};

use crate::engineer_override::alters_display;
use isogaze_core::{
    journal::JournalError,
    project::{PRODUCT_MODEL_EXTENSION, PreviewProject, ProjectError, sha256_bytes},
    project_lock::ProjectLockError,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

const MODEL_VERSION: u32 = 1;
const MAX_ENTRIES: usize = 256;
const TEXT_CHARACTERS: usize = 1000;
const NAME_CHARACTERS: usize = 128;

#[derive(Debug, Error)]
pub enum ProductError {
    #[error("invalid entry: {0}")]
    Invalid(String),
    #[error("the project has no entry {0}")]
    Unknown(String),
    #[error("entry {0} is already confirmed")]
    AlreadyConfirmed(String),
    #[error("entry {0} is withdrawn")]
    Withdrawn(String),
    #[error("entry {0} differs from the one that was reviewed")]
    ReviewedAnother(String),
    #[error("the project changed while the claim was checked. Try again")]
    ProjectChanged,
    #[error("the claim is refused: {}", .0.join("; "))]
    ClaimRefused(Vec<String>),
    #[error("the project holds {MAX_ENTRIES} entries, which is the limit")]
    Full,
    #[error("the product model in the project cannot be read: {0}")]
    Damaged(String),
    #[error("the old project file could not be copied, so nothing was changed: {0}")]
    Copy(std::io::Error),
    #[error("the agent journal cannot be written, so nothing was changed: {0}")]
    Audit(std::io::Error),
    #[error("the region record cannot be written, so nothing was changed: {0}")]
    Record(std::io::Error),
    #[error(
        "the decision is stored, but the region record could not be replaced: {0}. The regions may still use their old faces. Withdraw the entry and propose it again"
    )]
    RecordKept(std::io::Error),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Journal(#[from] JournalError),
    #[error(transparent)]
    Locked(#[from] ProjectLockError),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    AtMost(f64),
    AtLeast(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Requirement {
    pub quantity: String,
    pub unit: String,
    pub limit: Limit,
    pub load_case: String,
    pub safety_factor: f64,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Assumption {
    pub statement: String,
    pub reason: String,
    pub effect: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClaimRequest {
    pub requirement: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProductDraft {
    Requirement(Requirement),
    Assumption(Assumption),
    Claim(ClaimRequest),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub requirement: String,
    pub evidence: ClaimEvidence,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ProductContent {
    Requirement(Requirement),
    Assumption(Assumption),
    Claim(Box<Claim>),
    Contact(Box<AssemblyContact>),
    Regions(RegionChange),
}

impl ProductContent {
    const fn prefix(&self) -> &'static str {
        match self {
            Self::Requirement(_) => "requirement",
            Self::Assumption(_) => "assumption",
            Self::Claim(_) => "claim",
            Self::Contact(_) => "contact",
            Self::Regions(_) => "regions",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EngineerDecision {
    pub engineer: String,
    pub at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductEntry {
    pub id: String,
    pub content: ProductContent,
    pub proposed_by: String,
    pub proposed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirmed: Option<EngineerDecision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub withdrawn: Option<EngineerDecision>,
}

impl ProductEntry {
    pub fn is_confirmed(&self) -> bool {
        self.confirmed.is_some() && self.withdrawn.is_none()
    }

    pub fn digest(&self) -> String {
        sha256_bytes(&serde_json::to_vec(self).expect("an entry is plain data"))
    }

    pub fn state(&self) -> &'static str {
        match (&self.withdrawn, &self.confirmed) {
            (Some(_), _) => "withdrawn",
            (None, Some(_)) => "confirmed",
            (None, None) => "proposed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductModel {
    pub version: u32,
    pub entries: Vec<ProductEntry>,
}

impl Default for ProductModel {
    fn default() -> Self {
        Self {
            version: MODEL_VERSION,
            entries: Vec::new(),
        }
    }
}

impl ProductModel {
    pub fn of_project(project: &PreviewProject) -> Result<Self, ProductError> {
        let Some(json) = project.extensions.get(PRODUCT_MODEL_EXTENSION) else {
            return Ok(Self::default());
        };
        let model: Self = serde_json::from_str(&json)
            .map_err(|error| ProductError::Damaged(error.to_string()))?;
        if model.version != MODEL_VERSION {
            return Err(ProductError::Damaged(format!(
                "version {} is not supported",
                model.version
            )));
        }
        Ok(model)
    }

    pub fn entry(&self, id: &str) -> Result<&ProductEntry, ProductError> {
        self.entries
            .iter()
            .find(|entry| entry.id == id)
            .ok_or_else(|| ProductError::Unknown(id.into()))
    }

    fn requirement(&self, id: &str) -> Result<(&ProductEntry, &Requirement), ProductError> {
        let entry = self.entry(id)?;
        match &entry.content {
            ProductContent::Requirement(requirement) => Ok((entry, requirement)),
            _ => Err(ProductError::Invalid(format!("{id} is not a requirement"))),
        }
    }

    fn unconfirmed_assumptions(&self) -> Vec<&str> {
        self.entries
            .iter()
            .filter(|entry| matches!(entry.content, ProductContent::Assumption(_)))
            .filter(|entry| entry.state() == "proposed")
            .map(|entry| entry.id.as_str())
            .collect()
    }

    fn assumptions_sha256(&self) -> String {
        let assumptions: String = self
            .entries
            .iter()
            .filter(|entry| entry.withdrawn.is_none())
            .filter_map(|entry| match &entry.content {
                ProductContent::Assumption(assumption) => Some(format!(
                    "{} {}\n",
                    entry.id,
                    serde_json::to_string(assumption).expect("an assumption is plain data")
                )),
                _ => None,
            })
            .collect();
        sha256_bytes(assumptions.as_bytes())
    }

    fn next_id(&self, content: &ProductContent) -> String {
        let prefix = content.prefix();
        let count = self
            .entries
            .iter()
            .filter(|entry| entry.content.prefix() == prefix)
            .count();
        format!("{prefix}-{}", count + 1)
    }
}

impl Requirement {
    fn validate(&self) -> Result<(), ProductError> {
        text("quantity", &self.quantity, NAME_CHARACTERS)?;
        text("unit", &self.unit, NAME_CHARACTERS)?;
        text("load_case", &self.load_case, TEXT_CHARACTERS)?;
        text("source", &self.source, TEXT_CHARACTERS)?;
        let (Limit::AtMost(limit) | Limit::AtLeast(limit)) = self.limit;
        if !limit.is_finite() || limit <= 0. {
            return Err(ProductError::Invalid("limit must be above 0".into()));
        }
        if !(1. ..=1000.).contains(&self.safety_factor) {
            return Err(ProductError::Invalid(
                "safety_factor must be from 1 to 1000".into(),
            ));
        }
        Ok(())
    }

    pub fn allowed(&self) -> f64 {
        match self.limit {
            Limit::AtMost(limit) => limit / self.safety_factor,
            Limit::AtLeast(limit) => limit * self.safety_factor,
        }
    }

    pub fn margin(&self, value: f64) -> f64 {
        let allowed = self.allowed();
        match self.limit {
            Limit::AtMost(_) => (allowed - value.abs()) / allowed,
            Limit::AtLeast(_) => (value - allowed) / allowed,
        }
    }
}

impl Assumption {
    fn validate(&self) -> Result<(), ProductError> {
        text("statement", &self.statement, TEXT_CHARACTERS)?;
        text("reason", &self.reason, TEXT_CHARACTERS)?;
        text("effect", &self.effect, TEXT_CHARACTERS)
    }
}

fn text(name: &str, value: &str, limit: usize) -> Result<(), ProductError> {
    if value.trim().is_empty() || value.chars().count() > limit || value.chars().any(alters_display)
    {
        return Err(ProductError::Invalid(format!(
            "{name} needs 1 to {limit} characters on one line"
        )));
    }
    Ok(())
}
