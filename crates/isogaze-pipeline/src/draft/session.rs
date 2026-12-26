use super::{
    Analysed, Change, Iteration, Part, Setup,
    analysis::{self, Analysis, Judged},
    finish::{BuiltNames, design_of, obstacle},
    journal::read_all,
    keep::Base,
    record,
};
use crate::{
    Docker, GEOMETRY_GRANT, ProductContent, ProductModel, Requirement, SolveError, SolveLimits,
    WallTime,
};
use isogaze_core::{graph::CancellationToken, project::PreviewProject, sidecar::write_atomic};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const RECORD: &str = "draft.json";
const STOP: &str = "stop";
const LOCK: &str = "lock";
const WORK_PREFIX: &str = ".work-";
const POLL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftState {
    Running,
    Stopped,
    Finished,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NamedRequirement {
    pub id: String,
    pub requirement: Requirement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DraftBudget {
    pub iterations: usize,
    pub solve_ms: u64,
}

impl Default for DraftBudget {
    fn default() -> Self {
        Self {
            iterations: 32,
            solve_ms: 1_800_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Start {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_decision: Option<super::MeshDecision>,
    pub from_design: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_case: Option<Value>,
    pub part: Part,
    pub setup: Option<Setup>,
    pub requirements: Vec<NamedRequirement>,
    pub budget: DraftBudget,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charged_ms: Option<u64>,
    pub request: String,
    pub state: DraftState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposal_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
}

#[derive(Debug)]
pub struct Draft {
    pub(super) project: PathBuf,
    pub(super) directory: PathBuf,
    pub record: DraftRecord,
    pub iterations: Vec<Iteration>,
    lock: Option<File>,
}

#[derive(Debug)]
pub struct Outcome {
    pub index: usize,
    pub iteration: Iteration,
    pub directory: PathBuf,
    pub solved: Option<Analysed>,
}

fn refused(message: impl Into<String>) -> SolveError {
    SolveError::Draft(message.into())
}

fn folder(project: &Path) -> PathBuf {
    let mut root = project.as_os_str().to_owned();
    root.push(".drafts");
    root.into()
}

fn plain_directory(path: &Path) -> Result<(), SolveError> {
    match fs::create_dir(path) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if fs::symlink_metadata(path)?.is_dir() {
                Ok(())
            } else {
                Err(linked(path))
            }
        }
        result => Ok(result?),
    }
}

fn refuse_links(directory: &Path) -> Result<(), SolveError> {
    if !fs::symlink_metadata(directory)?.is_dir() {
        return Err(linked(directory));
    }
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(linked(&entry.path()));
        }
        if kind.is_dir() && !is_unfinished(&entry) {
            refuse_links(&entry.path())?;
        }
    }
    Ok(())
}

fn linked(path: &Path) -> SolveError {
    refused(format!(
        "{} is a link or not a folder. A draft must lie beside its project without links.",
        path.display()
    ))
}

fn is_unfinished(entry: &fs::DirEntry) -> bool {
    entry.file_name().to_string_lossy().starts_with(WORK_PREFIX)
}

pub(super) fn requirements(project: &Path) -> Result<Vec<NamedRequirement>, SolveError> {
    let raw = fs::read_to_string(project)?;
    let project = PreviewProject::from_json(&raw).map_err(|error| refused(error.to_string()))?;
    let model = ProductModel::of_project(&project).map_err(|error| refused(error.to_string()))?;
    Ok(model
        .entries
        .into_iter()
        .filter(|entry| entry.withdrawn.is_none())
        .filter_map(|entry| match entry.content {
            ProductContent::Requirement(requirement) => Some(NamedRequirement {
                id: entry.id,
                requirement,
            }),
            _ => None,
        })
        .collect())
}

impl Draft {
    pub fn directory(project: &Path, id: &str) -> Result<PathBuf, SolveError> {
        if id.is_empty()
            || id.len() > 64
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(refused(
                "Use a draft name with letters, digits, underscores or hyphens.",
            ));
        }
        Ok(folder(project).join(id))
    }

    fn existing(project: &Path, id: &str) -> Result<PathBuf, SolveError> {
        let directory = Self::directory(project, id)?;
        for path in [&folder(project), &directory] {
            match fs::symlink_metadata(path) {
                Ok(entry) if entry.is_dir() => {}
                Ok(_) => return Err(linked(path)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    return Err(refused(format!("There is no draft named {id}.")));
                }
                Err(error) => return Err(error.into()),
            }
        }
        refuse_links(&directory)?;
        Ok(directory)
    }

    pub fn read(project: &Path, id: &str) -> Result<Self, SolveError> {
        Self::load(project, Self::existing(project, id)?, "", None)
    }

    pub fn open(project: &Path, id: &str) -> Result<Self, SolveError> {
        Self::locked(project, Self::existing(project, id)?, "")
    }

    fn locked(project: &Path, directory: PathBuf, request: &str) -> Result<Self, SolveError> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(directory.join(LOCK))?;
        lock.try_lock()
            .map_err(|_| refused("Another change to this draft is still running."))?;
        for entry in fs::read_dir(&directory)? {
            let entry = entry?;
            if is_unfinished(&entry) && entry.file_type()?.is_dir() {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Self::load(project, directory, request, Some(lock))
    }

    fn load(
        project: &Path,
        directory: PathBuf,
        request: &str,
        lock: Option<File>,
    ) -> Result<Self, SolveError> {
        let record = match fs::read(directory.join(RECORD)) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| refused(format!("The draft record is damaged: {error}")))?,
            Err(error) if error.kind() == io::ErrorKind::NotFound && !request.is_empty() => {
                DraftRecord {
                    charged_ms: None,
                    request: request.into(),
                    state: DraftState::Running,
                    proposal_id: None,
                    start: None,
                }
            }
            Err(error) => return Err(error.into()),
        };
        Ok(Self {
            project: project.into(),
            iterations: read_all(&directory)?,
            directory,
            record,
            lock,
        })
    }

    pub fn start(
        project: &Path,
        id: &str,
        request: &str,
        setup: Option<Setup>,
        budget: DraftBudget,
    ) -> Result<Self, SolveError> {
        if request.trim().is_empty() {
            return Err(refused("Say in words what the part must do."));
        }
        let directory = Self::directory(project, id)?;
        plain_directory(&folder(project))?;
        plain_directory(&directory)?;
        refuse_links(&directory)?;
        let mut draft = Self::locked(project, directory, request.trim())?;
        draft.require_running()?;
        let mut start = match draft.record.start.take() {
            Some(start) => start,
            None => {
                let design = design_of(project)?;
                Start {
                    mesh_decision: super::MeshDecision::read(project)?,
                    from_design: design.has_shape,
                    setup: design.setup(),
                    project_case: design.case,
                    part: design.part,
                    requirements: requirements(project)?,
                    budget,
                }
            }
        };
        if let Some(setup) = setup {
            match &start.setup {
                Some(locked) if *locked == setup => {}
                Some(_) if start.from_design => {
                    return Err(refused(
                        "The project already has a load case. A draft uses it as it is and cannot change it.",
                    ));
                }
                Some(_) => {
                    return Err(refused(
                        "The load case of this draft is locked. An agent cannot change a load, a support or a material after the start.",
                    ));
                }
                None => {
                    if let Some(case) = start
                        .project_case
                        .as_ref()
                        .filter(|case| **case != setup.case)
                    {
                        return Err(refused(format!(
                            "The project already has a load case, and this one is different. Give the case of the project without a change, and say where its loads and supports act: {case}"
                        )));
                    }
                    setup.parsed()?;
                    start.setup = Some(setup);
                }
            }
        }
        draft.record.start = Some(start);
        draft.save()?;
        Ok(draft)
    }

    pub(super) fn save(&self) -> Result<(), SolveError> {
        let bytes = serde_json::to_vec_pretty(&self.record).map_err(io::Error::other)?;
        write_atomic(&self.directory.join(RECORD), &bytes)?;
        Ok(())
    }

    fn stop_requested(&self) -> bool {
        self.directory.join(STOP).exists()
    }

    pub(super) fn require_running(&mut self) -> Result<(), SolveError> {
        if self.lock.is_none() {
            return Err(refused("This draft was opened only to read it."));
        }
        if let Some(start) = &self.record.start
            && start.mesh_decision != super::MeshDecision::read(&self.project)?
        {
            self.record.state = DraftState::Stopped;
            self.save()?;
            return Err(refused(
                "The project mesh decision changed after this draft started. Start a new draft.",
            ));
        }
        if self.record.state == DraftState::Running && self.stop_requested() {
            self.record.state = DraftState::Stopped;
            self.save()?;
        }
        match self.record.state {
            DraftState::Running => Ok(()),
            DraftState::Stopped => Err(refused("The engineer stopped this draft.")),
            DraftState::Finished => Err(refused(
                "This draft is finished. Its proposal waits for the engineer.",
            )),
        }
    }

    pub(super) fn started(&self) -> Result<&Start, SolveError> {
        self.record
            .start
            .as_ref()
            .ok_or_else(|| refused("Start the draft first."))
    }

    pub(super) fn accept_added_requirements(&mut self) -> Result<(), SolveError> {
        let now = requirements(&self.project)?;
        let start = self
            .record
            .start
            .as_mut()
            .ok_or_else(|| refused("Start the draft first."))?;
        if let Some(changed) = start.requirements.iter().find(|old| !now.contains(old)) {
            return Err(refused(format!(
                "{} changed in the project after this draft started. Start a new draft.",
                changed.id
            )));
        }
        if now.len() > start.requirements.len() {
            start.requirements = now;
            self.save()?;
        }
        Ok(())
    }

    pub fn files(&self, iteration: usize) -> PathBuf {
        self.directory.join(iteration.to_string())
    }

    pub fn solve_ms(&self) -> u64 {
        self.iterations
            .iter()
            .fold(0u64, |total, iteration| {
                total.saturating_add(iteration.solve_ms)
            })
            .max(self.record.charged_ms.unwrap_or_default())
    }

    pub fn edit(
        &mut self,
        change: &Change,
        docker: &Docker,
        limits: SolveLimits,
        token: &CancellationToken,
    ) -> Result<Outcome, SolveError> {
        self.require_running()?;
        self.accept_added_requirements()?;
        let start = self.started()?.clone();
        let accuracy = start.accuracy(change)?;
        let part = change.apply(&self.iterations, &start.part)?;
        if self.iterations.len() >= start.budget.iterations {
            return Err(refused(format!(
                "The budget of {} iterations is used up.",
                start.budget.iterations
            )));
        }
        let remaining = Duration::from_millis(start.budget.solve_ms)
            .saturating_sub(Duration::from_millis(self.solve_ms()));
        if change.solve && remaining.is_zero() {
            return Err(refused(format!(
                "The solve budget of {} s is used up.",
                start.budget.solve_ms / 1000
            )));
        }
        if change.solve && start.setup.is_none() {
            return Err(refused(
                "This draft has no load case yet. Give one when you start the draft.",
            ));
        }
        let work = tempfile::Builder::new()
            .prefix(WORK_PREFIX)
            .tempdir_in(&self.directory)?;
        let limits = SolveLimits {
            wall_time: if change.solve {
                limits.wall_time.min(remaining)
            } else {
                limits.wall_time
            },
            ..limits
        };
        let base = Base::of(&self.directory, &self.iterations, change.undo)?;
        let used = self.solve_ms();
        if change.solve {
            let reserved = u64::try_from(limits.wall_time.as_millis()).unwrap_or(u64::MAX);
            self.record.charged_ms = Some(used.saturating_add(reserved));
            self.save()?;
        }
        let clock = Instant::now();
        let made = self.until_stopped(token, |token| {
            make(
                &part,
                change,
                &start,
                base.as_ref(),
                docker,
                work.path(),
                limits,
                token,
            )
        });
        let solve_ms = if change.solve {
            let elapsed = u64::try_from(clock.elapsed().as_millis())
                .unwrap_or(u64::MAX)
                .max(1);
            self.record.charged_ms = Some(used.saturating_add(elapsed));
            self.save()?;
            elapsed
        } else {
            0
        };
        self.require_running()?;
        let (mut result, solved) = match made {
            Ok(made) => made,
            Err(error) if belongs_to_the_part(&error) => (
                json!({
                    "error": error.to_string(),
                    "features": part.features.iter().map(|feature| &feature.name).collect::<Vec<_>>(),
                    "solved": false,
                    "meets_requirements": false,
                }),
                None,
            ),
            Err(error) => return Err(error),
        };
        if change.solve {
            result["asked"] = json!({"mesh_size_mm": change.mesh_size_mm, "accuracy": accuracy, "edges_per_turn":change.edges_per_turn});
        }
        let index = self.iterations.len();
        if read_all(&self.directory)?.len() != index {
            return Err(refused(
                "The engineer changed the draft while this change was built. Read the draft again.",
            ));
        }
        let directory = self.directory.join(index.to_string());
        if directory.symlink_metadata().is_ok() {
            fs::remove_dir_all(&directory)?;
        }
        fs::rename(work.keep(), &directory)?;
        let iteration = Iteration {
            part,
            reason: change.reason.trim().into(),
            result,
            solve_ms,
        };
        record(
            &self.directory,
            iteration.clone(),
            start.budget.iterations,
            start.budget.solve_ms,
        )?;
        self.iterations.push(iteration.clone());
        Ok(Outcome {
            index,
            iteration,
            directory,
            solved,
        })
    }

    fn until_stopped<T>(
        &self,
        token: &CancellationToken,
        work: impl FnOnce(&CancellationToken) -> Result<T, SolveError>,
    ) -> Result<T, SolveError> {
        let inner = CancellationToken::default();
        let (done, waiting) = std::sync::mpsc::channel::<()>();
        std::thread::scope(|scope| {
            let inner = &inner;
            scope.spawn(move || {
                while waiting.recv_timeout(POLL) == Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                {
                    if token.is_cancelled() || self.stop_requested() {
                        inner.cancel();
                    }
                }
            });
            let result = if token.is_cancelled() || self.stop_requested() {
                Err(SolveError::Cancelled)
            } else {
                work(inner)
            };
            drop(done);
            result
        })
    }
}

fn belongs_to_the_part(error: &SolveError) -> bool {
    match error {
        SolveError::Geometry(_)
        | SolveError::InvalidMesh(_)
        | SolveError::MeshQuality { .. }
        | SolveError::InvalidCase(_)
        | SolveError::Case(_)
        | SolveError::Regions(_)
        | SolveError::Budget(_)
        | SolveError::WallTimeExceeded { .. }
        | SolveError::Stopped(_)
        | SolveError::Failed(_) => true,
        SolveError::Interrupted { cause, .. } => belongs_to_the_part(cause),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn make(
    part: &Part,
    change: &Change,
    start: &Start,
    base: Option<&Base>,
    docker: &Docker,
    work: &Path,
    limits: SolveLimits,
    token: &CancellationToken,
) -> Result<(Value, Option<Analysed>), SolveError> {
    let started = Instant::now();
    let built = part.build(docker, work, build_limits(limits), token)?;
    let document = &built.geometry.document;
    fs::write(work.join("geometry.json"), json!(document).to_string())?;
    fs::write(
        work.join("view.json"),
        serde_json::to_vec(&built.geometry.view).map_err(io::Error::other)?,
    )?;
    fs::write(work.join("shape.step"), &built.geometry.shape)?;
    fs::write(
        work.join("names.json"),
        json!(BuiltNames {
            source_sha256: built.source_sha256.clone(),
            packages: built.geometry.packages.clone(),
            regions: built.regions.clone(),
            origins: built.origins.clone(),
        })
        .to_string(),
    )?;
    let faces = match &start.setup {
        None => None,
        Some(setup) => Some((
            setup,
            setup.find_faces(document).map_err(|error| match base {
                Some(base) => base.explain(setup, &built, error),
                None => error,
            })?,
        )),
    };
    let kept = base
        .map(|base| base.keep(change, part, &built))
        .transpose()?;
    let mut result = json!({
        "features": part.features.iter().map(|feature| &feature.name).collect::<Vec<_>>(),
        "solved": false,
        "meets_requirements": false,
        "volume_mm3": document.bodies.iter().filter_map(|body| body.volume_m3).sum::<f64>() * 1e9,
        "bodies": document.bodies.len(),
        "size_mm": size_mm(document),
        "shortest_edge": analysis::shortest_edge(&built),
    });
    if let Some(kept) = kept {
        result["region_state"] = json!(kept.states);
        if !kept.assigned.is_empty() {
            result["regions_assigned"] = json!(kept.assigned);
        }
    }
    let Some((setup, faces)) = faces else {
        result["regions"] = json!(built.regions);
        return Ok((result, None));
    };
    let mut regions = built.regions.clone();
    regions.extend(faces.clone());
    result["regions"] = json!(regions);
    let case = setup.parsed()?;
    let mass = analysis::mass_kg(document, &case)?;
    result["mass"] = json!(mass);
    if !change.solve {
        describe(
            &mut result,
            &analysis::judge(&start.requirements, mass, None)?,
            start,
        );
        return Ok((result, None));
    }
    let solved = Analysis {
        docker,
        directory: work,
        built: &built,
        faces: &faces,
        setup,
        requirements: &start.requirements,
        edges_per_turn: change.edges_per_turn,
        limits,
        started,
        token,
    }
    .run(change.mesh_size_mm, start.accuracy(change)?)?;
    for (name, text) in &solved.files {
        fs::write(work.join(name), text)?;
    }
    fs::write(
        work.join("evidence.json"),
        json!({
            "evidence": solved.evidence,
            "verification_report": solved.result.verification_report,
        })
        .to_string(),
    )?;
    result["solved"] = json!(true);
    result["worst"] = json!(solved.worst);
    result["place"] = json!(solved.worst.at_mm);
    result["mesh"] = json!({"size_mm": solved.mesh_size_mm, "cells": solved.cells,"local":solved.sampling,"refined_places":solved.refined_places.len()});
    if let Some(repaired) = solved.repaired_cells {
        result["mesh"]["repaired_cells"] = json!(repaired);
    }
    if let Some(straight) = solved.straight_edges {
        result["mesh"]["straight_edges"] = json!(straight);
    }
    if let Some(check) = &solved.mesh_check {
        result["mesh"]["check"] = json!(check);
    }
    result["failed_checks"] = json!(solved.failed_checks);
    describe(&mut result, &solved.judged, start);
    Ok((result, Some(solved)))
}

fn describe(result: &mut Value, judged: &[Judged], start: &Start) {
    result["requirements"] = json!(judged);
    let check = &result["mesh"]["check"];
    let obstacle = obstacle(result).or_else(|| {
        (!check.is_null() && check["reached"]!=true && start.waiver().is_none()).then(||format!(
            "The requested accuracy was not reached. {} Compare this result with another mesh of the same part.",
            check["reason"].as_str().unwrap_or_default()
        ))
    });
    result["meets_requirements"] = json!(
        obstacle.is_none()
            && !judged.is_empty()
            && judged.len() == start.requirements.len()
            && judged.iter().all(|judged| judged.margin >= 0.)
    );
    if let Some(obstacle) = obstacle {
        result["not_ready"] = json!(obstacle);
    }
    if let Some(worst) = judged.iter().min_by(|a, b| a.margin.total_cmp(&b.margin)) {
        result["requirement"] = json!(worst.id);
        result["value"] = json!(worst.value);
        result["limit"] = json!(worst.allowed);
        result["margin"] = json!(worst.margin);
    }
}

fn size_mm(document: &crate::GeometryDocument) -> [f64; 3] {
    let mut low = [f64::INFINITY; 3];
    let mut high = [f64::NEG_INFINITY; 3];
    for body in &document.bodies {
        for axis in 0..3 {
            low[axis] = low[axis].min(body.bounds.minimum_m[axis]);
            high[axis] = high[axis].max(body.bounds.maximum_m[axis]);
        }
    }
    std::array::from_fn(|axis| (high[axis] - low[axis]) * 1e3)
}

fn build_limits(admitted: SolveLimits) -> SolveLimits {
    let geometry = GEOMETRY_GRANT.limits(WallTime::DEFAULT);
    SolveLimits {
        wall_time: admitted.wall_time.min(geometry.wall_time),
        cores: admitted.cores.min(geometry.cores),
        memory_bytes: admitted.memory_bytes.min(geometry.memory_bytes),
        disk_bytes: admitted.disk_bytes.min(geometry.disk_bytes),
    }
}

#[cfg(test)]
mod admission_tests {
    use super::*;
    use std::num::NonZeroU64;

    #[test]
    fn build_stays_inside_the_reserved_solve_grant() {
        let admitted = SolveLimits {
            wall_time: Duration::from_secs(3),
            memory_bytes: NonZeroU64::new(128 << 20).unwrap(),
            disk_bytes: NonZeroU64::new(64 << 20).unwrap(),
            ..SolveLimits::DEFAULT
        };
        let build = build_limits(admitted);
        assert!(build.disk_bytes <= admitted.disk_bytes);
        assert!(build.memory_bytes <= admitted.memory_bytes);
        assert!(build.wall_time <= admitted.wall_time);
        assert!(build.cores <= admitted.cores);
        let generous = build_limits(SolveLimits {
            memory_bytes: NonZeroU64::MAX,
            disk_bytes: NonZeroU64::MAX,
            ..SolveLimits::DEFAULT
        });
        assert_eq!(generous.memory_bytes, GEOMETRY_GRANT.memory_bytes);
        assert_eq!(generous.disk_bytes, GEOMETRY_GRANT.disk_bytes);
    }
}
