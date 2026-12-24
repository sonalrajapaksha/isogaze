use super::RegisteredCapability;
use crate::{
    CaseDocument, Docker, MeshJob, PreparedCase, Solution, SolveError, SolveLimits, Solver,
    WallTime,
    case::read_document,
    engineer_override::utc_time,
    list,
    stage_store::{read_json, tree_files},
};
use isogaze_core::{
    graph::CancellationToken,
    project::{sha256_bytes, sha256_file},
};
use isogaze_verify::{
    CapabilityUse, CaseEvidence, CaseOutcome, CaseSet, Comparison, MESHES_NEEDED, MeshStudy,
    Reference, StudyBasis, StudyPoint, Verdict, VerificationReport, VerificationRequest,
};
use serde::Deserialize;
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

const CASE: &str = "case.json";
const REFERENCE: &str = "reference.json";
const MESH_STUDY: &str = "mesh-study.json";
const MISTAKE: &str = "mistake.json";
const VERIFICATION: &str = "verification.json";
const REFUSAL: &str = "refusal";
const MESHES: [&str; 3] = ["mesh.json", "mesh.inp", "polyMesh"];

#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityRun {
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
struct Mistake {
    mistake: String,
    flagged_by: String,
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

pub fn run_capability(
    capability: &RegisteredCapability,
    cases: &Path,
    only: Option<&str>,
    wall_time: WallTime,
    docker: &Docker,
    token: &CancellationToken,
    mut report: impl FnMut(&CaseEvidence),
) -> Result<CapabilityRun, SolveError> {
    let directory = cases.join(capability.id);
    let mut folders = Vec::new();
    for entry in fs::read_dir(&directory)? {
        let entry = entry?;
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
    let mut evidence = Vec::new();
    for (name, folder) in folders {
        let case = Runner {
            capability,
            wall_time,
            docker,
            token,
        }
        .run(name, &folder)?;
        report(&case);
        evidence.push(case);
    }
    Ok(CapabilityRun {
        cases: evidence,
        is_whole_set: only.is_none(),
    })
}

struct Runner<'a> {
    capability: &'a RegisteredCapability,
    wall_time: WallTime,
    docker: &'a Docker,
    token: &'a CancellationToken,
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
            engine: self.capability.solver.engine(),
            recorded_at: utc_time(SystemTime::now()),
            conditions: None,
            outcome: CaseOutcome::Mistake {
                mistake: String::new(),
                flagged_by: String::new(),
                found: false,
                detail: String::new(),
            },
        };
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
        let mut failures = Vec::new();
        let mut comparisons: Vec<_> = references
            .into_iter()
            .map(|reference| Comparison {
                reference,
                measured: None,
            })
            .collect();
        match self.solve(folder, find_mesh(folder)?.as_deref()) {
            Ok(solved) => {
                evidence.engine = solved.used.engine.clone();
                if solved.used.capability != self.capability.id {
                    failures.push(format!("the case uses {}", solved.used.capability));
                }
                evidence.conditions = Some(solved.used.conditions.clone());
                for comparison in &mut comparisons {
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
        let mesh_study = match study {
            Some(study) => match self.study(folder, study, &comparisons) {
                Ok(study) => Some(study),
                Err(error) => {
                    failures.push(format!("mesh study: {}", case_failure(error)?));
                    None
                }
            },
            None => None,
        };
        evidence.outcome = CaseOutcome::Reference {
            comparisons,
            failures,
            mesh_study,
        };
        Ok(())
    }

    fn study(
        &self,
        folder: &Path,
        study: StudyRequest,
        comparisons: &[Comparison],
    ) -> Result<MeshStudy, SolveError> {
        if study.meshes.len() < MESHES_NEEDED {
            return Err(SolveError::InvalidCase(format!(
                "a mesh study needs at least {MESHES_NEEDED} meshes"
            )));
        }
        let compared = comparisons
            .iter()
            .find(|comparison| comparison.reference.quantity == study.quantity);
        let main_mesh = find_mesh(folder)?;
        let mut points = Vec::new();
        for StudyMesh { mesh, size } in study.meshes {
            let mesh = folder.join(mesh);
            let known = compared
                .filter(|_| main_mesh.as_ref() == Some(&mesh))
                .and_then(|comparison| comparison.measured);
            let measured = match known {
                Some(measured) => measured,
                None => {
                    let solved = self.solve(folder, Some(&mesh))?;
                    measure(&solved.solution, &study.quantity).ok_or_else(|| {
                        SolveError::InvalidCase(format!(
                            "the result has no quantity {}",
                            study.quantity
                        ))
                    })?
                }
            };
            points.push(StudyPoint { size, measured });
        }
        Ok(MeshStudy {
            reference: compared.map(|comparison| comparison.reference.value),
            quantity: study.quantity,
            against: study.against,
            expected_order: study.expected_order,
            order_tolerance: study.order_tolerance,
            points,
        })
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
                .solve(folder, find_mesh(folder)?.as_deref())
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
                flagged_by == REFUSAL && is_refusal(&error),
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

    fn solve(&self, folder: &Path, mesh: Option<&Path>) -> Result<Solved, SolveError> {
        let limits: SolveLimits = self.wall_time.into();
        let work = tempfile::Builder::new()
            .prefix("isogaze-capability-")
            .tempdir_in(env::temp_dir())?;
        let document = CaseDocument::parse(&read_document(&folder.join(CASE))?)?;
        let mesh = match mesh {
            Some(mesh) if needs_mesher(mesh)? => {
                let job = MeshJob::read(mesh)?;
                let export = work.path().join("export");
                self.docker
                    .mesh(&job.stage()?, &job, work.path(), limits, self.token)?
                    .export(&export, &[])?;
                Some(export.join(match document.solver() {
                    Solver::OpenFoam => "constant/polyMesh",
                    Solver::Calculix | Solver::Elmer => "mesh.inp",
                }))
            }
            mesh => mesh.map(Path::to_path_buf),
        };
        let case = PreparedCase::new(document, mesh.as_deref(), self.token)?;
        let stage = case.stage()?;
        let case = case.admit()?;
        let solution = self
            .docker
            .solve(&stage, &case, work.path(), limits, self.token, |_| {})?;
        let report = solution.report(&case)?;
        let used = case.case().capability_used_by(&solution.provenance);
        Ok(Solved {
            solution,
            report,
            used,
        })
    }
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
