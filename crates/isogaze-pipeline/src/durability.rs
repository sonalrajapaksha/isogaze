use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use isogaze_core::journal::{
    JournalError, RecoveryResult, append_relink, checkpoint_atomic, journal_path_for,
    recover_journal, settle_pending_edit,
};
use isogaze_core::project::{
    PreviewProject, ProjectError, portable_relative_source_path, sha256_file,
};
use isogaze_core::project_lock::{ProjectLock, ProjectLockError, resolve_project_path};
use isogaze_core::relink::{
    RelinkDecision, RelinkError, find_relink_candidates, relink_preview_source,
};
use isogaze_core::safe_open::{
    InputResolution, SafeOpenError, SafeOpenOptions, SafeOpenReport, safe_open,
};
use isogaze_core::sidecar::{was_replaced, write_atomic};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::docker::RecoveredStaging;
use crate::proposal::{
    DecidedProposal, DesignDocument, ProposalError, ProposalId, ProposalState, ProposalStore,
};
use crate::stage_store::stored_inputs;
use crate::{
    CaseDocument, Docker, MeshRequest, PipelineDocument, SolveError, StageName, StageStore,
};

const PIPELINE_EXTENSION: &str = "pipeline";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipelineInputKind {
    Source,
    MeshRequest,
    CaseDocument,
    Geometry,
}

impl PipelineInputKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::MeshRequest => "mesh",
            Self::CaseDocument => "case",
            Self::Geometry => "geometry",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "source" => Some(Self::Source),
            "mesh" | "mesh_request" => Some(Self::MeshRequest),
            "case" | "case_document" => Some(Self::CaseDocument),
            "geometry" => Some(Self::Geometry),
            _ => None,
        }
    }

    pub fn affected_stages(self) -> &'static [StageName] {
        match self {
            Self::Source => &[],
            Self::Geometry => &[
                StageName::Geometry,
                StageName::Mesh,
                StageName::Case,
                StageName::Solve,
                StageName::Verify,
            ],
            Self::MeshRequest => &[
                StageName::Mesh,
                StageName::Case,
                StageName::Solve,
                StageName::Verify,
            ],
            Self::CaseDocument => &[StageName::Case, StageName::Solve, StageName::Verify],
        }
    }

    fn invalidation_start(self) -> Option<StageName> {
        self.affected_stages().first().copied()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PipelineSafeOpenReport {
    pub core: SafeOpenReport,
    pub pipeline_present: bool,
    pub mesh_request: Option<InputResolution>,
    pub case_document: Option<InputResolution>,
    pub geometry: Option<InputResolution>,
    pub intact_stages: Vec<StageName>,
    pub abandoned_containers: Vec<String>,
    pub interrupted_approvals: Vec<ProposalId>,
    pub usable_parts: Vec<String>,
    pub blocked_parts: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PipelineRelinkOutcome {
    pub input: PipelineInputKind,
    pub previous_path: String,
    pub new_path: String,
    pub expected_sha256: Option<String>,
    pub observed_sha256: String,
    pub content_changed: bool,
    pub invalidated_stages: Vec<StageName>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct PipelineRecoveryReport {
    pub journal: RecoveryResult,
    pub finished_approvals: Vec<DecidedProposal>,
    pub stage_store_recovered: bool,
    pub intact_stages: Vec<StageName>,
    pub recovered_containers: Vec<RecoveredStaging>,
    pub failures: Vec<PipelineDurabilityError>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Error)]
pub enum PipelineDurabilityError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("safe-open failed: {0}")]
    SafeOpen(#[from] SafeOpenError),
    #[error("project error: {0}")]
    Project(#[from] ProjectError),
    #[error("project lock error: {0}")]
    Lock(#[from] ProjectLockError),
    #[error("journal error: {0}")]
    Journal(#[from] JournalError),
    #[error("relink error: {0}")]
    Relink(#[from] RelinkError),
    #[error("pipeline error: {0}")]
    Solve(#[from] SolveError),
    #[error("proposal error: {0}")]
    Proposal(#[from] ProposalError),
    #[error("project has no pipeline entry")]
    MissingPipeline,
    #[error("invalid pipeline descriptor: {0}")]
    InvalidPipeline(String),
    #[error("candidate path {path} is not a valid file under {root}")]
    InvalidCandidatePath { path: PathBuf, root: PathBuf },
    #[error(
        "candidate {path} {} (observed {observed}); explicit decision required, affecting {affected_stages:?}",
        expected.as_ref().map_or_else(
            || format!("cannot be compared with the previous {input:?}, because that file cannot be read and the project has no proven SHA-256 of it"),
            |expected| format!("content differs for {input:?} (expected {expected})"),
        )
    )]
    ContentChangedRequiresDecision {
        input: PipelineInputKind,
        path: PathBuf,
        expected: Option<String>,
        observed: String,
        affected_stages: Vec<StageName>,
    },
    #[error("{difference}. Explicit decision required, affecting {affected_stages:?}")]
    GeometryChangedRequiresDecision {
        difference: String,
        affected_stages: Vec<StageName>,
    },
    #[error("{source}. {}", finished.join(". "))]
    AfterFinishedApproval {
        finished: Vec<String>,
        #[source]
        source: Box<Self>,
    },
}

pub fn safe_open_pipeline_project(
    project_path: impl AsRef<Path>,
    options: &SafeOpenOptions,
) -> Result<PipelineSafeOpenReport, PipelineDurabilityError> {
    let core = safe_open(project_path, options)?;
    let project_path = core.project_path.clone();
    let project_path = project_path.as_path();
    let mut usable_parts = core.usable_parts.clone();
    let mut blocked_parts = core.blocked_parts.clone();
    let mut warnings = core.warnings.clone();

    let store_path = StageStore::path_for(project_path);
    let intact_stages = if store_path.is_dir() {
        StageStore::inspect_intact(&store_path)
    } else {
        Vec::new()
    };
    let abandoned_containers = if store_path.is_dir() {
        StageStore::inspect_abandoned_containers(&store_path)
    } else {
        Vec::new()
    };
    if !abandoned_containers.is_empty() {
        warnings.push(format!(
            "found {} abandoned container staging directory(ies) from an interrupted run",
            abandoned_containers.len()
        ));
    } else if let Some(description) = StageStore::describe_active_run(&store_path) {
        warnings.push(description);
    }
    let mut interrupted_approvals = Vec::new();
    let stored = ProposalStore::new(project_path)
        .and_then(|proposals| proposals.list().map(|listed| (proposals, listed)));
    match stored {
        Ok((proposals, listed)) => {
            warnings.extend(listed.unreadable.iter().map(ToString::to_string));
            for proposal in listed.proposals {
                if matches!(proposal.status, ProposalState::Approved { .. }) {
                    let next = if proposals.conflict(&proposal.id).is_ok() {
                        "An input was edited meanwhile, so an engineer must choose with `isogaze proposal resolve`"
                    } else {
                        "`isogaze project recover` finishes it"
                    };
                    warnings.push(format!(
                        "the approval of proposal {} was interrupted, so its files can hold old and new content. {next}",
                        proposal.id
                    ));
                    interrupted_approvals.push(proposal.id);
                }
            }
        }
        Err(error) => warnings.push(format!("the proposals are unreadable: {error}")),
    }
    if !intact_stages.is_empty() {
        usable_parts.push("cached_stages".to_string());
    }

    let Some(pipeline_json) = core.project.extensions.get(PIPELINE_EXTENSION) else {
        return Ok(PipelineSafeOpenReport {
            core,
            pipeline_present: false,
            mesh_request: None,
            case_document: None,
            geometry: None,
            intact_stages,
            abandoned_containers,
            interrupted_approvals,
            usable_parts,
            blocked_parts,
            warnings,
        });
    };

    let document: PipelineDocument = match serde_json::from_str(&pipeline_json) {
        Ok(doc) => doc,
        Err(err) => {
            warnings.push(format!("pipeline descriptor is invalid: {err}"));
            blocked_parts.push("pipeline".to_string());
            return Ok(PipelineSafeOpenReport {
                core,
                pipeline_present: true,
                mesh_request: Some(InputResolution::Invalid {
                    reason: err.to_string(),
                }),
                case_document: Some(InputResolution::Invalid {
                    reason: err.to_string(),
                }),
                geometry: None,
                intact_stages,
                abandoned_containers,
                interrupted_approvals,
                usable_parts,
                blocked_parts,
                warnings,
            });
        }
    };

    if document.version != 1 {
        let reason = format!("unsupported pipeline version {}", document.version);
        warnings.push(reason.clone());
        blocked_parts.push("pipeline".to_string());
        return Ok(PipelineSafeOpenReport {
            core,
            pipeline_present: true,
            mesh_request: Some(InputResolution::Invalid {
                reason: reason.clone(),
            }),
            case_document: Some(InputResolution::Invalid { reason }),
            geometry: None,
            intact_stages,
            abandoned_containers,
            interrupted_approvals,
            usable_parts,
            blocked_parts,
            warnings,
        });
    }

    usable_parts.push("pipeline_descriptor".to_string());
    let project_dir = project_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let mesh_rel = document.mesh.to_string_lossy().into_owned();
    let mesh_expected = project_dir.join(&document.mesh);
    let mut parsed_mesh: Option<MeshRequest> = None;
    let mesh_request = if mesh_expected.is_file() {
        match fs::read(&mesh_expected)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<MeshRequest>(&bytes).ok())
        {
            Some(req) => {
                parsed_mesh = Some(req);
                match sha256_file(&mesh_expected) {
                    Ok(sha) => InputResolution::Resolved {
                        path: mesh_expected.clone(),
                        sha256: sha,
                    },
                    Err(err) => InputResolution::Invalid {
                        reason: err.to_string(),
                    },
                }
            }
            None => InputResolution::Invalid {
                reason: "mesh request file failed schema validation".to_string(),
            },
        }
    } else {
        let candidates = find_relink_candidates(
            project_path,
            &mesh_rel,
            accepted_input_sha256(project_path, &store_path, DesignDocument::Mesh).as_deref(),
            &options.search_roots,
        )?;
        warnings.push(format!(
            "pipeline mesh request {} is missing ({} candidate(s))",
            mesh_rel,
            candidates.len()
        ));
        InputResolution::Missing {
            expected_path: mesh_expected.clone(),
            candidates,
        }
    };

    let case_rel = document.case.to_string_lossy().into_owned();
    let case_expected = project_dir.join(&document.case);
    let case_document = if case_expected.is_file() {
        match CaseDocument::read(&case_expected) {
            Ok(_) => match sha256_file(&case_expected) {
                Ok(sha) => InputResolution::Resolved {
                    path: case_expected.clone(),
                    sha256: sha,
                },
                Err(err) => InputResolution::Invalid {
                    reason: err.to_string(),
                },
            },
            Err(err) => InputResolution::Invalid {
                reason: err.to_string(),
            },
        }
    } else {
        let candidates = find_relink_candidates(
            project_path,
            &case_rel,
            accepted_input_sha256(project_path, &store_path, DesignDocument::Case).as_deref(),
            &options.search_roots,
        )?;
        warnings.push(format!(
            "pipeline case document {} is missing ({} candidate(s))",
            case_rel,
            candidates.len()
        ));
        InputResolution::Missing {
            expected_path: case_expected.clone(),
            candidates,
        }
    };

    let geometry = if let Some(req) = &parsed_mesh {
        let mesh_dir = mesh_expected
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(project_dir);
        let geom_rel = req.geometry.to_string_lossy().into_owned();
        let geom_expected = mesh_dir.join(&req.geometry);
        let stored_geom_sha = accepted_geometry_sha256(project_path, &store_path, &req.geometry);
        if geom_expected.is_file() {
            match sha256_file(&geom_expected) {
                Ok(observed) => {
                    if let Some(expected) = stored_geom_sha
                        && expected != observed
                    {
                        warnings.push("pipeline geometry content differs from cached stage".into());
                        Some(InputResolution::Changed {
                            path: geom_expected,
                            expected_sha256: expected,
                            observed_sha256: observed,
                        })
                    } else {
                        Some(InputResolution::Resolved {
                            path: geom_expected,
                            sha256: observed,
                        })
                    }
                }
                Err(err) => Some(InputResolution::Invalid {
                    reason: err.to_string(),
                }),
            }
        } else {
            let candidates = find_relink_candidates(
                project_path,
                &geom_rel,
                stored_geom_sha.as_deref(),
                &options.search_roots,
            )?;
            warnings.push(format!(
                "pipeline geometry {} is missing ({} candidate(s))",
                geom_rel,
                candidates.len()
            ));
            Some(InputResolution::Missing {
                expected_path: geom_expected,
                candidates,
            })
        }
    } else {
        None
    };

    match &mesh_request {
        InputResolution::Resolved { .. } => usable_parts.push("pipeline_mesh_request".to_string()),
        _ => blocked_parts.push("pipeline_mesh_request".to_string()),
    }
    match &case_document {
        InputResolution::Resolved { .. } => usable_parts.push("pipeline_case_document".to_string()),
        _ => blocked_parts.push("pipeline_case_document".to_string()),
    }
    match &geometry {
        Some(InputResolution::Resolved { .. }) => {
            usable_parts.push("pipeline_geometry".to_string())
        }
        Some(InputResolution::Changed { .. }) => {
            usable_parts.push("pipeline_geometry_requires_decision".to_string());
        }
        Some(_) => blocked_parts.push("pipeline_geometry".to_string()),
        None => blocked_parts.push("pipeline_geometry".to_string()),
    }

    Ok(PipelineSafeOpenReport {
        core,
        pipeline_present: true,
        mesh_request: Some(mesh_request),
        case_document: Some(case_document),
        geometry,
        intact_stages,
        abandoned_containers,
        interrupted_approvals,
        usable_parts,
        blocked_parts,
        warnings,
    })
}

pub fn relink_pipeline_input(
    project_path: impl AsRef<Path>,
    input: PipelineInputKind,
    candidate_path: impl AsRef<Path>,
    decision: RelinkDecision,
) -> Result<PipelineRelinkOutcome, PipelineDurabilityError> {
    let project_path = project_path.as_ref();
    let candidate_path = candidate_path.as_ref();
    require_project(project_path)?;
    let lock = ProjectLock::try_acquire(project_path)?;
    let project_path = lock.project_path();

    if !candidate_path.is_file() {
        return Err(PipelineDurabilityError::Relink(
            RelinkError::MissingCandidate {
                path: candidate_path.to_path_buf(),
            },
        ));
    }

    settle_pending_edit(project_path)?;
    let finished: Vec<String> = finish_interrupted_approvals(project_path)?
        .into_iter()
        .flat_map(DecidedProposal::finished_messages)
        .collect();
    match relink_settled_input(project_path, input, candidate_path, decision) {
        Ok(outcome) => Ok(PipelineRelinkOutcome {
            warnings: finished.into_iter().chain(outcome.warnings).collect(),
            ..outcome
        }),
        Err(error) if finished.is_empty() => Err(error),
        Err(error) => Err(PipelineDurabilityError::AfterFinishedApproval {
            finished,
            source: Box::new(error),
        }),
    }
}

fn relink_settled_input(
    project_path: &Path,
    input: PipelineInputKind,
    candidate_path: &Path,
    decision: RelinkDecision,
) -> Result<PipelineRelinkOutcome, PipelineDurabilityError> {
    if input == PipelineInputKind::Source {
        let outcome = relink_preview_source(project_path, candidate_path, decision)?;
        return Ok(PipelineRelinkOutcome {
            input,
            previous_path: outcome.previous_path,
            new_path: outcome.new_path,
            expected_sha256: Some(outcome.expected_sha256),
            observed_sha256: outcome.observed_sha256,
            content_changed: outcome.content_changed,
            invalidated_stages: Vec::new(),
            warnings: Vec::new(),
        });
    }

    let raw = fs::read_to_string(project_path).map_err(|source| PipelineDurabilityError::Io {
        path: project_path.to_path_buf(),
        source,
    })?;
    let mut project = PreviewProject::from_json(&raw)?;
    let pipeline_json = project
        .extensions
        .get(PIPELINE_EXTENSION)
        .ok_or(PipelineDurabilityError::MissingPipeline)?;
    let mut document: PipelineDocument = serde_json::from_str(&pipeline_json)
        .map_err(|err| PipelineDurabilityError::InvalidPipeline(err.to_string()))?;

    let project_dir = project_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()
        .map_err(|source| PipelineDurabilityError::Io {
            path: project_path.to_path_buf(),
            source,
        })?;
    let store_path = StageStore::path_for(project_path);
    let observed_sha256 =
        sha256_file(candidate_path).map_err(|source| PipelineDurabilityError::Io {
            path: candidate_path.to_path_buf(),
            source,
        })?;

    match input {
        PipelineInputKind::MeshRequest => {
            let new_rel = relative_below(project_path, &project_dir, candidate_path)?;
            let previous_path = document.mesh.to_string_lossy().into_owned();
            let old_file = project_dir.join(&document.mesh);
            let expected_sha256 = if old_file.is_file() {
                sha256_file(&old_file).ok()
            } else {
                accepted_input_sha256(project_path, &store_path, DesignDocument::Mesh)
            };
            let content_changed = expected_sha256.as_deref() != Some(observed_sha256.as_str());
            if content_changed && decision == RelinkDecision::RequireMatchingFingerprint {
                return Err(PipelineDurabilityError::ContentChangedRequiresDecision {
                    input,
                    path: candidate_path.to_path_buf(),
                    expected: expected_sha256,
                    observed: observed_sha256,
                    affected_stages: input.affected_stages().to_vec(),
                });
            }
            let geometry_difference = if content_changed {
                None
            } else {
                relinked_geometry_difference(
                    project_path,
                    &store_path,
                    &old_file,
                    &project_dir.join(&new_rel),
                )
            };
            if let Some(difference) = &geometry_difference
                && decision == RelinkDecision::RequireMatchingFingerprint
            {
                return Err(PipelineDurabilityError::GeometryChangedRequiresDecision {
                    difference: difference.clone(),
                    affected_stages: input.affected_stages().to_vec(),
                });
            }
            let content_changed = content_changed || geometry_difference.is_some();
            document.mesh = PathBuf::from(&new_rel);
            let updated_json = serde_json::to_string(&document)
                .map_err(|err| PipelineDurabilityError::InvalidPipeline(err.to_string()))?;
            project
                .extensions
                .insert(PIPELINE_EXTENSION, &updated_json)?;
            let invalidated_stages = record_relink(
                project_path,
                &project,
                input,
                &previous_path,
                &new_rel,
                content_changed,
            )?;
            Ok(PipelineRelinkOutcome {
                input,
                previous_path,
                new_path: new_rel,
                expected_sha256,
                observed_sha256,
                content_changed,
                invalidated_stages,
                warnings: geometry_difference.into_iter().collect(),
            })
        }
        PipelineInputKind::CaseDocument => {
            let _ = CaseDocument::read(candidate_path)?;
            let new_rel = relative_below(project_path, &project_dir, candidate_path)?;
            let previous_path = document.case.to_string_lossy().into_owned();
            let old_file = project_dir.join(&document.case);
            let expected_sha256 = if old_file.is_file() {
                sha256_file(&old_file).ok()
            } else {
                accepted_input_sha256(project_path, &store_path, DesignDocument::Case)
            };
            let content_changed = expected_sha256.as_deref() != Some(observed_sha256.as_str());
            if content_changed && decision == RelinkDecision::RequireMatchingFingerprint {
                return Err(PipelineDurabilityError::ContentChangedRequiresDecision {
                    input,
                    path: candidate_path.to_path_buf(),
                    expected: expected_sha256,
                    observed: observed_sha256,
                    affected_stages: input.affected_stages().to_vec(),
                });
            }
            document.case = PathBuf::from(&new_rel);
            let updated_json = serde_json::to_string(&document)
                .map_err(|err| PipelineDurabilityError::InvalidPipeline(err.to_string()))?;
            project
                .extensions
                .insert(PIPELINE_EXTENSION, &updated_json)?;
            let invalidated_stages = record_relink(
                project_path,
                &project,
                input,
                &previous_path,
                &new_rel,
                content_changed,
            )?;
            Ok(PipelineRelinkOutcome {
                input,
                previous_path,
                new_path: new_rel,
                expected_sha256,
                observed_sha256,
                content_changed,
                invalidated_stages,
                warnings: Vec::new(),
            })
        }
        PipelineInputKind::Geometry => {
            let mesh_path = project_dir.join(&document.mesh);
            let mesh_path =
                mesh_path
                    .canonicalize()
                    .map_err(|source| PipelineDurabilityError::Io {
                        path: mesh_path,
                        source,
                    })?;
            let mesh_dir = mesh_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(&project_dir)
                .canonicalize()
                .map_err(|source| PipelineDurabilityError::Io {
                    path: mesh_path.clone(),
                    source,
                })?;
            let mesh_raw =
                fs::read_to_string(&mesh_path).map_err(|source| PipelineDurabilityError::Io {
                    path: mesh_path.clone(),
                    source,
                })?;
            let mut mesh_val: serde_json::Value = serde_json::from_str(&mesh_raw)
                .map_err(|err| PipelineDurabilityError::InvalidPipeline(err.to_string()))?;
            let previous_path = mesh_val
                .get("geometry")
                .and_then(|v| v.as_str())
                .ok_or_else(|| {
                    PipelineDurabilityError::InvalidPipeline(
                        "mesh request is missing geometry field".into(),
                    )
                })?
                .to_owned();
            let old_geom = mesh_dir.join(&previous_path);
            let expected_sha256 = if old_geom.is_file() {
                Some(
                    sha256_file(&old_geom).map_err(|source| PipelineDurabilityError::Io {
                        path: old_geom.clone(),
                        source,
                    })?,
                )
            } else {
                accepted_geometry_sha256(project_path, &store_path, Path::new(&previous_path))
            };
            let new_rel = relative_below(&mesh_path, &mesh_dir, candidate_path)?;
            let content_changed = expected_sha256.as_deref() != Some(observed_sha256.as_str());
            if content_changed && decision == RelinkDecision::RequireMatchingFingerprint {
                return Err(PipelineDurabilityError::ContentChangedRequiresDecision {
                    input,
                    path: candidate_path.to_path_buf(),
                    expected: expected_sha256,
                    observed: observed_sha256,
                    affected_stages: input.affected_stages().to_vec(),
                });
            }
            mesh_val["geometry"] = serde_json::Value::String(new_rel.clone());
            let updated_mesh = serde_json::to_string_pretty(&mesh_val)
                .map_err(|err| PipelineDurabilityError::InvalidPipeline(err.to_string()))?;
            let written = write_atomic(&mesh_path, updated_mesh.as_bytes()).map_err(|source| {
                let replaced = was_replaced(&source);
                let path = mesh_path.clone();
                (replaced, PipelineDurabilityError::Io { path, source })
            });
            let unsynced = match written {
                Err((false, error)) => return Err(error),
                Err((true, error)) => Some(error),
                Ok(()) => None,
            };
            let invalidated_stages = record_relink(
                project_path,
                &project,
                input,
                &previous_path,
                &new_rel,
                content_changed,
            )?;
            if let Some(error) = unsynced {
                return Err(error);
            }
            Ok(PipelineRelinkOutcome {
                input,
                previous_path,
                new_path: new_rel,
                expected_sha256,
                observed_sha256,
                content_changed,
                invalidated_stages,
                warnings: Vec::new(),
            })
        }
        PipelineInputKind::Source => unreachable!(),
    }
}

pub fn recover_pipeline_project(
    project_path: impl AsRef<Path>,
    extra_staging_roots: &[PathBuf],
) -> Result<PipelineRecoveryReport, PipelineDurabilityError> {
    let project_path = resolve_project_path(project_path.as_ref());
    if !journal_path_for(&project_path).exists() {
        require_project(&project_path)?;
    }
    let lock = ProjectLock::try_acquire(&project_path)?;
    let project_path = lock.project_path();
    let journal = recover_journal(project_path)?;
    let mut failures = Vec::new();
    let mut warnings = Vec::new();
    let finished_approvals = finish_interrupted_approvals(project_path).unwrap_or_else(|error| {
        failures.push(error);
        Vec::new()
    });

    let store_path = StageStore::path_for(project_path);
    let mut stage_store_recovered = false;
    let mut recovered_containers = Vec::new();
    if store_path.exists() {
        match recover_stage_store(&store_path, &mut recovered_containers) {
            Ok(()) => stage_store_recovered = true,
            Err(error) => failures.push(error.into()),
        }
    }
    for root in extra_staging_roots {
        match Docker::local().and_then(|docker| docker.recover_staging(root)) {
            Ok(recovery) => {
                recovered_containers.extend(recovery.recovered);
                warnings.extend(recovery.in_use.iter().map(|path| {
                    format!(
                        "another process still uses {}, so it was left alone",
                        path.display()
                    )
                }));
            }
            Err(error) => failures.push(error.into()),
        }
    }

    Ok(PipelineRecoveryReport {
        journal,
        finished_approvals,
        stage_store_recovered,
        intact_stages: StageStore::inspect_intact(&store_path),
        recovered_containers,
        failures,
        warnings,
    })
}

fn recover_stage_store(
    store_path: &Path,
    recovered: &mut Vec<RecoveredStaging>,
) -> Result<(), SolveError> {
    let store = StageStore::open(store_path)?;
    if store.has_abandoned_containers() {
        recovered.extend(store.recover_containers(&Docker::local()?)?);
    }
    Ok(())
}

fn require_project(project_path: &Path) -> Result<(), PipelineDurabilityError> {
    fs::metadata(project_path)
        .map(|_| ())
        .map_err(|source| PipelineDurabilityError::Io {
            path: project_path.to_path_buf(),
            source,
        })
}

fn finish_interrupted_approvals(
    project_path: &Path,
) -> Result<Vec<DecidedProposal>, PipelineDurabilityError> {
    let proposals = ProposalStore::new(project_path)?;
    if !proposals.has_unfinished()? {
        return Ok(Vec::new());
    }
    let store = StageStore::open(&StageStore::path_for(project_path))?;
    Ok(proposals.recover(&store)?)
}

fn record_relink(
    project_path: &Path,
    project: &PreviewProject,
    input: PipelineInputKind,
    previous_path: &str,
    new_path: &str,
    content_changed: bool,
) -> Result<Vec<StageName>, PipelineDurabilityError> {
    append_relink(
        project_path,
        project,
        input.as_str(),
        previous_path,
        new_path,
        content_changed,
    )?;
    let unsynced = match checkpoint_atomic(project_path, project) {
        Ok(_) => None,
        Err(error @ JournalError::ManifestNotSynced(_)) => Some(error),
        Err(error) => return Err(error.into()),
    };
    let store_path = StageStore::path_for(project_path);
    let invalidated = invalidate_if_changed(&store_path, input, content_changed)?;
    unsynced.map_or(Ok(invalidated), |error| Err(error.into()))
}

fn accepted_geometry_sha256(
    project_path: &Path,
    store_path: &Path,
    geometry: &Path,
) -> Option<String> {
    stored_geometry_sha256(store_path, geometry)
        .filter(|sha256| !was_replaced_by_approval(project_path, DesignDocument::Geometry, sha256))
}

fn accepted_input_sha256(
    project_path: &Path,
    store_path: &Path,
    document: DesignDocument,
) -> Option<String> {
    let inputs = stored_inputs(store_path)?;
    let sha256 = match document {
        DesignDocument::Mesh => inputs.mesh_request_sha256,
        DesignDocument::Case => inputs.case_sha256,
        DesignDocument::Geometry => return None,
    };
    (!was_replaced_by_approval(project_path, document, &sha256)).then_some(sha256)
}

fn was_replaced_by_approval(project_path: &Path, document: DesignDocument, sha256: &str) -> bool {
    ProposalStore::new(project_path)
        .is_ok_and(|proposals| proposals.replaced_after(document, sha256))
}

fn relinked_geometry_difference(
    project_path: &Path,
    store_path: &Path,
    old_mesh: &Path,
    new_mesh: &Path,
) -> Option<String> {
    let request = fs::read(new_mesh)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            serde_json::from_slice::<MeshRequest>(&bytes).map_err(|error| error.to_string())
        });
    let geometry = match request {
        Ok(request) => request.geometry,
        Err(error) => {
            return Some(format!(
                "the geometry of mesh request {} cannot be compared: {error}",
                new_mesh.display()
            ));
        }
    };
    let beside = |mesh: &Path| mesh.with_file_name(&geometry);
    let linked = beside(new_mesh);
    let old_mesh = old_mesh
        .canonicalize()
        .unwrap_or_else(|_| old_mesh.to_path_buf());
    let expected = accepted_geometry_sha256(project_path, store_path, &geometry)
        .or_else(|| sha256_file(beside(&old_mesh)).ok());
    match (sha256_file(&linked), expected) {
        (Ok(observed), Some(expected)) if observed == expected => None,
        (Ok(observed), Some(expected)) => Some(format!(
            "the mesh request did not change, but its geometry is now {}, which has other content (expected {expected}, observed {observed})",
            linked.display()
        )),
        (Ok(_), None) => Some(format!(
            "the mesh request did not change, but its geometry is now {}, and the previous geometry is not available to compare",
            linked.display()
        )),
        (Err(error), _) => Some(format!(
            "the mesh request did not change, but its geometry {} cannot be read: {error}",
            linked.display()
        )),
    }
}

fn stored_geometry_sha256(store_path: &Path, geometry_rel: &Path) -> Option<String> {
    let name = geometry_rel.file_name()?;
    let stored = store_path.join("geometry").join(name);
    if stored.is_file() {
        sha256_file(&stored).ok()
    } else {
        None
    }
}

fn invalidate_if_changed(
    store_path: &Path,
    input: PipelineInputKind,
    content_changed: bool,
) -> Result<Vec<StageName>, PipelineDurabilityError> {
    if !content_changed || !store_path.is_dir() {
        return Ok(Vec::new());
    }
    let Some(start) = input.invalidation_start() else {
        return Ok(Vec::new());
    };
    let store = StageStore::open(store_path)?;
    Ok(store.invalidate_from(start)?)
}

fn relative_below(
    anchor_file: &Path,
    root_dir: &Path,
    candidate_path: &Path,
) -> Result<String, PipelineDurabilityError> {
    let canonical =
        candidate_path
            .canonicalize()
            .map_err(|source| PipelineDurabilityError::Io {
                path: candidate_path.to_path_buf(),
                source,
            })?;
    if !canonical.starts_with(root_dir) {
        return Err(PipelineDurabilityError::InvalidCandidatePath {
            path: candidate_path.to_path_buf(),
            root: root_dir.to_path_buf(),
        });
    }
    let rel = portable_relative_source_path(anchor_file, &canonical)?;
    if !Path::new(&rel)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(PipelineDurabilityError::InvalidCandidatePath {
            path: candidate_path.to_path_buf(),
            root: root_dir.to_path_buf(),
        });
    }
    Ok(rel)
}
