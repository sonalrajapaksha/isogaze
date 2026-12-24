use crate::{
    DISK_BYTES, Docker, GMSH_IMAGE, GMSH_VERSION, MEMORY_BYTES, SolveError, SolveLimits, WallTime,
    docker::{ContainerJob, Staging, native_platform},
    gmsh::read_bounded,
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

const REPORT_VERSION: u32 = 1;
const MAX_STEP_BYTES: u64 = 16 * 1024 * 1024;
const REPORTED_GMSH_VERSION: &str = "4.15.2-git";
const REPORTED_OCC_VERSION: &str = "7.9.3";
const CHECKER: &str = include_str!("b29/check.py");
const SCRIPT: &str = r#"
TIMEFORMAT="isogaze_compute_seconds %R"
time python3 -I /input/check.py
"#;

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
    MeshGenerationError,
    MeshQualityLimit,
    VolumeDeviationExceeded,
    AreaDeviationExceeded,
    WallTimeExceeded,
    MemoryBudgetExceeded,
    ContainerError,
}

impl B29FailureCause {
    pub const fn owner(self) -> B29FailureOwner {
        match self {
            Self::InvalidStepHeader | Self::FileTooLarge => B29FailureOwner::Corpus,
            Self::StepImportError | Self::NoSolidVolume | Self::InvalidGeometryMeasure => {
                B29FailureOwner::Service
            }
            Self::MeshGenerationError
            | Self::MeshQualityLimit
            | Self::VolumeDeviationExceeded
            | Self::AreaDeviationExceeded
            | Self::WallTimeExceeded
            | Self::MemoryBudgetExceeded
            | Self::ContainerError => B29FailureOwner::Mesher,
        }
    }

    fn from_worker_tag(tag: &str) -> Self {
        match tag {
            "step_import_error" => Self::StepImportError,
            "no_solid_volume" => Self::NoSolidVolume,
            "invalid_geometry_measure" => Self::InvalidGeometryMeasure,
            "mesh_generation_error" => Self::MeshGenerationError,
            _ => Self::ContainerError,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<B29Metrics>,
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
pub struct B29Report {
    pub schema_version: u32,
    pub folder: String,
    pub image: String,
    pub limits: B29Limits,
    pub summary: B29Summary,
    pub failures_by_cause: Vec<B29FailureGroup>,
    pub files: Vec<B29FileResult>,
}

#[derive(Debug, Clone)]
pub struct B29Options {
    pub limits: B29Limits,
    pub offset: usize,
    pub limit: Option<usize>,
    pub only: Option<String>,
}

impl Default for B29Options {
    fn default() -> Self {
        Self {
            limits: B29Limits::default(),
            offset: 0,
            limit: None,
            only: None,
        }
    }
}

#[derive(Deserialize)]
struct WorkerOutput {
    ok: bool,
    cause: Option<String>,
    reason: Option<String>,
    solid_count: Option<usize>,
    surface_count: Option<usize>,
    node_count: Option<usize>,
    tet_count: Option<usize>,
    surface_tri_count: Option<usize>,
    inverted_elements: Option<usize>,
    source_volume_m3: Option<f64>,
    mesh_volume_m3: Option<f64>,
    volume_relative_deviation: Option<f64>,
    source_area_m2: Option<f64>,
    mesh_area_m2: Option<f64>,
    area_relative_deviation: Option<f64>,
    minimum_tet_volume_m3: Option<f64>,
    minimum_scaled_jacobian: Option<f64>,
    maximum_aspect_ratio: Option<f64>,
    #[serde(default)]
    simplifications: Vec<B29Simplification>,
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

impl Docker {
    pub fn run_b29_folder(
        &self,
        folder: &Path,
        staging_root: &Path,
        options: &B29Options,
        cancellation: &CancellationToken,
        mut progress: impl FnMut(&B29FileResult),
    ) -> Result<B29Report, SolveError> {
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
        Ok(build_report(folder, options.limits, results))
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

        let staging = Staging::new(staging_root, "isogaze-b29-")?;
        fs::write(staging.input().join("geometry.step"), &bytes)?;
        fs::write(staging.input().join("check.py"), CHECKER)?;
        let job_json = serde_json::json!({
            "gmsh_version": REPORTED_GMSH_VERSION,
            "occ_version": REPORTED_OCC_VERSION,
        });
        fs::write(
            staging.input().join("job.json"),
            serde_json::to_vec(&job_json).map_err(|error| SolveError::Failed(error.to_string()))?,
        )?;

        let wall_time = WallTime::from_seconds(limits.wall_time_limit_secs)?;
        let mut solve_limits: SolveLimits = wall_time.into();
        if let Some(memory) = NonZeroU64::new(limits.memory_limit_bytes) {
            solve_limits.memory_bytes = memory;
        }
        if let Some(disk) = NonZeroU64::new(DISK_BYTES) {
            solve_limits.disk_bytes = disk;
        }

        let run = match self.run_container(
            &ContainerJob {
                image: GMSH_IMAGE,
                version: GMSH_VERSION,
                platform: native_platform(),
                script: SCRIPT,
                staging: &staging,
                runtime: None,
                started,
                limits: solve_limits,
            },
            cancellation,
            |_| Option::<()>::None,
            |_| {},
        ) {
            Ok(run) => run,
            Err(SolveError::Cancelled) => return Err(SolveError::Cancelled),
            Err(SolveError::WallTimeExceeded { seconds }) => {
                return Ok(failed_file(
                    relative,
                    digest,
                    file_bytes,
                    started.elapsed().as_millis() as u64,
                    None,
                    None,
                    B29FailureCause::WallTimeExceeded,
                    format!("exceeded wall-time limit of {seconds} s"),
                ));
            }
            Err(SolveError::Budget(reason)) => {
                return Ok(failed_file(
                    relative,
                    digest,
                    file_bytes,
                    started.elapsed().as_millis() as u64,
                    None,
                    None,
                    B29FailureCause::MemoryBudgetExceeded,
                    reason,
                ));
            }
            Err(error) => {
                return Ok(failed_file(
                    relative,
                    digest,
                    file_bytes,
                    started.elapsed().as_millis() as u64,
                    None,
                    None,
                    B29FailureCause::ContainerError,
                    error.to_string(),
                ));
            }
        };

        let wall_ms = started.elapsed().as_millis() as u64;
        let compute_wall_ms = run.compute_wall_ms().ok().map(|ms| ms as u64);
        let peak_memory_bytes = run.container_peak_bytes.or(run.docker_client_peak_bytes);

        if run.exit_code == 137 {
            return Ok(failed_file(
                relative,
                digest,
                file_bytes,
                wall_ms,
                compute_wall_ms,
                peak_memory_bytes,
                B29FailureCause::MemoryBudgetExceeded,
                "container was killed (exit 137, likely out of memory)".into(),
            ));
        }

        let result_path = staging.work().join("result.json");
        if !result_path.is_file() {
            return Ok(failed_file(
                relative,
                digest,
                file_bytes,
                wall_ms,
                compute_wall_ms,
                peak_memory_bytes,
                B29FailureCause::ContainerError,
                format!("worker exited {} without writing result.json", run.exit_code),
            ));
        }

        let raw = fs::read(&result_path)?;
        let output: WorkerOutput = match serde_json::from_slice(&raw) {
            Ok(parsed) => parsed,
            Err(error) => {
                return Ok(failed_file(
                    relative,
                    digest,
                    file_bytes,
                    wall_ms,
                    compute_wall_ms,
                    peak_memory_bytes,
                    B29FailureCause::ContainerError,
                    format!("invalid result.json: {error}"),
                ));
            }
        };

        if !output.ok {
            let cause = output
                .cause
                .as_deref()
                .map_or(B29FailureCause::ContainerError, B29FailureCause::from_worker_tag);
            let reason = output
                .reason
                .unwrap_or_else(|| "checker reported failure".into());
            return Ok(failed_file(
                relative,
                digest,
                file_bytes,
                wall_ms,
                compute_wall_ms,
                peak_memory_bytes,
                cause,
                reason,
            ));
        }

        let metrics = B29Metrics {
            solid_count: output.solid_count.unwrap_or(0),
            surface_count: output.surface_count.unwrap_or(0),
            node_count: output.node_count.unwrap_or(0),
            tet_count: output.tet_count.unwrap_or(0),
            surface_tri_count: output.surface_tri_count.unwrap_or(0),
            inverted_elements: output.inverted_elements.unwrap_or(0),
            source_volume_m3: output.source_volume_m3.unwrap_or(0.0),
            mesh_volume_m3: output.mesh_volume_m3.unwrap_or(0.0),
            volume_relative_deviation: output.volume_relative_deviation.unwrap_or(f64::INFINITY),
            source_area_m2: output.source_area_m2.unwrap_or(0.0),
            mesh_area_m2: output.mesh_area_m2.unwrap_or(0.0),
            area_relative_deviation: output.area_relative_deviation.unwrap_or(f64::INFINITY),
            minimum_tet_volume_m3: output.minimum_tet_volume_m3,
            minimum_scaled_jacobian: output.minimum_scaled_jacobian,
            maximum_aspect_ratio: output.maximum_aspect_ratio,
        };

        let (mesh_limits_met, volume_within_deviation, area_within_deviation, failure) =
            evaluate_metrics(&metrics, limits);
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
            simplifications: output.simplifications,
            metrics: Some(metrics),
            wall_ms,
            compute_wall_ms,
            peak_memory_bytes,
            failure_cause,
            failure_owner,
            failure_reason,
        })
    }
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
        metrics: None,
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
