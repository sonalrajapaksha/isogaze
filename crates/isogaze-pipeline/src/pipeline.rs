mod accuracy;

use crate::{
    AdmittedCase, BoundarySelector, CaseDocument, Docker, EngineDigest, GMSH_IMAGE, MeshJob,
    MeshProgress, PreparedCase, Progress, RegionInputs, Solution, SolveError, SolveGrant,
    SolveLimits, SolveResult, Solver, WallTime,
    case::read_document,
    docker::{native_platform, platform},
    engine_store::StoredEngine,
    list,
    prepared::Setup,
    product::require_solvable_contacts,
    publish_artifact,
    stage_store::{
        RUN_DIR_PREFIX, RUN_OWNER_FILE, RUN_OWNER_MARKER, StageName, StageRecord, StageSignature,
        StageStore, copy_tree, declared, read_json, revision,
    },
    verification,
};
use isogaze_core::{
    graph::{CancellationToken, GraphRevision, Stage},
    project::{PreviewProject, sha256_bytes},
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
pub(crate) const SOLUTION: &str = "solution.json";
pub(crate) const REPORT: &str = "report.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PipelineDocument {
    pub version: u32,
    pub mesh: PathBuf,
    pub case: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub regions: Option<RegionInputs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine_sha256: Option<EngineDigest>,
    #[serde(default)]
    pub wall_time_s: WallTime,
    #[serde(default)]
    pub solve_resources: SolveGrant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<crate::AccuracyGoal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy_geometry: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Pipeline {
    accuracy: Option<crate::AccuracyGoal>,
    trial_size_m: Option<f64>,
    better_mesh: Option<crate::convergence::BetterMesh>,
    accuracy_geometry: Option<crate::GeometryDocument>,
    mesh_request: PathBuf,
    regions: Option<(RegionInputs, PathBuf)>,
    case: CaseDocument,
    case_sha256: String,
    engine_sha256: Option<EngineDigest>,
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
    pub accuracy: Vec<crate::AccuracyDecision>,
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

fn in_run_directory<T>(
    store: &StageStore,
    work: impl FnOnce(&Path) -> Result<T, SolveError>,
) -> Result<T, SolveError> {
    let staging = tempfile::Builder::new()
        .prefix(RUN_DIR_PREFIX)
        .tempdir_in(env::temp_dir())?;
    fs::write(staging.path().join(RUN_OWNER_FILE), RUN_OWNER_MARKER)?;
    store.set_active_run_dir(staging.path())?;
    let directory = staging.keep();
    let result = work(&directory);
    let _ = store.release_run_dir(&directory);
    result
}

impl Pipeline {
    pub fn new(document: &PipelineDocument, directory: &Path) -> Result<Self, SolveError> {
        if document.version != DOCUMENT_VERSION {
            return Err(SolveError::Unsupported(format!(
                "pipeline version {}",
                document.version
            )));
        }
        let case_bytes = read_document(&resolve(&document.case, directory)?)?;
        let case = CaseDocument::parse(&case_bytes)?;
        if matches!(case, CaseDocument::Structured(_)) {
            return Err(SolveError::Unsupported(
                "a pipeline needs a version 2 case, because a version 1 case builds its own mesh"
                    .into(),
            ));
        }
        Ok(Self {
            accuracy: document.accuracy,
            accuracy_geometry: document
                .accuracy_geometry
                .as_ref()
                .map(|path| crate::GeometryDocument::read(&resolve(path, directory)?))
                .transpose()?,
            trial_size_m: None,
            better_mesh: None,
            mesh_request: resolve(&document.mesh, directory)?,
            regions: document
                .regions
                .clone()
                .map(|regions| (regions, directory.to_path_buf())),
            case,
            case_sha256: sha256_bytes(&case_bytes),
            engine_sha256: document.engine_sha256.clone(),
            limits: document.solve_resources.limits(document.wall_time_s),
        })
    }

    pub fn limits(&self) -> SolveLimits {
        self.limits
    }

    pub fn require_solvable_contacts(&self, project: &PreviewProject) -> Result<(), SolveError> {
        let model = crate::ProductModel::of_project(project)
            .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
        if !model.entries.iter().any(|entry| {
            entry.is_confirmed() && matches!(entry.content, crate::ProductContent::Contact(_))
        }) {
            return Ok(());
        }
        let source = self.mesh_job()?;
        let geometry = self
            .mesh_request
            .parent()
            .unwrap_or(Path::new("."))
            .join(&source.request().geometry);
        let shape = crate::DesignShape::read(&geometry)?;
        require_solvable_contacts(
            project,
            &shape.sha256,
            &self.case,
            source.request().joins_bodies,
        )
    }

    pub(crate) fn case(&self) -> &CaseDocument {
        &self.case
    }

    pub(crate) fn engine_sha256(&self) -> Option<&EngineDigest> {
        self.engine_sha256.as_ref()
    }

    pub(crate) fn trial_mesh(
        &self,
        base: MeshJob,
        size: Option<f64>,
        place: Option<crate::RefinedPlace>,
    ) -> Result<(MeshJob, Vec<Vec<u8>>), SolveError> {
        let Some(goal) = self.accuracy else {
            let base = match place {
                Some(place) => base.refined_at(place)?,
                None => base,
            };
            let inputs = mesh_signature_inputs(&base)?;
            return Ok((base, inputs));
        };
        let original = json(&(base.request(), goal, &self.accuracy_geometry))?;
        let job = match size {
            Some(h) => base.with_spacing(h)?,
            None => base,
        };
        let mut inputs = mesh_signature_inputs(&job)?;
        inputs.push(original);
        Ok((job, inputs))
    }

    fn finer_place(&self) -> Option<crate::RefinedPlace> {
        self.better_mesh.as_ref().map(|better| better.place)
    }

    pub(crate) fn mesh_job(&self) -> Result<MeshJob, SolveError> {
        self.hashed_mesh_job().map(|(job, _)| job)
    }

    fn hashed_mesh_job(&self) -> Result<(MeshJob, String), SolveError> {
        let (job, sha256) = MeshJob::read_hashed(&self.mesh_request)?;
        if job.request().solver != self.case.solver() {
            return Err(SolveError::InvalidMesh(format!(
                "the mesh request is for {:?} and the case needs {:?}",
                job.request().solver,
                self.case.solver()
            )));
        }
        Ok((job, sha256))
    }

    fn run_once(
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

        let (source, mesh_request_sha256) = self.hashed_mesh_job()?;
        let base = self.geometry(&mut stages, source)?;
        let (job, mesh_inputs) = self.trial_mesh(base, self.trial_size_m, self.finer_place())?;
        let mesh_refs: Vec<&[u8]> = mesh_inputs.iter().map(Vec::as_slice).collect();
        let mesher_wall_ms = stages.run(
            StageName::Mesh,
            &mesh_refs,
            |_| Ok(0),
            |staged| {
                let result = in_run_directory(store, |directory| {
                    docker()?.mesh_with_progress(
                        &job.stage()?,
                        &job,
                        directory,
                        SolveLimits {
                            wall_time: self.limits.wall_time,
                            memory_bytes: self
                                .limits
                                .memory_bytes
                                .max(SolveLimits::DEFAULT.memory_bytes),
                            ..SolveLimits::DEFAULT
                        },
                        token,
                        |event| report(PipelineProgress::Mesh(event)),
                    )
                })?;
                result.export(&staged.join(EXPORT), &[])?;
                result.publish(&staged.join("mesh.json"), token)?;
                Ok(result.provenance.mesher_wall_ms)
            },
        )?;

        if let Some(goal) = self.accuracy {
            let mesh =
                crate::MeshResult::read(&store.directory(StageName::Mesh).join("mesh.json"))?;
            let actual = mesh.mesh.cells().len();
            if let Some(document) = &self.accuracy_geometry
                && document.source.shape_sha256 != job.shape_sha256()
            {
                return Err(SolveError::InvalidMesh(
                    "The supplied corner document belongs to a different shape".into(),
                ));
            }
            if actual as u64 > goal.max_cells {
                return Err(SolveError::InvalidMesh(format!(
                    "The mesh has {actual} cells above the {} cell ceiling. The solve was refused",
                    goal.max_cells
                )));
            }
        }
        let prepared = self.prepare(store, token)?;
        let settings = prepared.document().solver_settings()?;
        let case_inputs =
            case_signature_inputs(&settings, prepared.mesh_sha256().unwrap_or_default())?;
        let case_refs: Vec<&[u8]> = case_inputs.iter().map(Vec::as_slice).collect();
        let script = stages.run(
            StageName::Case,
            &case_refs,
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
        let verify_inputs = verify_signature_inputs(&self.case, &admitted)?;
        let verify_refs: Vec<&[u8]> = verify_inputs.iter().map(Vec::as_slice).collect();
        let verification_report = stages.run(
            StageName::Verify,
            &verify_refs,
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
        store.save_inputs(
            mesh_request_sha256,
            self.case_sha256.clone(),
            self.trial_size_m,
            self.finer_place(),
        )?;
        Ok(PipelineRun {
            accuracy: vec![],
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
        let (mut request, name, content) = self.geometry_source(source)?;
        request.geometry = name.clone();
        let inputs = geometry_signature_inputs(&name, &content);
        let refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
        stages.run(
            StageName::Geometry,
            &refs,
            |directory| MeshJob::new(request.clone(), directory),
            |staged| {
                fs::write(staged.join(&name), &content)?;
                MeshJob::new(request.clone(), staged)
            },
        )
    }

    pub(crate) fn geometry_source(
        &self,
        source: MeshJob,
    ) -> Result<(crate::MeshRequest, PathBuf, Vec<u8>), SolveError> {
        let mut request = source.request().clone();
        let original = self
            .mesh_request
            .parent()
            .unwrap_or(Path::new("."))
            .join(&request.geometry);
        let name = PathBuf::from(request.geometry.file_name().unwrap_or_default());
        let content = fs::read(original)?;
        self.find_regions(&mut request, &name, &content)?;
        Ok((request, name, content))
    }

    fn find_regions(
        &self,
        request: &mut crate::MeshRequest,
        name: &Path,
        geometry: &[u8],
    ) -> Result<(), SolveError> {
        let Some((inputs, directory)) = &self.regions else {
            return Ok(());
        };
        let mut found = inputs.resolve(
            directory,
            &crate::DesignShape::of_bytes(name, geometry.to_vec())?.sha256,
        )?;
        for boundary in &mut request.boundaries {
            if boundary.select == (BoundarySelector::Region {}) {
                let faces = found.faces.remove(&boundary.name).ok_or_else(|| {
                    SolveError::InvalidMesh(format!(
                        "{} is not a recorded region of this project",
                        boundary.name
                    ))
                })?;
                boundary.select = BoundarySelector::Faces { faces };
            }
        }
        Ok(())
    }

    pub(crate) fn prepare(
        &self,
        store: &StageStore,
        token: &CancellationToken,
    ) -> Result<PreparedCase, SolveError> {
        self.prepare_in(&store.directory(StageName::Mesh), token)
    }

    pub(crate) fn prepare_in(
        &self,
        mesh_stage_dir: &Path,
        token: &CancellationToken,
    ) -> Result<PreparedCase, SolveError> {
        let export = mesh_stage_dir.join(EXPORT);
        let mesh = match self.case.solver() {
            Solver::OpenFoam => export.join("constant/polyMesh"),
            Solver::Calculix | Solver::Elmer | Solver::CodeAster => export.join("mesh.inp"),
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
        let engine = self
            .engine_sha256
            .as_ref()
            .map(|digest| StoredEngine::open(digest, solver))
            .transpose()?;
        let inputs = solve_signature_inputs(
            solver,
            stages.artifact(StageName::Case),
            self.engine_sha256(),
        );
        let input_refs: Vec<&[u8]> = inputs.iter().map(Vec::as_slice).collect();
        let signature =
            StageSignature::new(StageName::Solve, &stages.completed, &input_refs).content();
        stages.run(
            StageName::Solve,
            &input_refs,
            |directory| {
                let mut solution: Solution = read_json(&directory.join(SOLUTION))?;
                if let Setup::Flow(setup) = &admitted.case().setup {
                    setup.require_own_result(&solution.dataset)?;
                }
                solution.provenance.case = self.case.clone();
                Ok((solution, 0))
            },
            |staged| {
                let mut solution = in_run_directory(store, |directory| {
                    Docker::solve_input(
                        docker,
                        signature,
                        admitted,
                        |input| {
                            copy_tree(&store.directory(StageName::Case).join(INPUT), input)?;
                            Ok(script)
                        },
                        directory,
                        self.limits,
                        token,
                        engine.as_ref(),
                        |event| report(PipelineProgress::Solve(event)),
                    )
                })?;
                if let Some(better) = &self.better_mesh {
                    solution
                        .provenance
                        .repairs
                        .splice(0..0, better.records.iter().cloned());
                }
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

pub(crate) fn geometry_signature_inputs(name: &Path, content: &[u8]) -> Vec<Vec<u8>> {
    vec![
        name.to_string_lossy().as_bytes().to_vec(),
        sha256_bytes(content).as_bytes().to_vec(),
    ]
}

pub(crate) fn mesh_signature_inputs(job: &MeshJob) -> Result<Vec<Vec<u8>>, SolveError> {
    Ok(vec![
        GMSH_IMAGE.as_bytes().to_vec(),
        native_platform().as_bytes().to_vec(),
        json(job.request())?,
        job.stage()?.content_signature().to_le_bytes().to_vec(),
    ])
}

pub(crate) fn case_signature_inputs(
    settings: &impl Serialize,
    mesh_sha256: &str,
) -> Result<Vec<Vec<u8>>, SolveError> {
    Ok(vec![json(settings)?, mesh_sha256.as_bytes().to_vec()])
}

pub(crate) fn solve_signature_inputs(
    solver: Solver,
    case_artifact: &str,
    engine: Option<&EngineDigest>,
) -> Vec<Vec<u8>> {
    if let Some(engine) = engine {
        return vec![
            b"native".to_vec(),
            engine.as_str().as_bytes().to_vec(),
            case_artifact.as_bytes().to_vec(),
        ];
    }
    vec![
        solver.image().as_bytes().to_vec(),
        platform(solver).as_bytes().to_vec(),
        case_artifact.as_bytes().to_vec(),
    ]
}

pub(crate) fn verify_signature_inputs(
    case: &CaseDocument,
    admitted: &AdmittedCase,
) -> Result<Vec<Vec<u8>>, SolveError> {
    Ok(vec![
        json(case)?,
        verification::limits(admitted.case())?,
        json(&admitted.mesh_quality_override())?,
    ])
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
