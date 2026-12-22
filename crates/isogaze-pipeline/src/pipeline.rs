use crate::{
    AdmittedCase, CaseDocument, Docker, GMSH_IMAGE, MeshJob, MeshProgress, PreparedCase, Progress,
    Solution, SolveError, SolveLimits, SolveResult, Solver, WallTime,
    docker::{native_platform, platform},
    list,
    prepared::Setup,
    publish_artifact,
    stage_store::{
        RUN_DIR_PREFIX, RUN_OWNER_FILE, RUN_OWNER_MARKER, StageName, StageRecord, StageSignature,
        StageStore, copy_tree, declared, read_json, revision,
    },
    verification,
};
use isogaze_core::{
    graph::{CancellationToken, GraphRevision, Stage},
    project::PreviewProject,
};
use isogaze_verify::{MeshFailure, MeshQualityOverride, VerificationReport};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Component, Path, PathBuf},
    time::Instant,
};

const PIPELINE_EXTENSION: &str = "pipeline";
const DOCUMENT_VERSION: u32 = 1;
const OVERHEAD_FLOOR_MS: u64 = 2000;
const EXPORT: &str = "export";
const INPUT: &str = "input";
const SCRIPT: &str = "run.sh";
const SOLUTION: &str = "solution.json";
const REPORT: &str = "report.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipelineDocument {
    pub version: u32,
    pub mesh: PathBuf,
    pub case: PathBuf,
    #[serde(default)]
    pub wall_time_s: WallTime,
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    mesh_request: PathBuf,
    case: CaseDocument,
    limits: SolveLimits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageRun {
    pub stage: StageName,
    pub reused: bool,
    pub wall_ms: u64,
}

#[derive(Debug)]
pub struct PipelineRun {
    pub stages: Vec<StageRun>,
    pub mesher_wall_ms: u64,
    pub solver_wall_ms: u64,
    pub total_wall_ms: u64,
    pub result: SolveResult,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum PipelineProgress {
    Mesh(MeshProgress),
    Solve(Progress),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefusedMesh {
    pub mesh_sha256: String,
    pub failures: Vec<MeshFailure>,
}

impl PipelineDocument {
    pub fn of_project(project: &PreviewProject) -> Result<Option<Self>, SolveError> {
        project
            .extensions
            .get(PIPELINE_EXTENSION)
            .map(|json| {
                serde_json::from_str(&json)
                    .map_err(|error| SolveError::InvalidCase(format!("pipeline: {error}")))
            })
            .transpose()
    }
}

impl PipelineRun {
    pub fn overhead_ms(&self) -> u64 {
        self.total_wall_ms
            .saturating_sub(self.mesher_wall_ms + self.solver_wall_ms)
    }

    pub fn overhead_limit_ms(&self) -> u64 {
        OVERHEAD_FLOOR_MS.max(self.solver_wall_ms / 10)
    }
}

impl Pipeline {
    pub fn new(document: &PipelineDocument, directory: &Path) -> Result<Self, SolveError> {
        if document.version != DOCUMENT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "pipeline version {}",
                document.version
            )));
        }
        let case = CaseDocument::read(&resolve(&document.case, directory)?)?;
        if matches!(case, CaseDocument::Structured(_)) {
            return Err(SolveError::Unsupported(
                "a pipeline needs a version 2 case, because a version 1 case builds its own mesh"
                    .into(),
            ));
        }
        Ok(Self {
            mesh_request: resolve(&document.mesh, directory)?,
            case,
            limits: document.wall_time_s.into(),
        })
    }

    pub(crate) fn case(&self) -> &CaseDocument {
        &self.case
    }

    pub(crate) fn mesh_job(&self) -> Result<MeshJob, SolveError> {
        let job = MeshJob::read(&self.mesh_request)?;
        if job.request().solver != self.case.solver() {
            return Err(SolveError::InvalidMesh(format!(
                "the mesh request is for {:?} and the case needs {:?}",
                job.request().solver,
                self.case.solver()
            )));
        }
        Ok(job)
    }

    pub fn run(
        &self,
        docker: impl Fn() -> Result<Docker, SolveError>,
        store: &StageStore,
        accepted: impl FnOnce(&str, &[MeshFailure]) -> Result<Option<MeshQualityOverride>, SolveError>,
        token: &CancellationToken,
        mut report: impl FnMut(PipelineProgress) + Send,
    ) -> Result<PipelineRun, SolveError> {
        let started = Instant::now();
        if store.has_abandoned_containers() {
            let client = docker()?;
            store.recover_containers(&client)?;
        }
        let mut stages = StageRunner::new(store, token)?;

        let source = self.mesh_job()?;
        let job = self.geometry(&mut stages, source)?;

        let mesher_wall_ms = stages.run(
            StageName::Mesh,
            &[
                GMSH_IMAGE.as_bytes(),
                native_platform().as_bytes(),
                &json(job.request())?,
                &job.stage()?.content_signature().to_le_bytes(),
            ],
            |_| Ok(0),
            |staged| {
                let run_staging = tempfile::Builder::new()
                    .prefix(RUN_DIR_PREFIX)
                    .tempdir_in(env::temp_dir())?;
                fs::write(run_staging.path().join(RUN_OWNER_FILE), RUN_OWNER_MARKER)?;
                let run_dir_name = run_staging
                    .path()
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| SolveError::Failed("invalid run staging directory".into()))?;
                store.set_active_run_dir(run_dir_name)?;
                let result = docker()?.mesh_with_progress(
                    &job.stage()?,
                    &job,
                    run_staging.path(),
                    self.limits,
                    token,
                    |event| report(PipelineProgress::Mesh(event)),
                );
                drop(run_staging);
                store.clear_active_staging();
                let result = result?;
                result.export(&staged.join(EXPORT), &[])?;
                result.publish(&staged.join("mesh.json"), token)?;
                Ok(result.provenance.mesher_wall_ms)
            },
        )?;

        let prepared = self.prepare(store, token)?;
        let settings = prepared.document().solver_settings()?;
        let script = stages.run(
            StageName::Case,
            &[
                &json(&settings)?,
                prepared.mesh_sha256().unwrap_or_default().as_bytes(),
            ],
            |directory| Ok(fs::read_to_string(directory.join(SCRIPT))?),
            |staged| {
                let input = staged.join(INPUT);
                fs::create_dir(&input)?;
                let script = prepared.write(&input)?;
                fs::write(staged.join(SCRIPT), script)?;
                fs::write(staged.join("case.json"), json(&settings)?)?;
                Ok(script.to_owned())
            },
        )?;

        let admitted = prepared.admit_with(accepted)?;
        let (solution, solver_wall_ms) =
            self.solve(&mut stages, &docker, &admitted, script, &mut report)?;
        let thresholds = verification::thresholds(admitted.case());
        let verification_report = stages.run(
            StageName::Verify,
            &[
                &json(&self.case)?,
                &json(&thresholds)?,
                &json(&admitted.mesh_quality_override())?,
            ],
            |directory| {
                let report: VerificationReport = read_json(&directory.join(REPORT))?;
                report
                    .validate_solver_report()
                    .map_err(|error| SolveError::Failed(error.to_string()))?;
                Ok(report)
            },
            |staged| {
                let report = solution.report(&admitted)?;
                publish_artifact(&report, &staged.join(REPORT), token)?;
                Ok(report)
            },
        )?;
        Ok(PipelineRun {
            stages: stages.runs,
            mesher_wall_ms,
            solver_wall_ms,
            total_wall_ms: started.elapsed().as_millis() as u64,
            result: SolveResult {
                solution,
                verification_report,
            },
        })
    }

    pub fn refused_mesh(
        &self,
        store: &StageStore,
        token: &CancellationToken,
    ) -> Result<Option<RefusedMesh>, SolveError> {
        if !store
            .intact()
            .iter()
            .any(|record| record.stage == StageName::Mesh)
        {
            return Err(SolveError::InvalidMesh(
                "the project has no stored mesh to review, so run it first".into(),
            ));
        }
        let prepared = self.prepare(store, token).map_err(|error| match error {
            SolveError::MeshQuality { failures, .. } => SolveError::InvalidMesh(format!(
                "tetrahedra for a flow solve must meet the quality limits and cannot be accepted by an engineer: {}. Change the mesh",
                list(&failures)
            )),
            error => error,
        })?;
        let failures = prepared.mesh_failures()?;
        Ok(prepared
            .mesh_sha256()
            .filter(|_| !failures.is_empty())
            .map(|mesh_sha256| RefusedMesh {
                mesh_sha256: mesh_sha256.into(),
                failures: failures.clone(),
            }))
    }

    fn geometry(&self, stages: &mut StageRunner, source: MeshJob) -> Result<MeshJob, SolveError> {
        let mut request = source.request().clone();
        let original = self
            .mesh_request
            .parent()
            .unwrap_or(Path::new("."))
            .join(&request.geometry);
        let name = PathBuf::from(request.geometry.file_name().unwrap_or_default());
        let content = fs::read(original)?;
        request.geometry = name.clone();
        stages.run(
            StageName::Geometry,
            &[
                name.to_string_lossy().as_bytes(),
                isogaze_core::project::sha256_bytes(&content).as_bytes(),
            ],
            |directory| MeshJob::new(request.clone(), directory),
            |staged| {
                fs::write(staged.join(&name), &content)?;
                MeshJob::new(request.clone(), staged)
            },
        )
    }

    fn prepare(
        &self,
        store: &StageStore,
        token: &CancellationToken,
    ) -> Result<PreparedCase, SolveError> {
        let export = store.directory(StageName::Mesh).join(EXPORT);
        let mesh = match self.case.solver() {
            Solver::OpenFoam => export.join("constant/polyMesh"),
            Solver::Calculix => export.join("mesh.inp"),
        };
        PreparedCase::new(self.case.clone(), Some(&mesh), token)
    }

    fn solve(
        &self,
        stages: &mut StageRunner,
        docker: &impl Fn() -> Result<Docker, SolveError>,
        admitted: &AdmittedCase,
        script: String,
        report: &mut (impl FnMut(PipelineProgress) + Send),
    ) -> Result<(Solution, u64), SolveError> {
        let solver = self.case.solver();
        let (store, token) = (stages.store, stages.token);
        let inputs = [
            solver.image().as_bytes().to_vec(),
            platform(solver).as_bytes().to_vec(),
            stages.artifact(StageName::Case).as_bytes().to_vec(),
        ];
        let inputs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
        let signature = StageSignature::new(StageName::Solve, &stages.completed, &inputs).content();
        stages.run(
            StageName::Solve,
            &inputs,
            |directory| {
                let mut solution: Solution = read_json(&directory.join(SOLUTION))?;
                if let Setup::Flow(setup) = &admitted.case().setup {
                    setup.require_own_result(&solution.dataset)?;
                }
                solution.provenance.case = self.case.clone();
                Ok((solution, 0))
            },
            |staged| {
                let run_staging = tempfile::Builder::new()
                    .prefix(RUN_DIR_PREFIX)
                    .tempdir_in(env::temp_dir())?;
                fs::write(run_staging.path().join(RUN_OWNER_FILE), RUN_OWNER_MARKER)?;
                let run_dir_name = run_staging
                    .path()
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| SolveError::Failed("invalid run staging directory".into()))?;
                store.set_active_run_dir(run_dir_name)?;
                let solution = docker()?.solve_input(
                    signature,
                    admitted,
                    |input| {
                        copy_tree(&store.directory(StageName::Case).join(INPUT), input)?;
                        Ok(script)
                    },
                    run_staging.path(),
                    self.limits,
                    token,
                    |event| report(PipelineProgress::Solve(event)),
                );
                drop(run_staging);
                store.clear_active_staging();
                let solution = solution?;
                publish_artifact(&solution, &staged.join(SOLUTION), token)?;
                let solver_wall_ms = solution.provenance.solver_wall_ms;
                Ok((solution, solver_wall_ms))
            },
        )
    }
}

struct StageRunner<'a> {
    store: &'a StageStore,
    token: &'a CancellationToken,
    stored: Vec<StageRecord>,
    previous: Option<GraphRevision>,
    declared: Vec<Stage>,
    completed: Vec<StageRecord>,
    saved: Option<Vec<StageRecord>>,
    runs: Vec<StageRun>,
}

impl<'a> StageRunner<'a> {
    fn new(store: &'a StageStore, token: &'a CancellationToken) -> Result<Self, SolveError> {
        let stored = store.intact();
        Ok(Self {
            store,
            token,
            previous: declared(&stored)?,
            stored,
            declared: Vec::new(),
            completed: Vec::new(),
            saved: None,
            runs: Vec::new(),
        })
    }

    fn artifact(&self, stage: StageName) -> &str {
        self.completed
            .iter()
            .find(|record| record.stage == stage)
            .map_or("", |record| &record.artifact_sha256)
    }

    fn reusable(
        &self,
        stage: StageName,
        signature: &StageSignature,
    ) -> Result<Option<StageRecord>, SolveError> {
        let plan = revision(2, self.declared.clone())?
            .plan(self.previous.as_ref())
            .map_err(|error| SolveError::Failed(error.to_string()))?;
        let id = self.declared.last().expect("a stage was declared").id;
        Ok(self
            .stored
            .iter()
            .find(|record| record.stage == stage && record.signature == *signature)
            .filter(|_| !plan.rerun.contains(&id))
            .cloned())
    }

    fn run<T>(
        &mut self,
        stage: StageName,
        inputs: &[&[u8]],
        load: impl FnOnce(&Path) -> Result<T, SolveError>,
        make: impl FnOnce(&Path) -> Result<T, SolveError>,
    ) -> Result<T, SolveError> {
        let started = Instant::now();
        if self.token.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let signature = StageSignature::new(stage, &self.completed, inputs);
        self.declared.push(stage.declare(&signature));
        let reused = match self.reusable(stage, &signature)? {
            Some(record) => load(&self.store.directory(stage))
                .ok()
                .map(|value| (value, record)),
            None => None,
        };
        let is_reused = reused.is_some();
        let (value, record) = match reused {
            Some(reused) => reused,
            None => {
                self.stored.truncate(self.completed.len());
                self.previous = declared(&self.stored)?;
                self.save()?;
                let staged = self.store.staging()?;
                let value = make(staged.path())?;
                if self.token.is_cancelled() {
                    return Err(SolveError::Cancelled);
                }
                (value, self.store.publish(stage, signature, staged)?)
            }
        };
        self.completed.push(record);
        if !is_reused {
            self.save()?;
        }
        self.runs.push(StageRun {
            stage,
            reused: is_reused,
            wall_ms: started.elapsed().as_millis() as u64,
        });
        Ok(value)
    }

    fn save(&mut self) -> Result<(), SolveError> {
        if self.saved.as_ref() != Some(&self.completed) {
            self.store.save(&self.completed)?;
            self.saved = Some(self.completed.clone());
        }
        Ok(())
    }
}

fn json(value: &impl Serialize) -> Result<Vec<u8>, SolveError> {
    serde_json::to_vec(value).map_err(|error| SolveError::Failed(error.to_string()))
}

pub(crate) fn resolve(path: &Path, directory: &Path) -> Result<PathBuf, SolveError> {
    let directory = directory.canonicalize()?;
    let resolved = directory.join(path).canonicalize()?;
    let relative = path
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if !relative || !resolved.starts_with(&directory) || !resolved.is_file() {
        return Err(SolveError::InvalidCase(format!(
            "{} must be a file below the project directory",
            path.display()
        )));
    }
    Ok(resolved)
}
