use crate::{
    MeshJob, MeshResult, OverrideStore, Pipeline, PipelineDocument, PreparedCase, ProjectEvidence,
    ProposalState, ProposalStore, Solution, SolveError, StageName, StageStore,
    pipeline::{
        REPORT, SOLUTION, case_signature_inputs, geometry_signature_inputs, solve_signature_inputs,
        verify_signature_inputs,
    },
    project_evidence::same_project,
    stage_store::{StageRecord, StageSignature, read_json, stored_stages, tree_sha256},
};
use isogaze_core::{graph::CancellationToken, journal::require_settled, project::PreviewProject};
use isogaze_verify::{ReportError, Verdict, VerificationReport};
use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultCurrency {
    Current,
    OutOfDate(String),
    Unknown(String),
    NoPipeline,
}

impl ResultCurrency {
    pub fn is_current(&self) -> bool {
        matches!(self, Self::Current)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageInspectionState {
    NotRun,
    Completed,
    OutOfDate(String),
    CurrencyUnknown(String),
    Damaged(String),
    MissingArtifact,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageEntryStatus {
    pub stage: StageName,
    pub code_revision: u32,
    pub state: StageInspectionState,
    pub signature: Option<String>,
    pub wall_ms: Option<u64>,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInspection {
    pub store_path: PathBuf,
    pub currency: ResultCurrency,
    pub stages: Vec<StageEntryStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedSolution {
    pub path: PathBuf,
    pub signature: String,
}

impl ProjectInspection {
    pub fn finished_solution(&self) -> Option<FinishedSolution> {
        let solve = self.stages.iter().find(|entry| {
            entry.stage == StageName::Solve && entry.state == StageInspectionState::Completed
        })?;
        Some(FinishedSolution {
            path: self
                .store_path
                .join(StageName::Solve.directory_name())
                .join(SOLUTION),
            signature: solve.signature.clone()?,
        })
    }
}

pub fn inspect_project(
    project_path: &Path,
    project: &PreviewProject,
    shown_report: Option<&VerificationReport>,
    overrides: Result<&OverrideStore, &str>,
) -> (ProjectInspection, ProjectEvidence) {
    let evidence = ProjectEvidence::collect(project_path, project, overrides.ok());
    let store_path = StageStore::path_for(project_path);
    let mut stages: Vec<_> = StageName::ALL
        .into_iter()
        .map(|stage| StageEntryStatus {
            stage,
            code_revision: stage.revision(),
            state: StageInspectionState::NotRun,
            signature: None,
            wall_ms: None,
            failure_reason: None,
        })
        .collect();
    let currency = match PipelineDocument::of_project(project) {
        Ok(None) => ResultCurrency::NoPipeline,
        Err(error) => ResultCurrency::Unknown(error.to_string()),
        Ok(Some(document)) => {
            let directory = project_path.parent().unwrap_or(Path::new("."));
            let expected = Expected::new(&document, directory, &store_path, overrides);
            let mut doubt = unsettled(project_path, project);
            inspect_stages(&store_path, expected, &mut stages, &mut doubt);
            doubt
                .or_else(|| report_doubt(&store_path, shown_report))
                .or_else(|| changed_since(&evidence, project_path, project))
                .unwrap_or(ResultCurrency::Current)
        }
    };
    (
        ProjectInspection {
            store_path,
            currency,
            stages,
        },
        evidence,
    )
}

fn changed_since(
    evidence: &ProjectEvidence,
    project_path: &Path,
    project: &PreviewProject,
) -> Option<ResultCurrency> {
    let doubt = match same_project(project_path, project) {
        Ok(true) => evidence.doubt()?,
        Ok(false) => "the project file changed while the results were checked".into(),
        Err(error) => format!("the project file cannot be read: {error}"),
    };
    Some(ResultCurrency::Unknown(doubt))
}

fn unsettled(project_path: &Path, project: &PreviewProject) -> Option<ResultCurrency> {
    if matches!(
        VerificationReport::read_solver_project(project),
        Err(ReportError::UnfinishedRun)
    ) {
        return Some(ResultCurrency::OutOfDate(
            "the last run did not finish".into(),
        ));
    }
    if let Err(error) = require_settled(project_path) {
        return Some(ResultCurrency::Unknown(error.to_string()));
    }
    match ProposalStore::new(project_path).and_then(|proposals| proposals.list()) {
        Ok(listed) => listed
            .proposals
            .iter()
            .find(|proposal| matches!(proposal.status, ProposalState::Approved { .. }))
            .map(|proposal| {
                ResultCurrency::OutOfDate(format!(
                    "proposal {} is approved and not applied yet",
                    proposal.id
                ))
            })
            .or_else(|| {
                listed
                    .unreadable
                    .first()
                    .map(|error| ResultCurrency::Unknown(error.to_string()))
            }),
        Err(error) => Some(ResultCurrency::Unknown(error.to_string())),
    }
}

fn inspect_stages(
    store_path: &Path,
    mut expected: Result<Expected, SolveError>,
    stages: &mut [StageEntryStatus],
    doubt: &mut Option<ResultCurrency>,
) {
    let records = stored_stages(store_path).unwrap_or_else(|error| {
        doubt.get_or_insert(ResultCurrency::Unknown(format!(
            "the stage record cannot be read: {error}"
        )));
        Vec::new()
    });
    for (index, entry) in stages.iter_mut().enumerate() {
        let name = entry.stage.directory_name();
        let Some(record) = records
            .get(index)
            .filter(|record| record.stage == entry.stage)
        else {
            doubt.get_or_insert(ResultCurrency::OutOfDate(format!(
                "the {name} stage has not finished"
            )));
            continue;
        };
        entry.signature = Some(record.signature.as_str().to_owned());
        let directory = store_path.join(name);
        let damage = match tree_sha256(&directory) {
            Ok(digest) if digest == record.artifact_sha256 => None,
            Ok(_) => Some(format!(
                "the stored {name} files changed since they were made"
            )),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                entry.state = StageInspectionState::MissingArtifact;
                doubt.get_or_insert(ResultCurrency::OutOfDate(format!(
                    "the stored {name} files are missing"
                )));
                continue;
            }
            Err(error) => Some(format!("the stored {name} files cannot be read: {error}")),
        };
        if let Some(damage) = damage {
            entry.state = StageInspectionState::Damaged(damage.clone());
            doubt.get_or_insert(ResultCurrency::OutOfDate(damage));
            continue;
        }
        describe(entry, &directory);
        if doubt.is_none() {
            *doubt = match expected.as_mut() {
                Ok(expected) => expected.doubt(record),
                Err(error) => Some(cannot_check(error)),
            };
        }
        entry.state = match doubt {
            None | Some(ResultCurrency::Current | ResultCurrency::NoPipeline) => {
                StageInspectionState::Completed
            }
            Some(ResultCurrency::OutOfDate(reason)) => {
                StageInspectionState::OutOfDate(reason.clone())
            }
            Some(ResultCurrency::Unknown(reason)) => {
                StageInspectionState::CurrencyUnknown(reason.clone())
            }
        };
    }
}

fn cannot_check(error: &SolveError) -> ResultCurrency {
    ResultCurrency::Unknown(format!("the inputs cannot be checked: {error}"))
}

fn report_doubt(
    store_path: &Path,
    shown_report: Option<&VerificationReport>,
) -> Option<ResultCurrency> {
    let verified = read_json::<VerificationReport>(
        &store_path
            .join(StageName::Verify.directory_name())
            .join(REPORT),
    )
    .and_then(|report| {
        report
            .validate_solver_report()
            .map_err(|error| SolveError::Failed(error.to_string()))?;
        Ok(report)
    });
    match (verified, shown_report) {
        (Ok(verified), Some(shown)) if verified == *shown => None,
        (Err(error), _) => Some(ResultCurrency::Unknown(format!(
            "the report of the verify stage cannot be read: {error}"
        ))),
        (Ok(_), None) => Some(ResultCurrency::OutOfDate(
            "the project file holds no report of the last run".into(),
        )),
        (Ok(_), Some(_)) => Some(ResultCurrency::OutOfDate(
            "the report in the project file is not the report of the last run".into(),
        )),
    }
}

struct Expected<'a> {
    pipeline: Pipeline,
    source: MeshJob,
    store_path: &'a Path,
    overrides: Result<&'a OverrideStore, &'a str>,
    completed: Vec<StageRecord>,
    prepared: Option<PreparedCase>,
}

impl<'a> Expected<'a> {
    fn new(
        document: &PipelineDocument,
        directory: &Path,
        store_path: &'a Path,
        overrides: Result<&'a OverrideStore, &'a str>,
    ) -> Result<Self, SolveError> {
        let pipeline = Pipeline::new(document, directory)?;
        Ok(Self {
            source: pipeline.mesh_job()?,
            pipeline,
            store_path,
            overrides,
            completed: Vec::new(),
            prepared: None,
        })
    }

    fn doubt(&mut self, record: &StageRecord) -> Option<ResultCurrency> {
        let name = record.stage.directory_name();
        match self.signature(record.stage) {
            Ok(signature) if signature == record.signature => {
                self.completed.push(record.clone());
                None
            }
            Ok(_) => Some(ResultCurrency::OutOfDate(format!(
                "the inputs of the {name} stage or Isogaze itself changed since the last run"
            ))),
            Err(error @ (SolveError::MeshQuality { .. } | SolveError::Regions(_))) => {
                Some(ResultCurrency::OutOfDate(error.to_string()))
            }
            Err(error) => Some(cannot_check(&error)),
        }
    }

    fn signature(&mut self, stage: StageName) -> Result<StageSignature, SolveError> {
        let inputs = match stage {
            StageName::Geometry => {
                let (_, name, content) = self.pipeline.geometry_source(self.source.clone())?;
                geometry_signature_inputs(&name, &content)
            }
            StageName::Mesh => {
                let (mut request, name, _) = self.pipeline.geometry_source(self.source.clone())?;
                request.geometry = name;
                let base = MeshJob::new(request, &self.directory(StageName::Geometry))?;
                let stored = crate::stage_store::stored_inputs(self.store_path);
                let size = stored
                    .as_ref()
                    .and_then(|record| record.trial_size_bits)
                    .map(f64::from_bits);
                let place = stored.and_then(|record| record.refined_at);
                self.pipeline.trial_mesh(base, size, place)?.1
            }
            StageName::Case => {
                let prepared = self.pipeline.prepare_in(
                    &self.directory(StageName::Mesh),
                    &CancellationToken::default(),
                )?;
                let prepared = self.prepared.insert(prepared);
                case_signature_inputs(
                    &prepared.document().solver_settings()?,
                    prepared.mesh_sha256().unwrap_or_default(),
                )?
            }
            StageName::Solve => solve_signature_inputs(
                self.pipeline.case().solver(),
                self.completed
                    .iter()
                    .find(|record| record.stage == StageName::Case)
                    .map_or("", |record| &record.artifact_sha256),
                self.pipeline.engine_sha256(),
            ),
            StageName::Verify => {
                let overrides = self
                    .overrides
                    .map_err(|reason| SolveError::Failed(reason.into()))?;
                let prepared = self
                    .prepared
                    .take()
                    .ok_or_else(|| SolveError::Failed("the case was not prepared".into()))?;
                let admitted =
                    prepared.admit_with(|mesh, failures| overrides.find(mesh, failures))?;
                verify_signature_inputs(self.pipeline.case(), &admitted)?
            }
        };
        let inputs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
        Ok(StageSignature::new(stage, &self.completed, &inputs))
    }

    fn directory(&self, stage: StageName) -> PathBuf {
        self.store_path.join(stage.directory_name())
    }
}

fn describe(entry: &mut StageEntryStatus, directory: &Path) {
    match entry.stage {
        StageName::Mesh => {
            entry.wall_ms = read_json::<MeshResult>(&directory.join("mesh.json"))
                .ok()
                .map(|mesh| mesh.provenance.mesher_wall_ms);
        }
        StageName::Solve => {
            entry.wall_ms = read_json::<Solution>(&directory.join(SOLUTION))
                .ok()
                .map(|solution| solution.provenance.solver_wall_ms);
        }
        StageName::Verify => {
            let failed: Vec<_> = read_json::<VerificationReport>(&directory.join(REPORT))
                .map(|report| report.checks)
                .unwrap_or_default()
                .into_iter()
                .filter(|check| check.outcome.verdict == Verdict::Fail)
                .map(|check| format!("{}: {}", check.id, check.outcome.reason))
                .collect();
            entry.failure_reason = (!failed.is_empty()).then(|| failed.join("; "));
        }
        StageName::Geometry | StageName::Case => {}
    }
}
