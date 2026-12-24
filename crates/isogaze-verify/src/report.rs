use std::{collections::BTreeMap, path::Path};

use isogaze_core::project::{
    LoadedProject, PreviewProject, ProjectError, SOLVE_VERIFICATION_EXTENSION as SOLVER_EXTENSION,
    VERIFICATION_REPORT_EXTENSION as EXTENSION, source_fingerprint,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    CapabilityUse, CfdBounds, CfdConvergence, CfdMeshLimits, CheckDefinition, CheckOutcome,
    FeaBounds, FeaConvergence, FeaMeshLimits, ForceBalanceTolerance, MassBalanceTolerance,
    MeshFailure, ReferenceTolerance, ResultKind, Verdict, VerificationInputs,
    cfd_accuracy_definition, cfd_accuracy_range, cfd_boundary_consistency, cfd_boundary_definition,
    cfd_bounds, cfd_conservation, cfd_convergence, cfd_mesh_quality, cfd_reference_comparison,
    fea_accuracy_definition, fea_accuracy_range, fea_boundary_consistency, fea_boundary_definition,
    fea_bounds, fea_conservation, fea_convergence, fea_mesh_quality, fea_reference_comparison,
};

pub(crate) const REPORT_VERSION: u32 = 1;
const CALCULIX_FORCE_TABLE: &str = "beam.dat";
const UNFINISHED_RUN: &str = "unfinished-run";
const MESH_QUALITY_CHECKS: [&str; 3] = [
    "cfd.mesh-quality",
    "fea.mesh-quality",
    "analysis.mesh-quality",
];
pub(crate) const SCOPE_OF_CHECKS: &str = "These checks assess agreement with the stated model. Physical validation and discretization error estimation are outside their coverage.";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResultIdentity {
    pub id: String,
    pub source_sha256: String,
    pub source_generation: u64,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub supporting_sha256: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SolverProvenance {
    pub case_id: String,
    pub solver_version: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerificationRequest {
    pub result: ResultIdentity,
    pub provenance: SolverProvenance,
    pub inputs: VerificationInputs,
    pub thresholds: VerificationThresholds,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum VerificationThresholds {
    SimpleFoamLaminarDuct(CfdThresholds),
    CalculixLinearCantilever(FeaThresholds),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CfdThresholds {
    pub convergence: CfdConvergence,
    pub mesh: CfdMeshLimits,
    pub conservation: MassBalanceTolerance,
    pub bounds: CfdBounds,
    pub reference: ReferenceTolerance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FeaThresholds {
    pub convergence: FeaConvergence,
    pub mesh: FeaMeshLimits,
    pub conservation: ForceBalanceTolerance,
    pub bounds: FeaBounds,
    pub reference: ReferenceTolerance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ReportCheck {
    pub id: String,
    pub version: u32,
    pub method: String,
    pub thresholds: Value,
    #[serde(flatten)]
    pub outcome: CheckOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Coverage {
    pub not_applicable_checks: Vec<String>,
    pub limitations: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EvidenceSeries {
    pub quantity: String,
    pub first_sample_index: usize,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeshQualityOverride {
    pub engineer: String,
    pub reason: String,
    pub recorded_at: String,
    pub mesh_sha256: String,
    pub failures: Vec<MeshFailure>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct VerificationReport {
    pub schema_version: u32,
    pub kind: ResultKind,
    pub result: ResultIdentity,
    pub provenance: SolverProvenance,
    pub verdict: Verdict,
    pub checks: Vec<ReportCheck>,
    pub coverage: Coverage,
    pub plots: Vec<EvidenceSeries>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_quality_override: Option<MeshQualityOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capability: Option<CapabilityUse>,
}

#[derive(Debug, thiserror::Error)]
pub enum ReportError {
    #[error("Verification input and threshold configurations describe different result kinds")]
    KindMismatch,
    #[error("Verification requires a result ID, source digest, case ID and solver version")]
    InvalidIdentity,
    #[error(
        "The last pipeline run did not finish, so the project has no current report. Run the pipeline again"
    )]
    UnfinishedRun,
    #[error("The report does not match the project's current result source")]
    SourceMismatch,
    #[error(
        "The stored solver report does not record the SHA-256 of {0}, so its evidence cannot be identified. Solve the case again"
    )]
    MissingSourceDigest(&'static str),
    #[error("The project has no verification report")]
    MissingReport,
    #[error("A mesh quality override applies only to a report whose mesh quality check failed")]
    UnneededOverride,
    #[error("The verification report has an unsupported version or an inconsistent verdict")]
    InvalidReport,
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Project(#[from] ProjectError),
}

impl ReportError {
    pub fn is_stored(&self) -> bool {
        matches!(self, Self::Project(ProjectError::ReplacedNotSynced(_)))
    }
}

impl VerificationRequest {
    pub fn run(&self) -> Result<VerificationReport, ReportError> {
        require_identity(&self.result, &self.provenance)?;
        let inputs = &self.inputs;
        let checks = match (&self.thresholds, inputs) {
            (
                VerificationThresholds::SimpleFoamLaminarDuct(l),
                VerificationInputs::SimpleFoamLaminarDuct(_),
            ) => vec![
                record(
                    l.convergence.definition(),
                    cfd_convergence(inputs, &l.convergence),
                )?,
                record(l.mesh.definition(), cfd_mesh_quality(inputs, &l.mesh))?,
                record(
                    l.conservation.definition(),
                    cfd_conservation(inputs, &l.conservation),
                )?,
                record(l.bounds.definition(), cfd_bounds(inputs, &l.bounds))?,
                record(cfd_boundary_definition(), cfd_boundary_consistency(inputs))?,
                record(
                    l.reference.cfd_definition(),
                    cfd_reference_comparison(inputs, &l.reference),
                )?,
                record(cfd_accuracy_definition(), cfd_accuracy_range(inputs))?,
            ],
            (
                VerificationThresholds::CalculixLinearCantilever(l),
                VerificationInputs::CalculixLinearCantilever(_),
            ) => vec![
                record(
                    l.convergence.definition(),
                    fea_convergence(inputs, &l.convergence),
                )?,
                record(l.mesh.definition(), fea_mesh_quality(inputs, &l.mesh))?,
                record(
                    l.conservation.definition(),
                    fea_conservation(inputs, &l.conservation),
                )?,
                record(l.bounds.definition(), fea_bounds(inputs, &l.bounds))?,
                record(fea_boundary_definition(), fea_boundary_consistency(inputs))?,
                record(
                    l.reference.fea_definition(),
                    fea_reference_comparison(inputs, &l.reference),
                )?,
                record(fea_accuracy_definition(), fea_accuracy_range(inputs))?,
            ],
            _ => return Err(ReportError::KindMismatch),
        };
        let mut limitations = vec![SCOPE_OF_CHECKS.into()];
        let plots = match inputs {
            VerificationInputs::SimpleFoamLaminarDuct(data) => {
                limitations
                    .push("The isothermal steady model has no solved energy balance.".into());
                data.residual_history
                    .iter()
                    .take(16)
                    .map(|(name, values)| {
                        let first_sample_index = values.len().saturating_sub(64);
                        EvidenceSeries {
                            quantity: format!("initial_residual.{name}"),
                            first_sample_index,
                            values: values[first_sample_index..]
                                .iter()
                                .map(|&value| value.is_finite().then_some(value))
                                .collect(),
                        }
                    })
                    .collect()
            }
            VerificationInputs::CalculixLinearCantilever(_) => {
                limitations.push("The force check covers translational balance. The displacement screen does not establish local small strain.".into());
                Vec::new()
            }
        };
        let coverage = Coverage {
            not_applicable_checks: checks
                .iter()
                .filter(|check| check.outcome.verdict == Verdict::NotApplicable)
                .map(|check| check.id.clone())
                .collect(),
            limitations,
        };
        Ok(VerificationReport {
            schema_version: REPORT_VERSION,
            kind: inputs.kind(),
            result: self.result.clone(),
            provenance: self.provenance.clone(),
            verdict: worst(&checks),
            checks,
            coverage,
            plots,
            mesh_quality_override: None,
            capability: None,
        })
    }
}

impl VerificationReport {
    pub fn with_checks(
        mut self,
        checks: impl IntoIterator<Item = ReportCheck>,
    ) -> Result<Self, ReportError> {
        for check in checks {
            if check.outcome.verdict == Verdict::NotApplicable {
                self.coverage.not_applicable_checks.push(check.id.clone());
            }
            self.checks.push(check);
        }
        self.verdict = worst(&self.checks);
        self.validate()?;
        Ok(self)
    }

    pub fn with_mesh_quality_override(
        mut self,
        accepted: MeshQualityOverride,
    ) -> Result<Self, ReportError> {
        if !self.mesh_quality_failed() {
            return Err(ReportError::UnneededOverride);
        }
        self.coverage.limitations.push(format!(
            "The mesh fails its quality limits. {} accepted it at {} for this reason: {}",
            accepted.engineer, accepted.recorded_at, accepted.reason
        ));
        self.mesh_quality_override = Some(accepted);
        Ok(self)
    }

    fn mesh_quality_failed(&self) -> bool {
        self.checks.iter().any(|check| {
            MESH_QUALITY_CHECKS.contains(&check.id.as_str())
                && check.outcome.verdict == Verdict::Fail
        })
    }

    pub fn read_project(loaded: &LoadedProject) -> Result<Self, ReportError> {
        let json = loaded
            .project
            .extensions
            .get(EXTENSION)
            .ok_or(ReportError::MissingReport)?;
        let report: Self = serde_json::from_str(&json)?;
        report.validate_for_project(loaded)?;
        Ok(report)
    }

    pub fn store_project(&self, mut loaded: LoadedProject) -> Result<(), ReportError> {
        self.validate_for_project(&loaded)?;
        loaded
            .project
            .extensions
            .insert(EXTENSION, &serde_json::to_string(self)?)?;
        if loaded.project.extensions.get(SOLVER_EXTENSION).is_some() {
            loaded.project.extensions.insert(SOLVER_EXTENSION, "null")?;
        }
        if source_fingerprint(&loaded.resolved_source_path)? != self.result.source_sha256 {
            return Err(ReportError::SourceMismatch);
        }
        loaded.project.save_atomic(&loaded.project_path)?;
        Ok(())
    }

    pub fn read_solver_project(project: &PreviewProject) -> Result<Self, ReportError> {
        let json = project
            .extensions
            .get(SOLVER_EXTENSION)
            .ok_or(ReportError::MissingReport)?;
        let stored: Value = serde_json::from_str(&json)?;
        if stored == UNFINISHED_RUN {
            return Err(ReportError::UnfinishedRun);
        }
        let report =
            serde_json::from_value::<Option<Self>>(stored)?.ok_or(ReportError::MissingReport)?;
        report.validate_solver_report()?;
        Ok(report)
    }

    pub fn mark_unfinished_run(
        mut project: PreviewProject,
        path: &Path,
    ) -> Result<(), ReportError> {
        project
            .extensions
            .insert(SOLVER_EXTENSION, &serde_json::to_string(UNFINISHED_RUN)?)?;
        project.save_atomic(path)?;
        Ok(())
    }

    pub fn store_solver_project(
        &self,
        mut project: PreviewProject,
        path: &Path,
    ) -> Result<(), ReportError> {
        self.validate_solver_report()?;
        project
            .extensions
            .insert(SOLVER_EXTENSION, &serde_json::to_string(self)?)?;
        project.save_atomic(path)?;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), ReportError> {
        if self.schema_version != REPORT_VERSION
            || !self.has_every_check()
            || self.verdict != worst(&self.checks)
            || (self.mesh_quality_override.is_some() && !self.mesh_quality_failed())
        {
            return Err(ReportError::InvalidReport);
        }
        Ok(())
    }

    fn has_every_check(&self) -> bool {
        const SHARED_CHECKS: usize = 6;
        const ADDED_CHECKS: [&str; 2] =
            [crate::analysis::EXPECTED_VALUES_CHECK, "material.plausible"];
        if let ResultKind::Analysis(capability) = self.kind {
            return capability
                .required_checks()
                .all(|id| self.checks.iter().any(|check| check.id == id));
        }
        let judged_by_reference = || {
            self.checks.iter().any(|check| {
                check.id.ends_with(".reference-comparison")
                    && check.outcome.verdict != Verdict::NotApplicable
            })
        };
        let own_checks = self
            .checks
            .iter()
            .filter(|check| !ADDED_CHECKS.contains(&check.id.as_str()))
            .count();
        own_checks == SHARED_CHECKS + 1 || (own_checks == SHARED_CHECKS && judged_by_reference())
    }

    pub fn validate_solver_report(&self) -> Result<(), ReportError> {
        self.validate()?;
        if self.kind == ResultKind::CalculixLinearCantilever
            && !self
                .result
                .supporting_sha256
                .get(CALCULIX_FORCE_TABLE)
                .is_some_and(|digest| is_sha256(digest))
        {
            return Err(ReportError::MissingSourceDigest(CALCULIX_FORCE_TABLE));
        }
        Ok(())
    }

    fn validate_for_project(&self, loaded: &LoadedProject) -> Result<(), ReportError> {
        self.validate()?;
        if !loaded.source_fingerprint_matches
            || self.result.source_sha256 != loaded.observed_source_sha256
        {
            return Err(ReportError::SourceMismatch);
        }
        Ok(())
    }
}

pub(crate) fn require_identity(
    identity: &ResultIdentity,
    provenance: &SolverProvenance,
) -> Result<(), ReportError> {
    if identity.id.trim().is_empty()
        || !is_sha256(&identity.source_sha256)
        || !identity
            .supporting_sha256
            .values()
            .all(|digest| is_sha256(digest))
        || provenance.case_id.trim().is_empty()
        || provenance.solver_version.trim().is_empty()
    {
        return Err(ReportError::InvalidIdentity);
    }
    Ok(())
}

fn is_sha256(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn record<T: Serialize>(
    definition: CheckDefinition<T>,
    outcome: CheckOutcome,
) -> Result<ReportCheck, serde_json::Error> {
    Ok(ReportCheck {
        id: definition.id.into(),
        version: definition.version,
        method: definition.method.into(),
        thresholds: serde_json::to_value(definition.thresholds)?,
        outcome,
    })
}

pub(crate) fn worst(checks: &[ReportCheck]) -> Verdict {
    checks
        .iter()
        .map(|check| check.outcome.verdict)
        .max()
        .unwrap_or(Verdict::NotApplicable)
}
