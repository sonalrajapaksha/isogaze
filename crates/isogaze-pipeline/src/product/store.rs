use super::{
    Claim, ClaimEvidence, ClaimState, EngineerDecision, MAX_ENTRIES, ProductContent, ProductDraft,
    ProductEntry, ProductError, ProductModel,
    judge::{ResultFacts, judge, stored_evidence},
    region_change::StagedRecord,
};
use crate::{
    AgentJournal, OverrideStore, ResultCurrency, Solution,
    capability::measure,
    engineer_override::{alters_display, engineer_name, engineer_reason, utc_time},
    inspect_project,
    stage_store::read_json,
};
use isogaze_core::{
    journal::ManifestUpdate,
    project::{PRODUCT_MODEL_EXTENSION, PRODUCT_PROJECT_VERSION, PreviewProject, ProjectError},
    project_lock::{ProjectLock, resolve_project_path},
    sidecar::keep_copy,
};
use isogaze_verify::VerificationReport;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

const PROPOSER_CHARACTERS: usize = 200;

#[derive(Debug, Clone)]
pub struct ProductStore {
    path: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProductUpdate {
    pub entry: ProductEntry,
    pub copy_of_old_project: Option<PathBuf>,
}

impl ProductStore {
    pub fn new(project: &Path) -> Self {
        Self {
            path: resolve_project_path(project),
        }
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    fn load(&self) -> Result<PreviewProject, ProductError> {
        let raw = fs::read_to_string(&self.path).map_err(|source| ProjectError::Io {
            path: self.path.clone(),
            source,
        })?;
        Ok(PreviewProject::from_json(&raw)?)
    }

    fn current_result(&self) -> Result<CurrentResult, ProductError> {
        Ok(CurrentResult::read(&self.path, self.load()?))
    }

    pub fn read(&self) -> Result<ProductModel, ProductError> {
        ProductModel::of_project(&self.load()?)
    }

    pub fn claim_states(&self) -> Result<Vec<(String, ClaimState)>, ProductError> {
        let project = self.load()?;
        let model = ProductModel::of_project(&project)?;
        let claims: Vec<_> = model
            .entries
            .iter()
            .filter(|entry| entry.withdrawn.is_none())
            .filter_map(|entry| match &entry.content {
                ProductContent::Claim(claim) => Some((entry.id.clone(), claim)),
                _ => None,
            })
            .collect();
        if claims.is_empty() {
            return Ok(Vec::new());
        }
        let current = CurrentResult::read(&self.path, project);
        Ok(claims
            .into_iter()
            .map(|(id, claim)| {
                let now = current.judge(&model, &claim.requirement);
                (id, ClaimState::of(&claim.evidence, now))
            })
            .collect())
    }

    pub fn propose(
        &self,
        draft: ProductDraft,
        proposer: &str,
    ) -> Result<ProductUpdate, ProductError> {
        let result = matches!(draft, ProductDraft::Claim(_))
            .then(|| self.current_result())
            .transpose()?;
        self.update(result.as_ref(), |model| {
            if model.entries.len() >= MAX_ENTRIES {
                return Err(ProductError::Full);
            }
            let content = match draft {
                ProductDraft::Requirement(requirement) => {
                    requirement.validate()?;
                    ProductContent::Requirement(requirement)
                }
                ProductDraft::Assumption(assumption) => {
                    assumption.validate()?;
                    ProductContent::Assumption(assumption)
                }
                ProductDraft::Claim(request) => {
                    let evidence = result
                        .as_ref()
                        .ok_or(ProductError::ProjectChanged)?
                        .judge(model, &request.requirement)?;
                    ProductContent::Claim(Box::new(Claim {
                        requirement: request.requirement,
                        evidence,
                    }))
                }
            };
            let entry = new_entry(model, content, proposer);
            model.entries.push(entry.clone());
            Ok(entry)
        })
    }

    pub fn confirm(
        &self,
        reviewed: &ProductEntry,
        engineer: &str,
    ) -> Result<ProductUpdate, ProductError> {
        let engineer = engineer_name(engineer).map_err(ProductError::Invalid)?;
        let result = matches!(reviewed.content, ProductContent::Claim(_))
            .then(|| self.current_result())
            .transpose()?;
        let result = result.as_ref();
        self.decide("product_confirm", reviewed, &engineer, result, |model| {
            if reviewed.confirmed.is_some() {
                return Err(ProductError::AlreadyConfirmed(reviewed.id.clone()));
            }
            if let ProductContent::Claim(claim) = &reviewed.content {
                let open = model.unconfirmed_assumptions();
                if !open.is_empty() {
                    return Err(ProductError::ClaimRefused(vec![format!(
                        "an engineer must first confirm or withdraw {}",
                        open.join(", ")
                    )]));
                }
                let now = result
                    .ok_or(ProductError::ProjectChanged)?
                    .judge(model, &claim.requirement);
                if let ClaimState::OutOfDate(reasons) = ClaimState::of(&claim.evidence, now) {
                    return Err(ProductError::ClaimRefused(reasons));
                }
            }
            let staged = match &reviewed.content {
                ProductContent::Regions(change) => Some(change.stage(&self.path, &engineer)?),
                _ => None,
            };
            let entry = ProductEntry {
                confirmed: Some(decision(&engineer, None)),
                ..reviewed.clone()
            };
            Ok((entry, staged))
        })
    }

    pub fn withdraw(
        &self,
        reviewed: &ProductEntry,
        engineer: &str,
        reason: &str,
    ) -> Result<ProductUpdate, ProductError> {
        let engineer = engineer_name(engineer).map_err(ProductError::Invalid)?;
        let reason = engineer_reason(reason).map_err(ProductError::Invalid)?;
        self.decide("product_withdraw", reviewed, &engineer, None, |_| {
            let entry = ProductEntry {
                withdrawn: Some(decision(&engineer, Some(reason))),
                ..reviewed.clone()
            };
            Ok((entry, None))
        })
    }

    fn decide(
        &self,
        action: &str,
        reviewed: &ProductEntry,
        engineer: &str,
        result: Option<&CurrentResult>,
        change: impl FnOnce(&ProductModel) -> Result<(ProductEntry, Option<StagedRecord>), ProductError>,
    ) -> Result<ProductUpdate, ProductError> {
        self.update_with(result, |model| {
            let index = model
                .entries
                .iter()
                .position(|entry| entry.id == reviewed.id)
                .ok_or_else(|| ProductError::Unknown(reviewed.id.clone()))?;
            if model.entries[index] != *reviewed {
                return Err(ProductError::ReviewedAnother(reviewed.id.clone()));
            }
            if reviewed.withdrawn.is_some() {
                return Err(ProductError::Withdrawn(reviewed.id.clone()));
            }
            let (entry, staged) = change(model)?;
            let mut journal = AgentJournal::open(&self.path).map_err(ProductError::Audit)?;
            journal
                .append(json!({
                    "request_id": AgentJournal::next_request_id(),
                    "actor": "engineer",
                    "tool": action,
                    "decision": "allowed",
                    "arguments": {"entry": reviewed.id, "engineer": engineer},
                }))
                .and_then(|()| journal.sync())
                .map_err(ProductError::Audit)?;
            model.entries[index] = entry.clone();
            Ok((entry, staged))
        })
    }

    pub(super) fn update(
        &self,
        result: Option<&CurrentResult>,
        change: impl FnOnce(&mut ProductModel) -> Result<ProductEntry, ProductError>,
    ) -> Result<ProductUpdate, ProductError> {
        self.update_with(result, |model| Ok((change(model)?, None)))
    }

    fn update_with(
        &self,
        result: Option<&CurrentResult>,
        change: impl FnOnce(
            &mut ProductModel,
        ) -> Result<(ProductEntry, Option<StagedRecord>), ProductError>,
    ) -> Result<ProductUpdate, ProductError> {
        let lock = ProjectLock::try_acquire(&self.path)?;
        let update = ManifestUpdate::begin(&lock)?;
        let mut project = self.load()?;
        if result.is_some_and(|result| result.project != project) {
            return Err(ProductError::ProjectChanged);
        }
        let mut model = ProductModel::of_project(&project)?;
        let (entry, staged) = change(&mut model)?;
        let copy_of_old_project = if project.schema_version < PRODUCT_PROJECT_VERSION {
            let old = fs::read(&self.path).map_err(ProductError::Copy)?;
            let mut copy = self.path.clone().into_os_string();
            copy.push(format!(".schema-{}.json", project.schema_version));
            Some(keep_copy(Path::new(&copy), &old).map_err(ProductError::Copy)?)
        } else {
            None
        };
        let json = serde_json::to_string(&model)
            .map_err(|error| ProductError::Damaged(error.to_string()))?;
        project.extensions.insert(PRODUCT_MODEL_EXTENSION, &json)?;
        let saved = project.save_atomic(&self.path);
        if let Some(staged) = staged
            && matches!(saved, Ok(()) | Err(ProjectError::ReplacedNotSynced(_)))
        {
            staged.publish()?;
        }
        saved?;
        update.commit()?;
        Ok(ProductUpdate {
            entry,
            copy_of_old_project,
        })
    }
}

pub(super) fn new_entry(
    model: &ProductModel,
    content: ProductContent,
    proposer: &str,
) -> ProductEntry {
    ProductEntry {
        id: model.next_id(&content),
        content,
        proposed_by: proposer
            .chars()
            .filter(|letter| !alters_display(*letter))
            .take(PROPOSER_CHARACTERS)
            .collect(),
        proposed_at: utc_time(SystemTime::now()),
        confirmed: None,
        withdrawn: None,
    }
}

fn decision(engineer: &str, reason: Option<String>) -> EngineerDecision {
    EngineerDecision {
        engineer: engineer.into(),
        at: utc_time(SystemTime::now()),
        reason,
    }
}

pub(super) struct CurrentResult {
    project: PreviewProject,
    currency: ResultCurrency,
    report: Option<VerificationReport>,
    solution: Option<(Solution, String)>,
}

impl CurrentResult {
    fn read(path: &Path, project: PreviewProject) -> Self {
        let directory = path.parent().unwrap_or(Path::new("."));
        let overrides = OverrideStore::of_project(&project, directory);
        let report = VerificationReport::read_solver_project(&project).ok();
        let (inspection, _) = inspect_project(
            path,
            &project,
            report.as_ref(),
            overrides.as_ref().map_err(String::as_str),
        );
        let solution = inspection.finished_solution().and_then(|finished| {
            read_json(&finished.path)
                .ok()
                .map(|solution| (solution, finished.signature))
        });
        Self {
            project,
            currency: inspection.currency,
            report,
            solution,
        }
    }

    fn judge(
        &self,
        model: &ProductModel,
        requirement: &str,
    ) -> Result<ClaimEvidence, ProductError> {
        let (_, wanted) = model.requirement(requirement)?;
        let facts = ResultFacts {
            currency: &self.currency,
            report: self.report.as_ref(),
            solve_signature: self
                .solution
                .as_ref()
                .map(|(_, signature)| signature.as_str()),
            value: self
                .solution
                .as_ref()
                .and_then(|(solution, _)| measure(solution, &wanted.quantity)),
        };
        judge(model, requirement, &facts, stored_evidence)
    }
}
