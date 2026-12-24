use std::path::{Path, PathBuf};
use std::sync::Arc;

use isogaze_core::project::{LoadedProject, PreviewProject, ProjectError, sha256_bytes};
use isogaze_pipeline::{
    AgentJournal, DesignDocument, JournalTail, OverrideStore, PipelineDocument, ProjectEvidence,
    ProjectInspection, Proposal, ProposalState, ProposalStore, Provenance, design_inputs,
    inspect_project, read_solve_provenance,
};
use isogaze_verify::{ReportError, VerificationReport};
use serde_json::Value;
use thiserror::Error;

use crate::comparison_panel::{InputParam, InputValue};
use crate::proposal_review_panel::ProposalView;
use crate::review_text::json_text;

#[derive(Debug)]
pub struct ReviewedProject {
    pub path: PathBuf,
    pub loaded: LoadedProject,
    pub digest: String,
    pub inspection: ProjectInspection,
    pub evidence: Arc<ProjectEvidence>,
    pub solve_provenance: Option<Provenance>,
    pub report: Result<VerificationReport, String>,
    pub inputs: Result<Vec<InputParam>, String>,
}

#[derive(Debug, Error)]
#[error("{error}")]
pub struct UnreadableProject {
    pub error: String,
    pub evidence: Arc<ProjectEvidence>,
    pub missing_source: Option<PathBuf>,
}

#[derive(Debug, Default)]
pub struct LoadedProposals {
    pub path: PathBuf,
    pub proposals: Vec<ProposalView>,
    pub unreadable: Vec<String>,
    pub journal: JournalTail,
}

fn located(path: &Path) -> Result<PathBuf, String> {
    path.canonicalize()
        .map_err(|error| format!("Failed to locate {}: {error}", path.display()))
}

pub fn review_project(path: &Path) -> Result<ReviewedProject, UnreadableProject> {
    read_project(path).or_else(|_| {
        let evidence = Arc::new(ProjectEvidence::of_unreadable(path));
        read_project(path).map_err(|(error, missing_source)| UnreadableProject {
            error,
            evidence,
            missing_source,
        })
    })
}

fn read_project(path: &Path) -> Result<ReviewedProject, (String, Option<PathBuf>)> {
    let path = located(path).map_err(|error| (error, None))?;
    let failure = |error: &dyn std::fmt::Display| {
        format!("Failed to load project {}: {error}", path.display())
    };
    let digest = sha256_bytes(&std::fs::read(&path).map_err(|error| (failure(&error), None))?);
    let loaded = PreviewProject::load_safe(&path).map_err(|error| {
        let missing = if let ProjectError::MissingSourceFile { path } = &error {
            Some(path.clone())
        } else {
            None
        };
        (failure(&error), missing)
    })?;
    let report = match VerificationReport::read_solver_project(&loaded.project) {
        Err(ReportError::MissingReport) => VerificationReport::read_project(&loaded),
        report => report,
    }
    .map_err(|error| error.to_string());
    let directory = path.parent().unwrap_or(Path::new("."));
    let overrides = OverrideStore::of_project(&loaded.project, directory);
    let (inspection, evidence) = inspect_project(
        &path,
        &loaded.project,
        report.as_ref().ok(),
        overrides.as_ref().map_err(String::as_str),
    );
    let solve_provenance = inspection
        .finished_solution()
        .and_then(|result| read_solve_provenance(&result.path).ok());
    Ok(ReviewedProject {
        inputs: read_inputs(&loaded.project, &path),
        path,
        loaded,
        digest,
        inspection,
        evidence: Arc::new(evidence),
        solve_provenance,
        report,
    })
}

pub fn read_inputs(project: &PreviewProject, path: &Path) -> Result<Vec<InputParam>, String> {
    let pipeline = PipelineDocument::of_project(project)
        .map_err(|error| error.to_string())?
        .ok_or("the project has no pipeline, so it has no design inputs")?;
    let design = design_inputs(path).map_err(|error| error.to_string())?;
    let mut inputs = vec![InputParam {
        key: "pipeline.wall_time_s".into(),
        label: "Wall time limit".into(),
        value: InputValue::Number(pipeline.wall_time_s.duration().as_secs_f64()),
        unit: "s".into(),
    }];
    inputs.extend(
        design
            .documents
            .into_iter()
            .filter(|input| input.document == DesignDocument::Geometry)
            .map(|input| InputParam {
                key: "geometry.sha256".into(),
                label: "Geometry file SHA-256".into(),
                value: InputValue::Text(input.sha256),
                unit: String::new(),
            }),
    );
    inputs.extend(design.values.into_iter().map(|input| {
        InputParam {
            key: format!("{}.{}", input.document, input.label),
            label: format!("{} {}", input.document, input.label),
            value: match &input.value {
                Value::Number(found) => found
                    .as_f64()
                    .map_or_else(|| InputValue::Text(found.to_string()), InputValue::Number),
                value => InputValue::Text(json_text(value)),
            },
            unit: input.unit.unwrap_or_default(),
        }
    }));
    Ok(inputs)
}

pub fn load_proposals(path: &Path) -> Result<LoadedProposals, String> {
    let path = located(path)?;
    let store = ProposalStore::new(&path).map_err(|error| error.to_string())?;
    let listed = store.list().map_err(|error| error.to_string())?;
    Ok(LoadedProposals {
        journal: AgentJournal::read_tail(&path, 100).map_err(|error| error.to_string())?,
        path,
        proposals: listed
            .proposals
            .into_iter()
            .map(|proposal| ProposalView {
                staleness: store.staleness(&proposal),
                proposal,
            })
            .collect(),
        unreadable: listed.unreadable.iter().map(ToString::to_string).collect(),
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum EngineerDecision {
    Approve { reason: Option<String> },
    Reject { reason: String },
}

pub fn decide_proposal(
    path: &Path,
    proposal: &Proposal,
    engineer: &str,
    decision: &EngineerDecision,
) -> Result<String, String> {
    let store = ProposalStore::new(path).map_err(|error| error.to_string())?;
    let decided = match decision {
        EngineerDecision::Approve { reason } => {
            store.approve(proposal, engineer, reason.as_deref())
        }
        EngineerDecision::Reject { reason } => store.reject(proposal, engineer, reason),
    }
    .map_err(|error| error.to_string())?;
    let state = match &decided.proposal.status {
        ProposalState::Approved { .. } => {
            "approved, but writing the design inputs was interrupted, so it is not applied yet"
        }
        ProposalState::Applied { .. } => "approved and applied",
        ProposalState::Rejected { .. } => "rejected",
        status => status.name(),
    };
    let mut message = format!("Proposal {} {state}", decided.proposal.id);
    if !decided.warnings.is_empty() {
        message.push_str(&format!(" ({})", decided.warnings.join("; ")));
    }
    Ok(message)
}
