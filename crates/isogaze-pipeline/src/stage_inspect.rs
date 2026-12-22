use crate::{
    DISK_BYTES, MeshJob, MeshResult, Pipeline, PipelineDocument, Solution, StageName, StageStore,
    pipeline::{
        case_signature_inputs, geometry_signature_inputs, mesh_signature_inputs,
        solve_signature_inputs, verify_signature_inputs,
    },
    stage_store::{StageRecord, StageSignature, tree_sha256},
};
use isogaze_core::graph::CancellationToken;
use isogaze_verify::{Verdict, VerificationReport};
use serde::Deserialize;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

const RECORD_VERSION: u32 = 1;
const RECORD_FILE: &str = "record.json";
const RECORD_BYTES: u64 = 64 * 1024;
const MAX_FAILURE_CHARS: usize = 512;

#[derive(Debug, Deserialize)]
struct StoredRecord {
    version: u32,
    stages: Vec<StageRecord>,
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
    pub stages: Vec<StageEntryStatus>,
}

pub fn inspect_stage_store(project_path: &Path) -> StageStoreSnapshot {
    inspect_stage_store_for_project(project_path, None)
}

pub fn inspect_stage_store_for_project(
    project_path: &Path,
    pipeline_doc: Option<&PipelineDocument>,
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

    let Ok(meta) = fs::symlink_metadata(&store_path) else {
        return StageStoreSnapshot {
            store_path,
            store_exists: false,
            store_valid: true,
            out_of_date: false,
            out_of_date_reason: None,
            currency_unknown_reason: None,
            store_error: None,
            stages,
        };
    };

    if !meta.is_dir() {
        return StageStoreSnapshot {
            store_path,
            store_exists: true,
            store_valid: false,
            out_of_date: true,
            out_of_date_reason: Some("Stage store path is not a directory".to_string()),
            currency_unknown_reason: None,
            store_error: Some("Stage store path exists but is not a directory".to_string()),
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
            return StageStoreSnapshot {
                store_path,
                store_exists: true,
                store_valid: false,
                out_of_date: true,
                out_of_date_reason: Some("Unsupported stage record version".to_string()),
                currency_unknown_reason: None,
                store_error: Some(format!(
                    "Unsupported stage record version {}",
                    record.version
                )),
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
                store_error: Some(msg),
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
        None => Err("Cannot decide currency: pipeline configuration not supplied".to_string()),
    };

    let mut upstream_broken = false;
    let mut out_of_date_reason: Option<String> = None;
    let mut currency_unknown_reason: Option<String> = pipeline_ctx.as_ref().err().cloned();
    let mut completed_records: Vec<StageRecord> = Vec::new();

    for entry in &mut stages {
        let Some(rec) = stored.stages.iter().find(|r| r.stage == entry.stage) else {
            continue;
        };
        entry.signature = Some(rec.signature.as_str().to_string());
        entry.artifact_sha256 = Some(rec.artifact_sha256.clone());

        if upstream_broken {
            entry.state = StageInspectionState::Damaged("Upstream stage invalidated".to_string());
            entry.failure_reason =
                Some("Upstream stage artifact is missing or damaged".to_string());
            continue;
        }

        let dir = store_path.join(entry.stage.directory_name());
        if !dir.is_dir() {
            upstream_broken = true;
            entry.state = StageInspectionState::MissingArtifact;
            entry.failure_reason = Some("Stage artifact directory is missing".to_string());
            continue;
        }

        match tree_sha256(&dir) {
            Ok(digest) if digest == rec.artifact_sha256 => {
                populate_stage_details(entry, &dir);
            }
            Ok(_) => {
                upstream_broken = true;
                let msg = "Artifact digest mismatch".to_string();
                entry.state = StageInspectionState::Damaged(msg.clone());
                entry.failure_reason = Some(msg);
                continue;
            }
            Err(err) => {
                upstream_broken = true;
                let msg = truncate_text(&format!("Artifact check failed: {err}"));
                entry.state = StageInspectionState::Damaged(msg.clone());
                entry.failure_reason = Some(msg);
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

    let out_of_date = out_of_date_reason.is_some()
        || currency_unknown_reason.is_some()
        || !stages.iter().all(|s| {
            matches!(
                s.state,
                StageInspectionState::Completed | StageInspectionState::NotRun
            )
        });

    StageStoreSnapshot {
        store_path,
        store_exists: true,
        store_valid: true,
        out_of_date,
        out_of_date_reason,
        currency_unknown_reason,
        store_error: None,
        stages,
    }
}

fn compute_expected_signature(
    stage: StageName,
    pipeline: &Pipeline,
    source_job: &MeshJob,
    store_path: &Path,
    completed: &[StageRecord],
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
            let mesh_dir = store_path.join(StageName::Mesh.directory_name());
            let prepared = pipeline.prepare_in(&mesh_dir, &token)?;
            let verify_dir = store_path.join(StageName::Verify.directory_name());
            let stored_override =
                read_bounded_json::<VerificationReport>(&verify_dir.join("report.json"))
                    .and_then(|r| r.mesh_quality_override);
            let admitted = prepared.admit_with(|_, _| Ok(stored_override))?;
            let inputs = verify_signature_inputs(pipeline.case(), &admitted)?;
            let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
            Ok(StageSignature::new(StageName::Verify, completed, &refs))
        }
    }
}

fn populate_stage_details(entry: &mut StageEntryStatus, dir: &Path) {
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
                && report.verdict == Verdict::Fail
            {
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
    s.chars()
        .map(|c| if c.is_control() && c != ' ' { ' ' } else { c })
        .take(MAX_FAILURE_CHARS)
        .collect()
}
