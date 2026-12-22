use crate::{
    DISK_BYTES, MeshJob, MeshResult, OverrideStore, Pipeline, PipelineDocument, ProposalState,
    ProposalStore, Solution, StageName, StageStore,
    pipeline::{
        case_signature_inputs, geometry_signature_inputs, mesh_signature_inputs,
        solve_signature_inputs, verify_signature_inputs,
    },
    stage_store::{StageRecord, StageSignature, tree_sha256},
};
use isogaze_core::{graph::CancellationToken, project::PreviewProject};
use isogaze_verify::{Verdict, VerificationReport};
use serde::Deserialize;
use std::{
    env,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const RECORD_VERSION: u32 = 1;
const RECORD_FILE: &str = "record.json";
const RECORD_BYTES: u64 = 64 * 1024;
const MAX_FAILURE_CHARS: usize = 512;
const PIPELINE_EXTENSION: &str = "pipeline";
const SCOPE_EXTENSION: &str = "agent_scope";
const STATE_VARIABLE: &str = "ISOGAZE_STATE_DIR";

#[derive(Debug, Deserialize)]
struct StoredRecord {
    version: u32,
    stages: Vec<StageRecord>,
}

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

    pub fn non_current_reason(&self) -> Option<&str> {
        match self {
            Self::Current | Self::NoPipeline => None,
            Self::OutOfDate(r) | Self::Unknown(r) => Some(r.as_str()),
        }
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

impl StageInspectionState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::NotRun => "Not Run",
            Self::Completed => "Completed",
            Self::OutOfDate(_) => "Out of Date",
            Self::CurrencyUnknown(_) => "Currency Unknown",
            Self::Damaged(_) => "Damaged",
            Self::MissingArtifact => "Missing Artifact",
        }
    }

    pub fn is_current(&self) -> bool {
        matches!(self, Self::Completed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageEntryStatus {
    pub stage: StageName,
    pub code_revision: u32,
    pub state: StageInspectionState,
    pub signature: Option<String>,
    pub artifact_sha256: Option<String>,
    pub wall_ms: Option<u64>,
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageStoreSnapshot {
    pub store_path: PathBuf,
    pub store_exists: bool,
    pub store_valid: bool,
    pub out_of_date: bool,
    pub out_of_date_reason: Option<String>,
    pub currency_unknown_reason: Option<String>,
    pub store_error: Option<String>,
    pub currency: ResultCurrency,
    pub stages: Vec<StageEntryStatus>,
}

pub fn inspect_stage_store(project_path: &Path) -> StageStoreSnapshot {
    inspect_stage_store_for_project(project_path, None)
}

pub fn inspect_stage_store_for_project(
    project_path: &Path,
    pipeline_doc: Option<&PipelineDocument>,
) -> StageStoreSnapshot {
    inspect_inner(project_path, pipeline_doc, None, None, false)
}

pub fn inspect_project_currency(
    project_path: &Path,
    project: &PreviewProject,
    project_report: Option<&VerificationReport>,
    unfinished_run: bool,
) -> StageStoreSnapshot {
    let pipeline_json = project.extensions.get(PIPELINE_EXTENSION);
    let pipeline_doc = pipeline_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<PipelineDocument>(s).ok());
    let pipeline_parse_error = match pipeline_json {
        Some(raw) => serde_json::from_str::<PipelineDocument>(&raw)
            .err()
            .map(|e| truncate_text(&format!("Invalid pipeline entry: {e}"))),
        None => None,
    };
    let mut snap = inspect_inner(
        project_path,
        pipeline_doc.as_ref(),
        Some(project),
        project_report,
        unfinished_run,
    );
    if let Some(err) = pipeline_parse_error {
        snap.currency_unknown_reason = Some(err.clone());
        snap.currency = ResultCurrency::Unknown(err);
        snap.out_of_date = true;
    }
    snap
}

fn inspect_inner(
    project_path: &Path,
    pipeline_doc: Option<&PipelineDocument>,
    project: Option<&PreviewProject>,
    project_report: Option<&VerificationReport>,
    unfinished_run: bool,
) -> StageStoreSnapshot {
    let store_path = StageStore::path_for(project_path);
    let mut stages: Vec<StageEntryStatus> = StageName::ALL
        .into_iter()
        .map(|stage| StageEntryStatus {
            stage,
            code_revision: stage.revision(),
            state: StageInspectionState::NotRun,
            signature: None,
            artifact_sha256: None,
            wall_ms: None,
            failure_reason: None,
        })
        .collect();

    if project.is_some() && pipeline_doc.is_none() && fs::symlink_metadata(&store_path).is_err() {
        return StageStoreSnapshot {
            store_path,
            store_exists: false,
            store_valid: true,
            out_of_date: false,
            out_of_date_reason: None,
            currency_unknown_reason: None,
            store_error: None,
            currency: ResultCurrency::NoPipeline,
            stages,
        };
    }

    let Ok(meta) = fs::symlink_metadata(&store_path) else {
        let reason = "Pipeline has not been run yet (no stage store)".to_string();
        return StageStoreSnapshot {
            store_path,
            store_exists: false,
            store_valid: true,
            out_of_date: true,
            out_of_date_reason: Some(reason.clone()),
            currency_unknown_reason: None,
            store_error: None,
            currency: ResultCurrency::OutOfDate(reason),
            stages,
        };
    };

    if !meta.is_dir() {
        let reason = "Stage store path exists but is not a directory".to_string();
        return StageStoreSnapshot {
            store_path,
            store_exists: true,
            store_valid: false,
            out_of_date: true,
            out_of_date_reason: Some(reason.clone()),
            currency_unknown_reason: None,
            store_error: Some(reason.clone()),
            currency: ResultCurrency::OutOfDate(reason),
            stages,
        };
    }

    let record_path = store_path.join(RECORD_FILE);
    let mut bytes = Vec::new();
    let stored: StoredRecord = match File::open(&record_path)
        .and_then(|file| file.take(RECORD_BYTES).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())
        .and_then(|_| serde_json::from_slice::<StoredRecord>(&bytes).map_err(|e| e.to_string()))
    {
        Ok(record) if record.version == RECORD_VERSION => record,
        Ok(record) => {
            let reason = format!("Unsupported stage record version {}", record.version);
            return StageStoreSnapshot {
                store_path,
                store_exists: true,
                store_valid: false,
                out_of_date: true,
                out_of_date_reason: Some(reason.clone()),
                currency_unknown_reason: None,
                store_error: Some(reason.clone()),
                currency: ResultCurrency::OutOfDate(reason),
                stages,
            };
        }
        Err(err) => {
            let msg = truncate_text(&format!("Unable to read stage record: {err}"));
            return StageStoreSnapshot {
                store_path,
                store_exists: true,
                store_valid: false,
                out_of_date: true,
                out_of_date_reason: Some(msg.clone()),
                currency_unknown_reason: None,
                store_error: Some(msg.clone()),
                currency: ResultCurrency::OutOfDate(msg),
                stages,
            };
        }
    };

    let project_dir = project_path.parent().unwrap_or(Path::new("."));
    let pipeline_ctx = match pipeline_doc {
        Some(doc) => match Pipeline::new(doc, project_dir).and_then(|p| {
            let mj = p.mesh_job()?;
            Ok((p, mj))
        }) {
            Ok((p, mj)) => Ok((p, mj)),
            Err(err) => Err(truncate_text(&format!("Cannot decide currency: {err}"))),
        },
        None => Err("Cannot decide currency: project has no pipeline configuration".to_string()),
    };

    let override_store = build_override_store(project_dir, project);

    let mut upstream_broken = false;
    let mut out_of_date_reason: Option<String> = if unfinished_run {
        Some("Last pipeline run did not finish".to_string())
    } else {
        None
    };
    let mut currency_unknown_reason: Option<String> = pipeline_ctx.as_ref().err().cloned();
    let mut completed_records: Vec<StageRecord> = Vec::new();
    let mut verify_stage_report: Option<VerificationReport> = None;

    for (idx, entry) in stages.iter_mut().enumerate() {
        let rec_opt = stored.stages.get(idx).filter(|r| r.stage == entry.stage);
        let Some(rec) = rec_opt else {
            upstream_broken = true;
            if out_of_date_reason.is_none() {
                out_of_date_reason = Some(format!(
                    "Stage {} has not completed",
                    entry.stage.directory_name()
                ));
            }
            continue;
        };

        entry.signature = Some(rec.signature.as_str().to_string());
        entry.artifact_sha256 = Some(rec.artifact_sha256.clone());

        if upstream_broken {
            let msg = "Upstream stage artifact is missing or damaged".to_string();
            entry.state = StageInspectionState::Damaged(msg.clone());
            entry.failure_reason = Some(msg);
            continue;
        }

        let dir = store_path.join(entry.stage.directory_name());
        if !dir.is_dir() {
            upstream_broken = true;
            entry.state = StageInspectionState::MissingArtifact;
            let msg = format!(
                "Stage {} artifact directory is missing",
                entry.stage.directory_name()
            );
            entry.failure_reason = Some(msg.clone());
            if out_of_date_reason.is_none() {
                out_of_date_reason = Some(msg);
            }
            continue;
        }

        match tree_sha256(&dir) {
            Ok(digest) if digest == rec.artifact_sha256 => {
                populate_stage_details(entry, &dir, &mut verify_stage_report);
            }
            Ok(_) => {
                upstream_broken = true;
                let msg = format!(
                    "Stage {} artifact digest mismatch",
                    entry.stage.directory_name()
                );
                entry.state = StageInspectionState::Damaged(msg.clone());
                entry.failure_reason = Some(msg.clone());
                if out_of_date_reason.is_none() {
                    out_of_date_reason = Some(msg);
                }
                continue;
            }
            Err(err) => {
                upstream_broken = true;
                let msg = truncate_text(&format!(
                    "Stage {} artifact check failed: {err}",
                    entry.stage.directory_name()
                ));
                entry.state = StageInspectionState::Damaged(msg.clone());
                entry.failure_reason = Some(msg.clone());
                if out_of_date_reason.is_none() {
                    out_of_date_reason = Some(msg);
                }
                continue;
            }
        }

        if let Some(reason) = &out_of_date_reason {
            entry.state = StageInspectionState::OutOfDate(reason.clone());
            continue;
        }

        if let Some(reason) = &currency_unknown_reason {
            entry.state = StageInspectionState::CurrencyUnknown(reason.clone());
            continue;
        }

        let Ok((pipeline, source_job)) = &pipeline_ctx else {
            continue;
        };

        match compute_expected_signature(
            entry.stage,
            pipeline,
            source_job,
            &store_path,
            &completed_records,
            override_store.as_ref(),
        ) {
            Ok(expected_sig) => {
                if expected_sig == rec.signature {
                    entry.state = StageInspectionState::Completed;
                    completed_records.push(rec.clone());
                } else {
                    let reason = format!(
                        "{} inputs or stage code changed since last run",
                        entry.stage.directory_name()
                    );
                    out_of_date_reason = Some(reason.clone());
                    entry.state = StageInspectionState::OutOfDate(reason);
                }
            }
            Err(err) => {
                let reason = truncate_text(&format!("Cannot decide currency: {err}"));
                currency_unknown_reason = Some(reason.clone());
                entry.state = StageInspectionState::CurrencyUnknown(reason);
            }
        }
    }

    if out_of_date_reason.is_none() && currency_unknown_reason.is_none() {
        match ProposalStore::new(project_path).and_then(|s| s.list()) {
            Ok(list) => {
                if let Some(approved) = list
                    .proposals
                    .iter()
                    .find(|p| matches!(p.status, ProposalState::Approved { .. }))
                {
                    out_of_date_reason = Some(format!(
                        "Proposal {} is approved and waiting to be applied",
                        approved.id
                    ));
                }
            }
            Err(err) => {
                currency_unknown_reason =
                    Some(truncate_text(&format!("Cannot check proposals: {err}")));
            }
        }
    }

    if out_of_date_reason.is_none()
        && currency_unknown_reason.is_none()
        && project.is_some()
        && verify_stage_report.as_ref() != project_report
    {
        out_of_date_reason =
            Some("Stored project report does not match the verify stage report".to_string());
    }

    let currency = if let Some(reason) = &out_of_date_reason {
        ResultCurrency::OutOfDate(reason.clone())
    } else if let Some(reason) = &currency_unknown_reason {
        ResultCurrency::Unknown(reason.clone())
    } else if stages
        .iter()
        .all(|s| matches!(s.state, StageInspectionState::Completed))
    {
        ResultCurrency::Current
    } else {
        let reason = "Not all pipeline stages have completed".to_string();
        out_of_date_reason = Some(reason.clone());
        ResultCurrency::OutOfDate(reason)
    };

    let out_of_date = !currency.is_current();

    StageStoreSnapshot {
        store_path,
        store_exists: true,
        store_valid: true,
        out_of_date,
        out_of_date_reason,
        currency_unknown_reason,
        store_error: None,
        currency,
        stages,
    }
}

fn build_override_store(
    project_dir: &Path,
    project: Option<&PreviewProject>,
) -> Result<OverrideStore, String> {
    let state_dir = env::var_os(STATE_VARIABLE)
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".isogaze")))
        .filter(|path| path.is_absolute())
        .ok_or_else(|| format!("set {STATE_VARIABLE} or HOME to an absolute directory"))?;
    let agent_writable = project
        .and_then(|p| p.extensions.get(SCOPE_EXTENSION))
        .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
        .and_then(|v| v.get("writable_roots").and_then(|r| r.as_array()).cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(|s| project_dir.join(s)))
        .collect();
    Ok(OverrideStore::new(
        state_dir.join("mesh-overrides"),
        agent_writable,
    ))
}

fn compute_expected_signature(
    stage: StageName,
    pipeline: &Pipeline,
    source_job: &MeshJob,
    store_path: &Path,
    completed: &[StageRecord],
    override_store: Result<&OverrideStore, &String>,
) -> Result<StageSignature, crate::SolveError> {
    let token = CancellationToken::default();
    match stage {
        StageName::Geometry => {
            let (_, name, content) = pipeline.geometry_source(source_job.clone())?;
            let inputs = geometry_signature_inputs(&name, &content);
            let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
            Ok(StageSignature::new(StageName::Geometry, completed, &refs))
        }
        StageName::Mesh => {
            let (mut request, name, _) = pipeline.geometry_source(source_job.clone())?;
            request.geometry = name;
            let geo_dir = store_path.join(StageName::Geometry.directory_name());
            let job = MeshJob::new(request, &geo_dir)?;
            let inputs = mesh_signature_inputs(&job)?;
            let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
            Ok(StageSignature::new(StageName::Mesh, completed, &refs))
        }
        StageName::Case => {
            let mesh_dir = store_path.join(StageName::Mesh.directory_name());
            let prepared = pipeline.prepare_in(&mesh_dir, &token)?;
            let settings = prepared.document().solver_settings()?;
            let inputs =
                case_signature_inputs(&settings, prepared.mesh_sha256().unwrap_or_default())?;
            let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
            Ok(StageSignature::new(StageName::Case, completed, &refs))
        }
        StageName::Solve => {
            let case_artifact = completed
                .iter()
                .find(|r| r.stage == StageName::Case)
                .map_or("", |r| r.artifact_sha256.as_str());
            let inputs = solve_signature_inputs(pipeline.case().solver(), case_artifact);
            let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
            Ok(StageSignature::new(StageName::Solve, completed, &refs))
        }
        StageName::Verify => {
            let overrides = override_store.map_err(|e| crate::SolveError::Failed(e.clone()))?;
            let mesh_dir = store_path.join(StageName::Mesh.directory_name());
            let prepared = pipeline.prepare_in(&mesh_dir, &token)?;
            let admitted = prepared.admit_with(|mesh, failures| overrides.find(mesh, failures))?;
            let inputs = verify_signature_inputs(pipeline.case(), &admitted)?;
            let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
            Ok(StageSignature::new(StageName::Verify, completed, &refs))
        }
    }
}

fn populate_stage_details(
    entry: &mut StageEntryStatus,
    dir: &Path,
    verify_report_out: &mut Option<VerificationReport>,
) {
    match entry.stage {
        StageName::Mesh => {
            if let Some(mesh) = read_bounded_json::<MeshResult>(&dir.join("mesh.json")) {
                entry.wall_ms = Some(mesh.provenance.mesher_wall_ms);
            }
        }
        StageName::Solve => {
            if let Some(solution) = read_bounded_json::<Solution>(&dir.join("solution.json")) {
                entry.wall_ms = Some(solution.provenance.solver_wall_ms);
                if solution.provenance.exit_code != 0 {
                    entry.failure_reason = Some(format!(
                        "Solver exited with code {}",
                        solution.provenance.exit_code
                    ));
                }
            }
        }
        StageName::Verify => {
            if let Some(report) = read_bounded_json::<VerificationReport>(&dir.join("report.json"))
            {
                if report.verdict == Verdict::Fail {
                    let failed: Vec<String> = report
                        .checks
                        .iter()
                        .filter(|c| c.outcome.verdict == Verdict::Fail)
                        .map(|c| format!("{}: {}", c.id, c.outcome.reason))
                        .collect();
                    if !failed.is_empty() {
                        entry.failure_reason = Some(truncate_text(&failed.join("; ")));
                    }
                }
                *verify_report_out = Some(report);
            }
        }
        StageName::Geometry | StageName::Case => {}
    }
}

fn read_bounded_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(DISK_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn truncate_text(s: &str) -> String {
    let total = s.chars().count();
    let mut out: String = s
        .chars()
        .take(MAX_FAILURE_CHARS)
        .map(|c| if c.is_control() && c != ' ' { ' ' } else { c })
        .collect();
    if total > MAX_FAILURE_CHARS {
        out.push_str(&format!(
            "... [truncated: showing {MAX_FAILURE_CHARS} of {total} chars]"
        ));
    }
    out
}
