use crate::{
    ChangeKind, ChangeState, Docker, GMSH_IMAGE, GeometryDocument, GeometryJob, GeometryLimits,
    MEMORY_BYTES, MeshJob, MeshQuality, MeshResult, SolveError, SolveLimits, WallTime,
    docker::Staging,
    geometry::{cross, norm, subtract},
    gmsh::read_bounded,
    mesh::tetrahedron_volume,
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    num::NonZeroU64,
    path::{Path, PathBuf},
    time::Instant,
};

const REPORT_VERSION: u32 = 2;
mod solids;
use solids::SolidResult;

const CELL_BUDGET: u64 = 500_000;

fn initial_cell_target(limits: &B29Limits) -> u64 {
    const IMPORT_RESERVE_BYTES: u64 = 64 * 1024 * 1024;
    const BYTES_PER_QUADRATIC_CELL: u64 = 20 * 1024;
    const CELLS_PER_SECOND: u64 = 800;
    let memory_cells = limits
        .memory_limit_bytes
        .saturating_sub(IMPORT_RESERVE_BYTES)
        / BYTES_PER_QUADRATIC_CELL;
    let time_cells = limits.wall_time_limit_secs.saturating_mul(CELLS_PER_SECOND);
    memory_cells.min(time_cells).clamp(1, CELL_BUDGET)
}

const MAX_STEP_BYTES: u64 = 16 * 1024 * 1024;
pub const DEFAULT_B29_WALL_TIME_SECS: u64 = 30;
pub const DEFAULT_B29_VOLUME_DEVIATION: f64 = 0.02;
pub const DEFAULT_B29_AREA_DEVIATION: f64 = 0.05;
pub const DEFAULT_B29_MIN_SCALED_JACOBIAN: f64 = 0.05;
pub const DEFAULT_B29_MAX_ASPECT_RATIO: f64 = 50.0;
pub const DEFAULT_B29_TARGET_PASS_RATE: f64 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct B29Limits {
    pub minimum_scaled_jacobian: f64,
    pub maximum_aspect_ratio: f64,
    pub max_volume_relative_deviation: f64,
    pub max_area_relative_deviation: f64,
    pub wall_time_limit_secs: u64,
    pub memory_limit_bytes: u64,
    pub target_pass_rate: f64,
}

impl Default for B29Limits {
    fn default() -> Self {
        Self {
            minimum_scaled_jacobian: DEFAULT_B29_MIN_SCALED_JACOBIAN,
            maximum_aspect_ratio: DEFAULT_B29_MAX_ASPECT_RATIO,
            max_volume_relative_deviation: DEFAULT_B29_VOLUME_DEVIATION,
            max_area_relative_deviation: DEFAULT_B29_AREA_DEVIATION,
            wall_time_limit_secs: DEFAULT_B29_WALL_TIME_SECS,
            memory_limit_bytes: MEMORY_BYTES * 2,
            target_pass_rate: DEFAULT_B29_TARGET_PASS_RATE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum B29FailureOwner {
    Service,
    Mesher,
    Corpus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum B29FailureCause {
    InvalidStepHeader,
    FileTooLarge,
    StepImportError,
    NoSolidVolume,
    InvalidGeometryMeasure,
    CellBudgetExceeded,
    MeshGenerationError,
    MeshQualityLimit,
    VolumeDeviationExceeded,
    AreaDeviationExceeded,
    WallTimeExceeded,
    MemoryBudgetExceeded,
    ContainerError,
}

impl B29FailureCause {
    fn classify_error(self, error: &SolveError) -> Self {
        match error {
            SolveError::WallTimeExceeded { .. } => Self::WallTimeExceeded,
            SolveError::Budget(detail) if detail.contains("memory") => Self::MemoryBudgetExceeded,
            SolveError::Unavailable(_) => Self::ContainerError,
            SolveError::Interrupted { cause, .. } => self.classify_error(cause),
            _ => self,
        }
    }

    pub const fn owner(self) -> B29FailureOwner {
        match self {
            Self::InvalidStepHeader | Self::FileTooLarge => B29FailureOwner::Corpus,
            Self::StepImportError | Self::NoSolidVolume | Self::InvalidGeometryMeasure => {
                B29FailureOwner::Service
            }
            Self::CellBudgetExceeded
            | Self::MeshGenerationError
            | Self::MeshQualityLimit
            | Self::VolumeDeviationExceeded
            | Self::AreaDeviationExceeded
            | Self::WallTimeExceeded
            | Self::MemoryBudgetExceeded
            | Self::ContainerError => B29FailureOwner::Mesher,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct B29Simplification {
    pub kind: String,
    pub description: String,
    pub count: usize,
    pub volume_delta_m3: f64,
    pub area_delta_m2: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct B29Metrics {
    pub solid_count: usize,
    pub surface_count: usize,
    pub node_count: usize,
    pub tet_count: usize,
    pub surface_tri_count: usize,
    pub inverted_elements: usize,
    pub source_volume_m3: f64,
    pub mesh_volume_m3: f64,
    pub volume_relative_deviation: f64,
    pub source_area_m2: f64,
    pub mesh_area_m2: f64,
    pub area_relative_deviation: f64,
    pub minimum_tet_volume_m3: Option<f64>,
    pub minimum_scaled_jacobian: Option<f64>,
    pub maximum_aspect_ratio: Option<f64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct B29StageTimes {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<B29MeshOperation>,
    pub read_ms: Option<u64>,
    pub apply_ms: Option<u64>,
    pub plan_ms: Option<u64>,
    pub mesh_ms: Option<u64>,
    pub retry_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct B29MeshOperation {
    pub stage: String,
    pub elapsed_ms: u64,
    pub cells: u64,
    pub retry: bool,
}

impl B29StageTimes {
    fn capture(&mut self, log: &str, retry: bool) {
        for line in log.lines() {
            let words = line.split_whitespace().collect::<Vec<_>>();
            if let ["isogaze_mesh_stage", stage, ms, count] = words.as_slice()
                && let (Ok(elapsed_ms), Ok(cells)) = (ms.parse(), count.parse())
            {
                self.operations.push(B29MeshOperation {
                    stage: (*stage).into(),
                    elapsed_ms,
                    cells,
                    retry,
                });
            }
        }
    }
}

fn timed<T>(slot: &mut Option<u64>, run: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let result = run();
    *slot = Some(
        slot.unwrap_or_default()
            .saturating_add(started.elapsed().as_millis() as u64),
    );
    result
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct B29FileResult {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
    pub passed: bool,
    pub mesh_limits_met: bool,
    pub volume_within_deviation: bool,
    pub area_within_deviation: bool,
    pub simplifications: Vec<B29Simplification>,
    #[serde(default)]
    pub refinement_attempted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refinement_blocked: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_metrics: Option<B29Metrics>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused_repair: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skipped_changes: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<B29Metrics>,
    #[serde(default)]
    pub stages: B29StageTimes,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub solid_results: Vec<SolidResult>,
    pub wall_ms: u64,
    pub compute_wall_ms: Option<u64>,
    pub peak_memory_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_cause: Option<B29FailureCause>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_owner: Option<B29FailureOwner>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct B29FailureGroup {
    pub cause: B29FailureCause,
    pub owner: B29FailureOwner,
    pub count: usize,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct B29Summary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub pass_rate: f64,
    pub target_pass_rate: f64,
    pub meets_target: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct B29Comparison {
    pub primary_secs: u64,
    pub primary_pass_rate: f64,
    pub secondary_secs: u64,
    pub secondary_pass_rate: f64,
    pub secondary_passed: usize,
    pub total: usize,
    pub timeout_retries: Vec<B29FileResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct B29Report {
    pub schema_version: u32,
    pub folder: String,
    pub image: String,
    pub limits: B29Limits,
    pub summary: B29Summary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<B29Comparison>,
    pub failures_by_cause: Vec<B29FailureGroup>,
    pub files: Vec<B29FileResult>,
}

#[derive(Debug, Clone, Default)]
pub struct B29Options {
    pub limits: B29Limits,
    pub secondary_wall_time_secs: Option<u64>,
    pub offset: usize,
    pub limit: Option<usize>,
    pub only: Option<String>,
}

pub fn discover_step_files(folder: &Path) -> Result<Vec<PathBuf>, SolveError> {
    if !folder.is_dir() {
        return Err(SolveError::InvalidMesh(format!(
            "{} is not a folder",
            folder.display()
        )));
    }
    let mut files = Vec::new();
    collect_step_files(folder, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_step_files(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), SolveError> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_step_files(&path, out)?;
        } else if kind.is_file() && is_step_file(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn is_step_file(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"))
}

pub fn build_report(folder: &Path, limits: B29Limits, files: Vec<B29FileResult>) -> B29Report {
    let total = files.len();
    let passed = files.iter().filter(|file| file.passed).count();
    let failed = total.saturating_sub(passed);
    let pass_rate = if total == 0 {
        0.0
    } else {
        passed as f64 / total as f64
    };
    let mut grouped: BTreeMap<B29FailureCause, Vec<String>> = BTreeMap::new();
    for file in &files {
        if let Some(cause) = file.failure_cause {
            grouped.entry(cause).or_default().push(file.path.clone());
        }
    }
    let mut failures_by_cause: Vec<B29FailureGroup> = grouped
        .into_iter()
        .map(|(cause, paths)| B29FailureGroup {
            cause,
            owner: cause.owner(),
            count: paths.len(),
            files: paths,
        })
        .collect();
    failures_by_cause.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.cause.cmp(&right.cause))
    });
    B29Report {
        schema_version: REPORT_VERSION,
        comparison: None,
        folder: folder.display().to_string(),
        image: GMSH_IMAGE.into(),
        limits,
        summary: B29Summary {
            total,
            passed,
            failed,
            pass_rate,
            target_pass_rate: limits.target_pass_rate,
            meets_target: total > 0 && pass_rate >= limits.target_pass_rate,
        },
        failures_by_cause,
        files,
    }
}

pub fn evaluate_metrics(
    metrics: &B29Metrics,
    limits: B29Limits,
) -> (bool, bool, bool, Option<(B29FailureCause, String)>) {
    let mesh_limits_met = metrics.tet_count > 0
        && metrics.inverted_elements == 0
        && metrics
            .minimum_scaled_jacobian
            .is_some_and(|sj| sj.is_finite() && sj >= limits.minimum_scaled_jacobian)
        && metrics
            .maximum_aspect_ratio
            .is_some_and(|ar| ar.is_finite() && ar <= limits.maximum_aspect_ratio);
    let volume_within_deviation = metrics.volume_relative_deviation.is_finite()
        && metrics.volume_relative_deviation <= limits.max_volume_relative_deviation;
    let area_within_deviation = metrics.area_relative_deviation.is_finite()
        && metrics.area_relative_deviation <= limits.max_area_relative_deviation;

    let failure = if !mesh_limits_met {
        Some((
            B29FailureCause::MeshQualityLimit,
            format!(
                "mesh quality outside limits (inverted={}, min_scaled_jacobian={:?} vs {}, max_aspect_ratio={:?} vs {})",
                metrics.inverted_elements,
                metrics.minimum_scaled_jacobian,
                limits.minimum_scaled_jacobian,
                metrics.maximum_aspect_ratio,
                limits.maximum_aspect_ratio
            ),
        ))
    } else if !volume_within_deviation {
        Some((
            B29FailureCause::VolumeDeviationExceeded,
            format!(
                "volume relative deviation {:.4} exceeds declared limit {:.4}",
                metrics.volume_relative_deviation, limits.max_volume_relative_deviation
            ),
        ))
    } else if !area_within_deviation {
        Some((
            B29FailureCause::AreaDeviationExceeded,
            format!(
                "area relative deviation {:.4} exceeds declared limit {:.4}",
                metrics.area_relative_deviation, limits.max_area_relative_deviation
            ),
        ))
    } else {
        None
    };

    (
        mesh_limits_met,
        volume_within_deviation,
        area_within_deviation,
        failure,
    )
}

fn compare_deadlines(
    report: &B29Report,
    seconds: u64,
    timeout_retries: Vec<B29FileResult>,
) -> B29Comparison {
    let total = report.summary.total;
    let secondary_passed =
        report.summary.passed + timeout_retries.iter().filter(|file| file.passed).count();
    B29Comparison {
        primary_secs: report.limits.wall_time_limit_secs,
        primary_pass_rate: report.summary.pass_rate,
        secondary_secs: seconds,
        secondary_pass_rate: if total == 0 {
            0.
        } else {
            secondary_passed as f64 / total as f64
        },
        secondary_passed,
        total,
        timeout_retries,
    }
}

impl Docker {
    pub fn run_b29_folder(
        &self,
        folder: &Path,
        staging_root: &Path,
        options: &B29Options,
        cancellation: &CancellationToken,
        mut progress: impl FnMut(&B29FileResult),
    ) -> Result<B29Report, SolveError> {
        if let Some(seconds) = options.secondary_wall_time_secs {
            if seconds <= options.limits.wall_time_limit_secs {
                return Err(SolveError::InvalidMesh(
                    "The comparison deadline must exceed the primary deadline".into(),
                ));
            }
            WallTime::from_seconds(seconds)?;
        }
        self.discover_gmsh(cancellation)?;
        let discovered = discover_step_files(folder)?;
        let filtered: Vec<PathBuf> = discovered
            .into_iter()
            .filter(|path| {
                options.only.as_ref().is_none_or(|needle| {
                    path.strip_prefix(folder)
                        .unwrap_or(path)
                        .to_string_lossy()
                        .contains(needle)
                })
            })
            .skip(options.offset)
            .take(options.limit.unwrap_or(usize::MAX))
            .collect();

        let mut results = Vec::with_capacity(filtered.len());
        for path in filtered {
            if cancellation.is_cancelled() {
                return Err(SolveError::Cancelled);
            }
            let relative = path
                .strip_prefix(folder)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let outcome =
                self.check_b29_file(&path, &relative, staging_root, options.limits, cancellation)?;
            progress(&outcome);
            results.push(outcome);
        }
        let mut report = build_report(folder, options.limits, results);
        if let Some(seconds) = options.secondary_wall_time_secs {
            let extended = B29Limits {
                wall_time_limit_secs: seconds,
                ..options.limits
            };
            let mut timeout_retries = Vec::new();
            for file in &report.files {
                if file.failure_cause != Some(B29FailureCause::WallTimeExceeded) {
                    continue;
                }
                if cancellation.is_cancelled() {
                    return Err(SolveError::Cancelled);
                }
                let repeated = self.check_b29_file(
                    &folder.join(&file.path),
                    &file.path,
                    staging_root,
                    extended,
                    cancellation,
                )?;
                if repeated.sha256 != file.sha256 {
                    return Err(SolveError::InvalidMesh(format!(
                        "{} changed between deadline measurements",
                        file.path
                    )));
                }
                timeout_retries.push(repeated);
            }
            report.comparison = Some(compare_deadlines(&report, seconds, timeout_retries));
        }
        Ok(report)
    }

    fn check_b29_file(
        &self,
        path: &Path,
        relative: &str,
        staging_root: &Path,
        limits: B29Limits,
        cancellation: &CancellationToken,
    ) -> Result<B29FileResult, SolveError> {
        let started = Instant::now();
        let metadata = fs::metadata(path)?;
        let file_bytes = metadata.len();
        if file_bytes > MAX_STEP_BYTES {
            return Ok(failed_file(
                relative,
                String::new(),
                file_bytes,
                started.elapsed().as_millis() as u64,
                None,
                None,
                B29FailureCause::FileTooLarge,
                format!("file is {file_bytes} bytes, above the {MAX_STEP_BYTES} byte limit"),
            ));
        }
        let bytes = read_bounded(path, MAX_STEP_BYTES)?;
        let digest = sha256_bytes(&bytes);
        if !bytes.trim_ascii_start().starts_with(b"ISO-10303-21;") {
            return Ok(failed_file(
                relative,
                digest,
                file_bytes,
                started.elapsed().as_millis() as u64,
                None,
                None,
                B29FailureCause::InvalidStepHeader,
                "file lacks ISO-10303-21 header".into(),
            ));
        }

        let mut remaining = SolveLimits::from(WallTime::from_seconds(limits.wall_time_limit_secs)?);
        remaining.memory_bytes = NonZeroU64::new(limits.memory_limit_bytes)
            .ok_or_else(|| SolveError::Budget("B29 needs a positive memory limit".into()))?;
        let deadline = remaining.wall_time;
        let budget = || {
            let wall_time = deadline
                .checked_sub(started.elapsed())
                .filter(|time| !time.is_zero())
                .ok_or(SolveError::WallTimeExceeded {
                    seconds: deadline.as_secs_f64(),
                })?;
            Ok::<_, SolveError>(SolveLimits {
                wall_time,
                ..remaining
            })
        };
        let mut cause = B29FailureCause::StepImportError;
        let mut simplifications = Vec::new();
        let mut peak_memory_bytes = None;
        let mut refinement_attempted = false;
        let mut refinement_blocked = None;
        let mut initial_metrics = None;
        let mut refused_repair = None;
        let mut skipped_changes = BTreeMap::new();
        let mut compute_wall_ms = None;
        let mut stages = B29StageTimes::default();
        let mut solid_results = Vec::new();
        let attempt = (|| {
            let geometry_limits = GeometryLimits {
                small_edge_m: Some(1e-6),
                sliver_width_m: Some(1e-6),
                gap_m: Some(1e-6),
                ..GeometryLimits::default()
            };
            let mut read = timed(&mut stages.read_ms, || {
                self.geometry(
                    &GeometryJob::read(path, geometry_limits)?.with_solids(),
                    staging_root,
                    budget()?,
                    cancellation,
                )
            })?;
            peak_memory_bytes = read.container_peak_bytes;
            if read.document.source.sha256 != digest {
                return Err(SolveError::Geometry("STEP changed during import".into()));
            }
            let source_volume_m3 = read
                .document
                .bodies
                .iter()
                .filter_map(|body| body.volume_m3)
                .sum::<f64>();
            let source_area_m2 = read
                .document
                .bodies
                .iter()
                .map(|body| body.area_m2)
                .sum::<f64>();
            if source_volume_m3 <= 0. || source_area_m2 <= 0. {
                cause = B29FailureCause::NoSolidVolume;
                return Err(SolveError::Geometry("No measurable closed volume".into()));
            }
            let decisions = read
                .document
                .changes
                .iter()
                .map(|change| {
                    let state = match change.kind {
                        ChangeKind::CloseGap
                        | ChangeKind::RemoveDuplicateFace
                        | ChangeKind::RemoveSmallEdge
                        | ChangeKind::RemoveSliverFace => ChangeState::Accepted,
                        _ => ChangeState::Refused,
                    };
                    (change.id.clone(), state)
                })
                .collect::<BTreeMap<_, _>>();
            if decisions
                .values()
                .any(|state| *state == ChangeState::Accepted)
            {
                let apply = GeometryJob::apply(path, &read.document, &decisions, geometry_limits)?
                    .skipping_impossible_changes()
                    .with_solids();
                match timed(&mut stages.apply_ms, || {
                    self.geometry(&apply, staging_root, budget()?, cancellation)
                }) {
                    Ok(repaired) => {
                        peak_memory_bytes = peak_memory_bytes.max(repaired.container_peak_bytes);
                        read = repaired;
                    }
                    Err(SolveError::Geometry(reason))
                        if read
                            .document
                            .bodies
                            .iter()
                            .all(|body| body.kind == crate::BodyKind::Solid) =>
                    {
                        refused_repair = Some(reason);
                    }
                    Err(error) => return Err(error),
                }
                for change in &read.document.changes {
                    if change.state == ChangeState::Skipped {
                        let reason = change.skipped.as_deref().ok_or_else(|| {
                            SolveError::Geometry("Missing skipped repair reason".into())
                        })?;
                        skipped_changes.insert(change.id.to_string(), reason.to_owned());
                    }
                    if change.state == ChangeState::Accepted {
                        let effect = change.effect.as_ref().ok_or_else(|| {
                            SolveError::Geometry("Missing repair measurements".into())
                        })?;
                        simplifications.push(B29Simplification {
                            kind: format!("{:?}", change.kind),
                            description: format!(
                                "{}: {} ({} m)",
                                change.id, change.reason, change.size_m
                            ),
                            count: 1,
                            volume_delta_m3: effect.volume_after_m3.unwrap_or_default()
                                - effect.volume_before_m3.unwrap_or_default(),
                            area_delta_m2: effect.area_after_m2 - effect.area_before_m2,
                        });
                    }
                }
            }
            let document = &read.document;
            let target = document
                .bodies
                .iter()
                .map(|body| norm(subtract(body.bounds.maximum_m, body.bounds.minimum_m)))
                .fold(0.0, f64::max)
                / 8.;
            cause = B29FailureCause::CellBudgetExceeded;
            let mut first_target = initial_cell_target(&limits);
            let plan = timed(&mut stages.plan_ms, || {
                let initial = document.plan_size(target, &[], first_target)?;
                let limited = initial.bodies.iter().any(|body| {
                    body.curved_faces
                        .iter()
                        .any(|face| face.size_m > face.target_m)
                });
                if limited && initial.bodies.len() == 1 {
                    first_target = first_target.saturating_mul(4).min(90_000).min(CELL_BUDGET);
                    return document.plan_size(target, &[], first_target);
                }
                Ok(initial)
            })?;
            for sizing in &plan.bodies {
                let relaxed = sizing
                    .curved_faces
                    .iter()
                    .filter(|face| face.size_m > face.target_m)
                    .count();
                if sizing.size_m > sizing.target_m || relaxed > 0 {
                    simplifications.push(B29Simplification {
                        kind: "MeshSizing".into(),
                        description: format!(
                            "{}: bulk {} to {} m, {} curved faces coarsened for a first target of {first_target} cells",
                            sizing.body.0, sizing.target_m, sizing.size_m, relaxed
                        ),
                        count: 1,
                        volume_delta_m3: 0.,
                        area_delta_m2: 0.,
                    });
                }
            }
            cause = B29FailureCause::MeshGenerationError;
            let mut remaining = CELL_BUDGET;
            let mut covered = std::collections::BTreeSet::new();
            for solid in &read.solids {
                let bodies = solid
                    .uses
                    .iter()
                    .map(|instance| instance.body.0.clone())
                    .collect::<Vec<_>>();
                let copies = bodies.len() as u64;
                if copies == 0
                    || !bodies.iter().all(|id| covered.insert(id.clone()))
                    || sha256_bytes(&solid.step) != solid.sha256
                {
                    return Err(SolveError::Geometry("Invalid solid export".into()));
                }
                let sizing = plan
                    .bodies
                    .iter()
                    .filter(|entry| bodies.contains(&entry.body.0))
                    .min_by(|a, b| a.size_m.total_cmp(&b.size_m))
                    .ok_or_else(|| SolveError::Geometry("Unknown solid".into()))?;
                let body = document
                    .bodies
                    .iter()
                    .find(|item| item.id == sizing.body)
                    .ok_or_else(|| SolveError::Geometry("Missing body".into()))?;
                let source_volume_m3 = body
                    .volume_m3
                    .ok_or_else(|| SolveError::Geometry("Missing volume".into()))?;
                let source_area_m2 = body.area_m2;
                let allowance = remaining / copies;
                let attempt = (|| {
                    let staging = Staging::new(staging_root, "isogaze-b29-")?;
                    let name = PathBuf::from("geometry.step");
                    fs::write(staging.input().join(&name), &solid.step)?;
                    let mut request = document.tetra_request(name, &plan)?;
                    request.boundaries.clear();
                    request.region_sizes_m.clear();
                    let small_body = sizing.size_m > sizing.target_m
                        && source_volume_m3 < 100. * sizing.target_m.powi(3);
                    let bulk = if small_body {
                        sizing.target_m
                    } else {
                        sizing.size_m
                    };
                    request.maximum_size_m = bulk;
                    let smallest = sizing
                        .curved_faces
                        .iter()
                        .map(|face| face.size_m)
                        .fold(bulk, f64::min);
                    request.edges_per_turn = (smallest < bulk || small_body).then_some(24);
                    request.volumes = vec![crate::VolumeSelection {
                        name: "solids".into(),
                        select: crate::VolumeSelector::Remaining {},
                    }];
                    let mut job = MeshJob::new(request, &staging.input())?;
                    let floor = if small_body { smallest / 4. } else { smallest };
                    if floor < smallest || bulk < sizing.size_m {
                        simplifications.push(B29Simplification {
                            kind: "SurfaceSizing".into(),
                            description: format!(
                                "{}: solid uses bulk {bulk} m and a curved surface floor of {floor} m",
                                sizing.body.0
                            ),
                            count: copies as usize,
                            volume_delta_m3: 0.,
                            area_delta_m2: 0.,
                        });
                    }
                    job.size_floor_m = Some(floor);
                    job.cell_limit = Some(allowance);
                    job.solid_quality =
                        Some([limits.minimum_scaled_jacobian, limits.maximum_aspect_ratio]);
                    let first_started = Instant::now();
                    let mut result = timed(&mut stages.mesh_ms, || {
                        self.mesh(&job.stage()?, &job, staging_root, budget()?, cancellation)
                    })?;
                    stages.capture(&result.log, false);
                    peak_memory_bytes =
                        peak_memory_bytes.max(result.provenance.container_peak_bytes);
                    compute_wall_ms = Some(
                        compute_wall_ms.unwrap_or_default() + result.provenance.mesher_wall_ms,
                    );
                    if result.provenance.geometry_sha256 != solid.sha256
                        || result.mesh.cells().len() as u64 > allowance
                    {
                        return Err(SolveError::InvalidMesh(
                            "Solid digest or cell budget mismatch".into(),
                        ));
                    }
                    let initial =
                        measure_mesh(document, &result, source_volume_m3, source_area_m2)?;
                    if evaluate_metrics(&initial, limits).0 || result.worst_tetrahedron().is_none()
                    {
                        budget()?;
                        simplifications.extend(straight_edges(&result, copies));
                        return Ok(initial);
                    }
                    if budget()?.wall_time < first_started.elapsed() {
                        refinement_blocked =
                            Some("Less time remains than the first mesh used".into());
                        simplifications.extend(straight_edges(&result, copies));
                        return Ok(initial);
                    }
                    let refined = match job.refine_worst(&result, allowance) {
                        Ok(job) => job,
                        Err(SolveError::InvalidMesh(reason)) => {
                            refinement_blocked = Some(reason);
                            budget()?;
                            simplifications.extend(straight_edges(&result, copies));
                            return Ok(initial);
                        }
                        Err(error) => return Err(error),
                    };
                    refinement_attempted = true;
                    if read.solids.len() == 1 && copies == 1 {
                        initial_metrics = Some(initial);
                    }
                    drop(result);
                    result = timed(&mut stages.retry_ms, || {
                        self.mesh(
                            &refined.stage()?,
                            &refined,
                            staging_root,
                            budget()?,
                            cancellation,
                        )
                    })?;
                    stages.capture(&result.log, true);
                    peak_memory_bytes =
                        peak_memory_bytes.max(result.provenance.container_peak_bytes);
                    compute_wall_ms = Some(
                        compute_wall_ms.unwrap_or_default() + result.provenance.mesher_wall_ms,
                    );
                    if result.provenance.geometry_sha256 != solid.sha256
                        || result.mesh.cells().len() as u64 > allowance
                    {
                        return Err(SolveError::InvalidMesh(
                            "Solid digest or cell budget mismatch".into(),
                        ));
                    }
                    let metrics =
                        measure_mesh(document, &result, source_volume_m3, source_area_m2)?;
                    budget()?;
                    simplifications.extend(straight_edges(&result, copies));
                    Ok::<_, SolveError>(metrics)
                })();
                let (metrics, failure) = match attempt {
                    Ok(mut m) => {
                        m.solid_count = 1;
                        m.surface_count = solid.uses[0].faces.len();
                        remaining -= copies * m.tet_count as u64;
                        let failure = evaluate_metrics(&m, limits).3;
                        (Some(m), failure)
                    }
                    Err(SolveError::Cancelled) => return Err(SolveError::Cancelled),
                    Err(error) => (
                        None,
                        Some((cause.classify_error(&error), error.to_string())),
                    ),
                };
                solid_results.push(SolidResult {
                    bodies,
                    sha256: solid.sha256.clone(),
                    target_m: sizing.target_m,
                    size_m: sizing.size_m,
                    estimated_cells: sizing.estimated_cells,
                    metrics,
                    failure_cause: failure.as_ref().map(|(category, _)| *category),
                    error: failure.map(|(_, detail)| detail),
                });
            }
            if covered.len() != document.bodies.len() {
                return Err(SolveError::Geometry("Incomplete solid export".into()));
            }
            budget()?;
            solids::combine(&solid_results, source_volume_m3, source_area_m2)
        })();
        let wall_ms = started.elapsed().as_millis() as u64;
        let metrics = match attempt {
            Ok(metrics) => metrics,
            Err(SolveError::Cancelled) => return Err(SolveError::Cancelled),
            Err(error) => {
                let (category, detail) =
                    solids::first_failure(&solid_results).unwrap_or_else(|| {
                        let category = if started.elapsed() >= deadline {
                            B29FailureCause::WallTimeExceeded
                        } else {
                            cause.classify_error(&error)
                        };
                        (category, error.to_string())
                    });
                let mut failed = failed_file(
                    relative,
                    digest,
                    file_bytes,
                    wall_ms,
                    compute_wall_ms,
                    peak_memory_bytes,
                    category,
                    detail,
                );
                failed.stages = stages;
                failed.solid_results = solid_results;
                failed.simplifications = simplifications;
                failed.refinement_attempted = refinement_attempted;
                failed.initial_metrics = initial_metrics;
                failed.refinement_blocked = refinement_blocked;
                failed.refused_repair = refused_repair;
                failed.skipped_changes = skipped_changes;
                return Ok(failed);
            }
        };
        let (mesh_limits_met, volume_within_deviation, area_within_deviation, failure) =
            evaluate_metrics(&metrics, limits);
        let failure = solids::first_failure(&solid_results).or(failure);
        let (passed, failure_cause, failure_owner, failure_reason) = match failure {
            None => (true, None, None, None),
            Some((cause, reason)) => (false, Some(cause), Some(cause.owner()), Some(reason)),
        };

        Ok(B29FileResult {
            path: relative.into(),
            sha256: digest,
            bytes: file_bytes,
            passed,
            mesh_limits_met,
            volume_within_deviation,
            area_within_deviation,
            simplifications,
            refinement_attempted,
            initial_metrics,
            refinement_blocked,
            refused_repair,
            skipped_changes,
            metrics: Some(metrics),
            stages,
            solid_results,
            wall_ms,
            compute_wall_ms,
            peak_memory_bytes,
            failure_cause,
            failure_owner,
            failure_reason,
        })
    }
}

fn straight_edges(result: &crate::MeshResult, copies: u64) -> Option<B29Simplification> {
    let straight = result.straight_edges?;
    Some(B29Simplification {
        kind: "StraightEdges".into(),
        description: format!(
            "Curved cell edges moved towards their chord, largest move {} m. Volume and area are measured on corner nodes and do not include it",
            straight.largest_move_m
        ),
        count: straight.edges as usize * copies as usize,
        volume_delta_m3: 0.,
        area_delta_m2: 0.,
    })
}

fn measure_mesh(
    document: &GeometryDocument,
    result: &MeshResult,
    source_volume_m3: f64,
    source_area_m2: f64,
) -> Result<B29Metrics, SolveError> {
    let mesh = &result.mesh;
    let MeshQuality::Calculix(quality) = result.quality else {
        return Err(SolveError::InvalidMesh(
            "Expected a structural tetrahedral mesh".into(),
        ));
    };
    let mut mesh_volume_m3 = 0.;
    let mut minimum_volume = f64::INFINITY;
    let mut inverted_elements = 0;
    let mut minimum_scaled_jacobian = 1_f64;
    let mut maximum_aspect_ratio = 1_f64;
    for cell in mesh.cells() {
        let [a, b, c, d] = [0, 1, 2, 3].map(|index| mesh.points()[cell[index] as usize]);
        let volume = tetrahedron_volume([a, b, c, d]);
        minimum_volume = minimum_volume.min(volume);
        mesh_volume_m3 += volume.abs();
        inverted_elements += usize::from(volume <= 0.);
        let [ab, ac, ad, bc, bd, cd] =
            [(a, b), (a, c), (a, d), (b, c), (b, d), (c, d)].map(|(p, q)| norm(subtract(p, q)));
        let longest = [ab, ac, ad, bc, bd, cd].into_iter().fold(0., f64::max);
        let surface = [(a, b, c), (a, b, d), (a, c, d), (b, c, d)]
            .into_iter()
            .map(|(p, q, r)| norm(cross(subtract(q, p), subtract(r, p))) / 2.)
            .sum::<f64>();
        let corner = [ab * ac * ad, ab * bc * bd, ac * bc * cd, ad * bd * cd]
            .into_iter()
            .fold(0., f64::max);
        if volume <= 0. || corner <= 0. {
            minimum_scaled_jacobian = -1.;
            maximum_aspect_ratio = f64::MAX;
        } else {
            minimum_scaled_jacobian = minimum_scaled_jacobian.min(6. * volume / corner);
            maximum_aspect_ratio =
                maximum_aspect_ratio.max(longest * surface * 6_f64.sqrt() / (36. * volume));
        }
    }
    let faces = mesh
        .boundaries()
        .iter()
        .flat_map(|boundary| boundary.faces.iter())
        .chain(mesh.unassigned_faces());
    let mut mesh_area_m2 = 0.;
    let mut surface_tri_count = 0;
    for face in faces {
        mesh_area_m2 += mesh.face_area(*face);
        surface_tri_count += 1;
    }
    Ok(B29Metrics {
        solid_count: document.bodies.len(),
        surface_count: document.faces.len(),
        node_count: mesh.points().len(),
        tet_count: mesh.cells().len(),
        surface_tri_count,
        inverted_elements,
        source_volume_m3,
        mesh_volume_m3,
        volume_relative_deviation: (mesh_volume_m3 - source_volume_m3).abs() / source_volume_m3,
        source_area_m2,
        mesh_area_m2,
        area_relative_deviation: (mesh_area_m2 - source_area_m2).abs() / source_area_m2,
        minimum_tet_volume_m3: Some(minimum_volume),
        minimum_scaled_jacobian: Some(minimum_scaled_jacobian.min(quality.minimum_scaled_jacobian)),
        maximum_aspect_ratio: Some(maximum_aspect_ratio.max(quality.maximum_aspect_ratio)),
    })
}

#[allow(clippy::too_many_arguments)]
fn failed_file(
    relative: &str,
    sha256: String,
    bytes: u64,
    wall_ms: u64,
    compute_wall_ms: Option<u64>,
    peak_memory_bytes: Option<u64>,
    cause: B29FailureCause,
    reason: String,
) -> B29FileResult {
    B29FileResult {
        path: relative.into(),
        sha256,
        bytes,
        passed: false,
        mesh_limits_met: false,
        volume_within_deviation: false,
        area_within_deviation: false,
        simplifications: Vec::new(),
        refinement_attempted: false,
        initial_metrics: None,
        refinement_blocked: None,
        refused_repair: None,
        skipped_changes: BTreeMap::new(),
        metrics: None,
        stages: B29StageTimes::default(),
        solid_results: Vec::new(),
        wall_ms,
        compute_wall_ms,
        peak_memory_bytes,
        failure_cause: Some(cause),
        failure_owner: Some(cause.owner()),
        failure_reason: Some(reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_plan_respects_both_resources() {
        let mut limits = B29Limits::default();
        assert_eq!(initial_cell_target(&limits), 22_937);
        limits.wall_time_limit_secs = 10;
        assert_eq!(initial_cell_target(&limits), 8_000);
        limits.memory_limit_bytes = 128 * 1024 * 1024;
        assert_eq!(initial_cell_target(&limits), 3_276);
    }

    fn sample_metrics() -> B29Metrics {
        B29Metrics {
            solid_count: 1,
            surface_count: 6,
            node_count: 100,
            tet_count: 250,
            surface_tri_count: 120,
            inverted_elements: 0,
            source_volume_m3: 1.0,
            mesh_volume_m3: 0.995,
            volume_relative_deviation: 0.005,
            source_area_m2: 6.0,
            mesh_area_m2: 5.98,
            area_relative_deviation: 0.0033,
            minimum_tet_volume_m3: Some(1e-4),
            minimum_scaled_jacobian: Some(0.35),
            maximum_aspect_ratio: Some(3.2),
        }
    }

    #[test]
    fn evaluate_metrics_accepts_clean_mesh_and_rejects_deviations() {
        let limits = B29Limits::default();
        let clean = sample_metrics();
        let (mesh_ok, vol_ok, area_ok, failure) = evaluate_metrics(&clean, limits);
        assert!(mesh_ok && vol_ok && area_ok && failure.is_none());

        let mut bad_vol = clean.clone();
        bad_vol.volume_relative_deviation = 0.08;
        let (_, vol_ok, _, failure) = evaluate_metrics(&bad_vol, limits);
        assert!(!vol_ok);
        assert_eq!(failure.unwrap().0, B29FailureCause::VolumeDeviationExceeded);

        let mut bad_jac = clean;
        bad_jac.minimum_scaled_jacobian = Some(0.01);
        let (mesh_ok, _, _, failure) = evaluate_metrics(&bad_jac, limits);
        assert!(!mesh_ok);
        assert_eq!(failure.unwrap().0, B29FailureCause::MeshQualityLimit);
    }

    #[test]
    fn secondary_deadline_counts_a_recovered_timeout_once_without_changing_the_gate() {
        let make_file = |name: &str| {
            failed_file(
                name,
                name.into(),
                100,
                30_000,
                None,
                None,
                B29FailureCause::WallTimeExceeded,
                "timeout".into(),
            )
        };
        let mut passed = make_file("first.step");
        passed.passed = true;
        passed.failure_cause = None;
        passed.failure_owner = None;
        passed.failure_reason = None;
        let mut recovered = passed.clone();
        recovered.path = "second.step".into();
        recovered.sha256 = recovered.path.clone();
        let files = vec![passed, make_file("second.step"), make_file("third.step")];
        let report = build_report(Path::new("."), B29Limits::default(), files);
        let comparison = compare_deadlines(&report, 60, vec![recovered, make_file("third.step")]);
        assert_eq!(comparison.primary_secs, 30);
        assert_eq!(comparison.primary_pass_rate, 1. / 3.);
        assert_eq!(comparison.secondary_pass_rate, 2. / 3.);
        assert_eq!(report.summary.passed, 1);
        assert!(!report.summary.meets_target);
    }

    #[test]
    fn report_sorts_failures_by_cause_count_and_routes_owners() {
        let files = vec![
            failed_file(
                "a.step",
                "1".into(),
                100,
                10,
                Some(5),
                None,
                B29FailureCause::NoSolidVolume,
                "open shell".into(),
            ),
            failed_file(
                "b.step",
                "2".into(),
                100,
                10,
                Some(5),
                None,
                B29FailureCause::MeshGenerationError,
                "mesher failed".into(),
            ),
            failed_file(
                "c.step",
                "3".into(),
                100,
                10,
                Some(5),
                None,
                B29FailureCause::MeshGenerationError,
                "mesher failed".into(),
            ),
        ];
        let report = build_report(Path::new("corpus"), B29Limits::default(), files);
        assert_eq!(report.summary.total, 3);
        assert_eq!(report.summary.failed, 3);
        assert_eq!(report.failures_by_cause.len(), 2);
        assert_eq!(
            report.failures_by_cause[0].cause,
            B29FailureCause::MeshGenerationError
        );
        assert_eq!(report.failures_by_cause[0].owner, B29FailureOwner::Mesher);
        assert_eq!(report.failures_by_cause[0].count, 2);
        assert_eq!(
            report.failures_by_cause[1].cause,
            B29FailureCause::NoSolidVolume
        );
        assert_eq!(report.failures_by_cause[1].owner, B29FailureOwner::Service);
    }
}
