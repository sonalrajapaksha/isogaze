use super::{RegisteredCapability, engine};
use crate::{
    CaseDocument, Docker, EngineDigest, MeshJob, PreparedCase, Solution, SolveError, Solver,
    WallTime, case,
    engine_store::StoredEngine,
    engineer_override::utc_time,
    general::{Analysis, ConditionKind, Place, Quantity, Target},
    list,
    stage_store::{self, tree_files},
};
use isogaze_core::{
    graph::CancellationToken,
    project::{sha256_bytes, sha256_file},
};
use isogaze_verify::{
    CapabilityUse, CaseEvidence, CaseOutcome, CaseSet, Comparison, Engine, MESHES_NEEDED,
    MeshStudy, Reference, StudyBasis, StudyPoint, Verdict, VerificationReport, VerificationRequest,
    output_name,
};
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

const CASE: &str = "case.json";
const REFERENCE: &str = "reference.json";
const MESH_STUDY: &str = "mesh-study.json";
const TIME_STUDY: &str = "time-study.json";
const MISTAKE: &str = "mistake.json";
const VERIFICATION: &str = "verification.json";
const REFUSAL: &str = "refusal";
const STOP: &str = "stop";
const MESHES: [&str; 3] = ["mesh.json", "mesh.inp", "polyMesh"];

#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityRun {
    pub engine: Engine,
    pub cases: Vec<CaseEvidence>,
    pub is_whole_set: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum References {
    One(Reference),
    Several(Vec<Reference>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StudyRequest {
    quantity: String,
    against: StudyBasis,
    expected_order: f64,
    order_tolerance: f64,
    meshes: Vec<StudyMesh>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StudyMesh {
    mesh: String,
    size: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimeStudyRequest {
    quantity: String,
    against: StudyBasis,
    expected_order: f64,
    order_tolerance: f64,
    cases: Vec<StudyCase>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StudyCase {
    case: String,
    time_step_s: f64,
}

struct Refinement<'a> {
    case: &'a str,
    mesh: Option<PathBuf>,
    size: f64,
}

#[derive(Clone, Copy)]
pub struct CaseEngine<'a> {
    pub docker: Option<&'a Docker>,
    pub stored: Option<&'a EngineDigest>,
}

impl CaseEngine<'_> {
    pub fn solver(self, solver: Solver) -> Result<Solver, SolveError> {
        match self.stored {
            Some(digest) => StoredEngine::metadata(digest, solver).map(|entry| entry.solver),
            None => Ok(solver),
        }
    }

    fn identity(self, solver: Solver) -> Result<Engine, SolveError> {
        Ok(match self.stored {
            Some(digest) => {
                let installed = self.solver(solver)?;
                engine(
                    installed,
                    installed.version(),
                    &format!("stored:sha256:{}", digest.as_str()),
                )
            }
            None => solver.engine(),
        })
    }

    pub(super) fn docker(&self) -> Result<&Docker, SolveError> {
        self.docker
            .ok_or_else(|| SolveError::Unavailable("Docker is needed to mesh this case".into()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Mistake {
    pub(super) mistake: String,
    pub(super) flagged_by: String,
    #[serde(default = "known")]
    set: CaseSet,
}

const fn known() -> CaseSet {
    CaseSet::Known
}

struct Solved {
    solution: Solution,
    report: VerificationReport,
    used: CapabilityUse,
    prescribed: Vec<String>,
}

pub(crate) fn case_sha256(directory: &Path) -> io::Result<String> {
    let mut listing = String::new();
    for name in tree_files(directory)? {
        if name.ends_with(".md") {
            continue;
        }
        let digest = sha256_file(directory.join(&name))?;
        listing.push_str(&format!("{}:{name}:{digest}\n", name.len()));
    }
    Ok(sha256_bytes(listing.as_bytes()))
}

pub fn capability_folder(cases: &Path, id: &str) -> Result<PathBuf, SolveError> {
    let inside = cases.join(id);
    if inside.is_dir() {
        Ok(inside)
    } else if cases.is_dir() && cases.file_name().is_some_and(|name| name == id) {
        Ok(cases.into())
    } else {
        Err(SolveError::InvalidCase(format!(
            "there is no folder {}. Give the folder {id} or the folder that holds it",
            inside.display()
        )))
    }
}

fn about(path: &Path, error: io::Error) -> SolveError {
    io::Error::new(error.kind(), format!("{}: {error}", path.display())).into()
}

pub(super) fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, SolveError> {
    stage_store::read_json(path).map_err(|error| match error {
        SolveError::Io(error) => about(path, error),
        SolveError::Failed(reason) => SolveError::Failed(format!("{}: {reason}", path.display())),
        error => error,
    })
}

pub(super) fn read_document(path: &Path) -> Result<Vec<u8>, SolveError> {
    case::read_document(path).map_err(|error| match error {
        SolveError::Io(error) => about(path, error),
        error => error,
    })
}

pub fn run_capability(
    capability: &RegisteredCapability,
    cases: &Path,
    only: Option<&str>,
    wall_time: WallTime,
    engine: CaseEngine,
    token: &CancellationToken,
    mut report: impl FnMut(&CaseEvidence),
) -> Result<CapabilityRun, SolveError> {
    let directory = capability_folder(cases, capability.id)?;
    let mut folders = Vec::new();
    for entry in fs::read_dir(&directory).map_err(|error| about(&directory, error))? {
        let entry = entry.map_err(|error| about(&directory, error))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() && only.is_none_or(|only| only == name) {
            folders.push((name, entry.path()));
        }
    }
    folders.sort();
    if folders.is_empty() {
        return Err(SolveError::InvalidCase(format!(
            "{} holds no case{}",
            directory.display(),
            only.map(|name| format!(" named {name}"))
                .unwrap_or_default()
        )));
    }
    let identity = engine.identity(capability.solver)?;
    let mut evidence = Vec::new();
    for (name, folder) in folders {
        let case = Runner {
            capability,
            wall_time,
            engine,
            identity: &identity,
            token,
        }
        .run(name, &folder)?;
        report(&case);
        evidence.push(case);
    }
    Ok(CapabilityRun {
        engine: identity,
        cases: evidence,
        is_whole_set: only.is_none(),
    })
}

pub(super) struct Runner<'a> {
    pub(super) capability: &'a RegisteredCapability,
    pub(super) wall_time: WallTime,
    pub(super) engine: CaseEngine<'a>,
    identity: &'a Engine,
    pub(super) token: &'a CancellationToken,
}

impl Runner<'_> {
    fn run(&self, name: String, folder: &Path) -> Result<CaseEvidence, SolveError> {
        let described = |error: SolveError| match error {
            SolveError::Cancelled | SolveError::Unavailable(_) => error,
            error => SolveError::InvalidCase(format!("{}: {error}", folder.display())),
        };
        let mut evidence = CaseEvidence {
            name,
            set: CaseSet::Known,
            case_sha256: case_sha256(folder)?,
            engine: self.identity.clone(),
            recorded_at: utc_time(SystemTime::now()),
            conditions: None,
            outcome: CaseOutcome::Mistake {
                mistake: String::new(),
                flagged_by: String::new(),
                found: false,
                detail: String::new(),
            },
        };
        if self.capability.id == "imperfect-collapse" {
            return super::collapse::run(self, folder, evidence).map_err(described);
        }
        if self.capability.id == "section-solid-joints" {
            return super::joint::run(self, folder, evidence).map_err(described);
        }
        if matches!(
            self.capability.id,
            "reduced-sections" | "layered-composites"
        ) {
            return super::sections::run(self, folder, evidence).map_err(described);
        }
        if folder.join(MISTAKE).is_file() {
            self.mistake(folder, &mut evidence).map_err(described)?;
        } else {
            self.reference(folder, &mut evidence).map_err(described)?;
        }
        Ok(evidence)
    }

    fn reference(&self, folder: &Path, evidence: &mut CaseEvidence) -> Result<(), SolveError> {
        let references = match read_json(&folder.join(REFERENCE))? {
            References::One(reference) => vec![reference],
            References::Several(references) => references,
        };
        require_references(&references)?;
        evidence.set = references[0].set;
        let study: Option<StudyRequest> = match folder.join(MESH_STUDY) {
            path if path.is_file() => Some(read_json(&path)?),
            _ => None,
        };
        let time_study: Option<TimeStudyRequest> = match folder.join(TIME_STUDY) {
            path if path.is_file() => Some(read_json(&path)?),
            _ => None,
        };
        let mut failures = Vec::new();
        let mut comparisons: Vec<_> = references
            .into_iter()
            .map(|reference| Comparison {
                reference,
                measure: None,
                measured: None,
            })
            .collect();
        let studied_output = study
            .as_ref()
            .filter(|request| request.meshes.len() >= MESHES_NEEDED)
            .and_then(|request| output_name(&request.quantity));
        match self.solve(folder, CASE, find_mesh(folder)?.as_deref(), studied_output) {
            Ok(solved) => {
                evidence.engine = solved.used.engine.clone();
                if solved.used.capability != self.capability.id {
                    failures.push(format!("the case uses {}", solved.used.capability));
                }
                evidence.conditions = Some(solved.used.conditions.clone());
                comparisons.retain(|comparison| {
                    output_name(&comparison.reference.quantity)
                        .is_none_or(|name| !solved.prescribed.iter().any(|fixed| fixed == name))
                });
                if comparisons.is_empty() {
                    failures.push(
                        "all reference outputs are fixed by the boundary conditions or continuity"
                            .into(),
                    );
                }
                for comparison in &mut comparisons {
                    comparison.measure = output_name(&comparison.reference.quantity)
                        .and_then(|name| solved.used.outputs.get(name).cloned());
                    comparison.measured = measure(&solved.solution, &comparison.reference.quantity);
                    if comparison.measured.is_none() {
                        failures.push(format!(
                            "the result has no quantity {}",
                            comparison.reference.quantity
                        ));
                    }
                }
                failures.extend(failed_checks(&solved.report));
            }
            Err(error) => failures.push(case_failure(error)?),
        }
        let mut finish = |label: &str, study: Result<MeshStudy, SolveError>| match study {
            Ok(study) => Ok(Some(Box::new(study))),
            Err(error) => {
                failures.push(format!("{label}: {}", case_failure(error)?));
                Ok::<_, SolveError>(None)
            }
        };
        let mesh_study = match study {
            Some(study) => finish("mesh study", self.mesh_study(folder, study, &comparisons))?,
            None => None,
        };
        let time_study = match time_study {
            Some(study) => finish("time study", self.time_study(folder, study, &comparisons))?,
            None => None,
        };
        evidence.outcome = CaseOutcome::Reference {
            comparisons,
            failures,
            mesh_study,
            time_study,
        };
        Ok(())
    }

    fn mesh_study(
        &self,
        folder: &Path,
        request: StudyRequest,
        comparisons: &[Comparison],
    ) -> Result<MeshStudy, SolveError> {
        let refinements: Vec<_> = request
            .meshes
            .iter()
            .map(|point| Refinement {
                case: CASE,
                mesh: Some(folder.join(&point.mesh)),
                size: point.size,
            })
            .collect();
        let study = MeshStudy {
            quantity: request.quantity,
            measure: None,
            against: request.against,
            reference: None,
            expected_order: request.expected_order,
            order_tolerance: request.order_tolerance,
            points: Vec::new(),
        };
        self.study(folder, study, &refinements, comparisons)
    }

    fn time_study(
        &self,
        folder: &Path,
        request: TimeStudyRequest,
        comparisons: &[Comparison],
    ) -> Result<MeshStudy, SolveError> {
        let mesh = find_mesh(folder)?;
        let mut refinements = Vec::new();
        for point in &request.cases {
            require_time_step(&folder.join(&point.case), point.time_step_s)?;
            refinements.push(Refinement {
                case: &point.case,
                mesh: mesh.clone(),
                size: point.time_step_s,
            });
        }
        let study = MeshStudy {
            quantity: request.quantity,
            measure: None,
            against: request.against,
            reference: None,
            expected_order: request.expected_order,
            order_tolerance: request.order_tolerance,
            points: Vec::new(),
        };
        self.study(folder, study, &refinements, comparisons)
    }

    fn study(
        &self,
        folder: &Path,
        mut study: MeshStudy,
        refinements: &[Refinement],
        comparisons: &[Comparison],
    ) -> Result<MeshStudy, SolveError> {
        if refinements.len() < MESHES_NEEDED {
            return Err(SolveError::InvalidCase(format!(
                "a study needs at least {MESHES_NEEDED} points"
            )));
        }
        let compared = comparisons
            .iter()
            .find(|comparison| comparison.reference.quantity == study.quantity);
        study.reference = compared.map(|comparison| comparison.reference.value);
        study.measure = compared.and_then(|comparison| comparison.measure.clone());
        let main_mesh = find_mesh(folder)?;
        for Refinement { case, mesh, size } in refinements {
            let known = compared
                .filter(|_| *case == CASE && main_mesh == *mesh)
                .and_then(|comparison| comparison.measured);
            let measured = match known {
                Some(measured) => measured,
                None => {
                    let studied_output = (case == &CASE && folder.join(MESH_STUDY).is_file())
                        .then(|| output_name(&study.quantity))
                        .flatten();
                    let solved = self.solve(folder, case, mesh.as_deref(), studied_output)?;
                    if output_name(&study.quantity)
                        .is_some_and(|name| solved.prescribed.iter().any(|fixed| fixed == name))
                    {
                        return Err(SolveError::InvalidCase(
                            "a study must measure a result independent of the prescribed conditions"
                                .into(),
                        ));
                    }
                    if study.measure.is_none() {
                        study.measure = output_name(&study.quantity)
                            .and_then(|name| solved.used.outputs.get(name).cloned());
                    }
                    measure(&solved.solution, &study.quantity).ok_or_else(|| {
                        SolveError::InvalidCase(format!(
                            "the result has no quantity {}",
                            study.quantity
                        ))
                    })?
                }
            };
            study.points.push(StudyPoint {
                size: *size,
                measured,
            });
        }
        Ok(study)
    }

    fn mistake(&self, folder: &Path, evidence: &mut CaseEvidence) -> Result<(), SolveError> {
        let Mistake {
            mistake,
            flagged_by,
            set,
        } = read_json(&folder.join(MISTAKE))?;
        evidence.set = set;
        let checked = match folder.join(VERIFICATION) {
            path if path.is_file() => read_json::<VerificationRequest>(&path)?
                .run()
                .map_err(|error| SolveError::Failed(error.to_string())),
            _ => self
                .solve(folder, CASE, find_mesh(folder)?.as_deref(), None)
                .map(|solved| {
                    evidence.engine = solved.used.engine;
                    evidence.conditions = Some(solved.used.conditions);
                    solved.report
                }),
        };
        let (found, detail) = match checked {
            Ok(report) => {
                let flagged = checks_with(&report, is_flag);
                let found = report
                    .checks
                    .iter()
                    .any(|check| check.id == flagged_by && is_flag(check.outcome.verdict));
                let detail = if flagged.is_empty() {
                    "no check failed or warned".into()
                } else {
                    flagged.join("; ")
                };
                (found, detail)
            }
            Err(error) => (
                (flagged_by == REFUSAL && is_refusal(&error))
                    || (flagged_by == STOP && matches!(error, SolveError::Stopped(_))),
                case_failure(error)?,
            ),
        };
        evidence.outcome = CaseOutcome::Mistake {
            mistake,
            flagged_by,
            found,
            detail,
        };
        Ok(())
    }

    fn solve(
        &self,
        folder: &Path,
        case: &str,
        mesh: Option<&Path>,
        studied_output: Option<&str>,
    ) -> Result<Solved, SolveError> {
        let limits = self
            .engine
            .solver(self.capability.solver)?
            .capability_grant()
            .limits(self.wall_time);
        let work = tempfile::Builder::new()
            .prefix("isogaze-capability-")
            .tempdir_in(env::temp_dir())?;
        let document = CaseDocument::parse(&read_document(&folder.join(case))?)?;
        let mesh = match mesh {
            Some(mesh) if needs_mesher(mesh)? => {
                let job = MeshJob::read(mesh)?;
                let export = work.path().join("export");
                self.engine
                    .docker()?
                    .mesh(&job.stage()?, &job, work.path(), limits, self.token)?
                    .export(&export, &[])?;
                Some(export.join(match document.solver() {
                    Solver::OpenFoam => "constant/polyMesh",
                    Solver::Calculix | Solver::Elmer | Solver::CodeAster => "mesh.inp",
                }))
            }
            mesh => mesh.map(Path::to_path_buf),
        };
        let prescribed = prescribed_outputs(&document);
        let case = PreparedCase::new(document, mesh.as_deref(), self.token)?;
        let stage = case.stage()?;
        let case = case.admit()?;
        let solution = match self.engine.stored {
            Some(digest) => Docker::solve_from_store(
                digest,
                &stage,
                &case,
                work.path(),
                limits,
                self.token,
                |_| {},
            ),
            None => {
                self.engine
                    .docker()?
                    .solve(&stage, &case, work.path(), limits, self.token, |_| {})
            }
        }?;
        let report = solution.report_with_mesh_study(&case, studied_output)?;
        let used = case.case().capability_used_by(&solution);
        Ok(Solved {
            solution,
            report,
            used,
            prescribed,
        })
    }
}

pub(super) fn prescribed_outputs(document: &CaseDocument) -> Vec<String> {
    let CaseDocument::General(case) = document else {
        return Vec::new();
    };
    let mut fixed = Vec::new();
    for step in case.steps() {
        let mut outlets = Vec::new();
        let mut inlets = Vec::new();
        let mut temperatures = Vec::new();
        let mut heat_fluxes = Vec::new();
        for condition in &step.conditions {
            let Target::Region(region) = &condition.target else {
                continue;
            };
            match condition.kind {
                ConditionKind::VelocityInlet { .. } => inlets.push(region),
                ConditionKind::PressureOutlet { .. } => outlets.push(region),
                ConditionKind::Temperature { .. } => temperatures.push(region),
                ConditionKind::HeatFlux { .. } | ConditionKind::Adiabatic => {
                    heat_fluxes.push(region)
                }
                _ => {}
            }
        }
        for output in case.outputs() {
            if output.step.as_ref().is_some_and(|name| name != &step.name) {
                continue;
            }
            let imposed = match &output.quantity {
                Quantity::Temperature {
                    place: Place::Region { region, .. },
                    ..
                } => temperatures.contains(&region),
                Quantity::HeatFlow { region, .. } => heat_fluxes.contains(&region),
                Quantity::VolumeFlow { region } => {
                    inlets.contains(&region)
                        || outlets.len() == 1 && outlets.contains(&region) && !inlets.is_empty()
                }
                Quantity::PressureDrop { from, to } => {
                    outlets.contains(&from) && outlets.contains(&to)
                }
                _ => false,
            };
            if imposed {
                fixed.push(output.name.to_string());
            }
        }
    }
    fixed
}

fn require_references(references: &[Reference]) -> Result<(), SolveError> {
    let reject = |reason: String| Err(SolveError::InvalidCase(format!("{REFERENCE}: {reason}")));
    let Some(first) = references.first() else {
        return reject("at least one quantity is needed".into());
    };
    for reference in references {
        if !reference.value.is_finite() || reference.value == 0. {
            return reject(format!(
                "{} needs a finite value that is not zero, because its tolerance is relative",
                reference.quantity
            ));
        }
        if !(reference.relative_tolerance > 0. && reference.relative_tolerance < 1.) {
            return reject(format!(
                "{} needs a relative tolerance between 0 and 1",
                reference.quantity
            ));
        }
        if reference.source.trim().is_empty() {
            return reject(format!("{} needs a source", reference.quantity));
        }
        if reference.set != first.set {
            return reject("one case belongs to one set".into());
        }
    }
    Ok(())
}

fn require_time_step(case: &Path, expected_s: f64) -> Result<(), SolveError> {
    let document = CaseDocument::parse(&read_document(case)?)?;
    let CaseDocument::General(general) = &document else {
        return Err(SolveError::InvalidCase(
            "a time study needs version 3 cases".into(),
        ));
    };
    let found = general.steps().iter().find_map(|step| match step.analysis {
        Analysis::TransientHeat { time_step_s, .. } => Some(time_step_s),
        _ => None,
    });
    if found != Some(expected_s) {
        return Err(SolveError::InvalidCase(format!(
            "{} does not use the time step {expected_s} s",
            case.display()
        )));
    }
    Ok(())
}

fn find_mesh(folder: &Path) -> Result<Option<PathBuf>, SolveError> {
    let found: Vec<_> = MESHES
        .iter()
        .map(|name| folder.join(name))
        .filter(|path| path.exists())
        .collect();
    match found.as_slice() {
        [] => Ok(None),
        [mesh] => Ok(Some(mesh.clone())),
        _ => Err(SolveError::InvalidCase(format!(
            "a case needs one of {}",
            MESHES.join(", ")
        ))),
    }
}

fn needs_mesher(mesh: &Path) -> Result<bool, SolveError> {
    Ok(mesh.extension().is_some_and(|kind| kind == "json")
        && read_json::<serde_json::Value>(mesh)?
            .get("geometry")
            .is_some())
}

pub(crate) fn measure(solution: &Solution, quantity: &str) -> Option<f64> {
    serde_json::to_value(&solution.evidence)
        .ok()?
        .pointer(&format!("/{quantity}"))?
        .as_f64()
}

const fn is_flag(verdict: Verdict) -> bool {
    matches!(verdict, Verdict::Warn | Verdict::Fail)
}

fn failed_checks(report: &VerificationReport) -> Vec<String> {
    checks_with(report, |verdict| verdict == Verdict::Fail)
}

fn checks_with(report: &VerificationReport, wanted: impl Fn(Verdict) -> bool) -> Vec<String> {
    report
        .checks
        .iter()
        .filter(|check| wanted(check.outcome.verdict))
        .map(|check| format!("{}: {}", check.id, check.outcome.reason))
        .collect()
}

fn is_refusal(error: &SolveError) -> bool {
    matches!(
        error,
        SolveError::Unsupported(_)
            | SolveError::InvalidCase(_)
            | SolveError::Case(_)
            | SolveError::InvalidMesh(_)
            | SolveError::MeshQuality { .. }
    )
}

fn case_failure(error: SolveError) -> Result<String, SolveError> {
    match error {
        SolveError::Cancelled | SolveError::Unavailable(_) => Err(error),
        SolveError::MeshQuality { failures, .. } => Ok(format!(
            "the mesh fails its quality limits: {}",
            list(&failures)
        )),
        error => Ok(error.to_string()),
    }
}
