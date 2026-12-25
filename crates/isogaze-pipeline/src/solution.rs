use crate::{
    CaseDocument, ContinuedRun, Evidence, InteriorPressureDrop, Progress, ResultStanding,
    SolveError, SolvedDataset, Solver, publish_artifact,
};
use isogaze_core::graph::CancellationToken;
use isogaze_verify::{EquilibriumResidual, ResultIdentity, Verdict, VerificationReport};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Debug, Serialize, Deserialize)]
pub struct Provenance {
    pub solver: Solver,
    pub version: String,
    pub image: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_sha256: Option<crate::EngineDigest>,
    pub platform: String,
    pub host_os: String,
    #[serde(default = "one_core")]
    pub cpu_cores: u32,
    pub container_memory_limit_bytes: u64,
    pub staging_limit_bytes: u64,
    #[serde(default)]
    pub staging_peak_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuation: Option<ContinuedRun>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repairs: Vec<crate::RepairRecord>,
    pub wall_time_limit_ms: u64,
    pub case: CaseDocument,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub supporting_sha256: BTreeMap<String, String>,
    pub exit_code: i32,
    pub solver_wall_ms: u64,
    pub connector_wall_ms: u64,
    pub docker_client_peak_bytes: Option<u64>,
    pub container_peak_bytes: Option<u64>,
}

fn one_core() -> u32 {
    1
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Solution {
    pub provenance: Provenance,
    pub progress: Vec<Progress>,
    pub log: String,
    pub evidence: Evidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior_pressure_drop: Option<InteriorPressureDrop>,
    pub dataset: SolvedDataset,
    pub(crate) identity: ResultIdentity,
    pub(crate) equilibrium_residual: Option<EquilibriumResidual>,
}

#[derive(Debug)]
pub struct SolveResult {
    pub solution: Solution,
    pub verification_report: VerificationReport,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SolveSummary {
    pub status: String,
    pub destination: Option<PathBuf>,
    pub solver: Solver,
    pub version: String,
    pub image: String,
    pub points: usize,
    pub cells: usize,
    pub progress_events: usize,
    pub evidence: Evidence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interior_pressure_drop: Option<InteriorPressureDrop>,
    pub solver_wall_ms: u64,
    pub connector_wall_ms: u64,
    pub solver_peak_memory_bytes: Option<u64>,
    pub observed_staging_peak_bytes: Option<u64>,
    pub verification_verdict: Verdict,
    pub standing: ResultStanding,
    pub verification_report: VerificationReport,
}

impl SolveResult {
    pub fn summary(&self, destination: Option<PathBuf>) -> SolveSummary {
        let Solution {
            provenance,
            progress,
            evidence,
            interior_pressure_drop,
            dataset,
            ..
        } = &self.solution;
        SolveSummary {
            status: "solved".into(),
            destination,
            solver: provenance.solver,
            version: provenance.version.clone(),
            image: provenance.image.clone(),
            points: dataset.points.len(),
            cells: dataset.cells.types.len(),
            progress_events: progress.len(),
            evidence: evidence.clone(),
            interior_pressure_drop: interior_pressure_drop.clone(),
            solver_wall_ms: provenance.solver_wall_ms,
            connector_wall_ms: provenance.connector_wall_ms,
            solver_peak_memory_bytes: provenance.container_peak_bytes,
            observed_staging_peak_bytes: provenance.staging_peak_bytes,
            verification_verdict: self.verification_report.verdict,
            standing: ResultStanding::of_report(&self.verification_report),
            verification_report: self.verification_report.clone(),
        }
    }

    pub fn publish(&self, destination: &Path, token: &CancellationToken) -> Result<(), SolveError> {
        #[derive(Serialize)]
        struct SolveArtifact<'a> {
            schema_version: u32,
            provenance: &'a Provenance,
            progress: &'a [Progress],
            log: &'a str,
            evidence: &'a Evidence,
            #[serde(skip_serializing_if = "Option::is_none")]
            interior_pressure_drop: Option<&'a InteriorPressureDrop>,
            dataset: &'a SolvedDataset,
            verification_verdict: Verdict,
            verification_report: &'a VerificationReport,
        }

        publish_artifact(
            &SolveArtifact {
                schema_version: self.solution.dataset.artifact_version(),
                provenance: &self.solution.provenance,
                progress: &self.solution.progress,
                log: &self.solution.log,
                evidence: &self.solution.evidence,
                interior_pressure_drop: self.solution.interior_pressure_drop.as_ref(),
                dataset: &self.solution.dataset,
                verification_verdict: self.verification_report.verdict,
                verification_report: &self.verification_report,
            },
            destination,
            token,
        )
    }
}
