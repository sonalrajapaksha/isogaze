use super::{
    Change, ChangeId, ChangeState, GeometryDocument, GeometryView, packages::GeometryPackages,
};
use crate::{
    DISK_BYTES, Docker, EngineDigest, GMSH_IMAGE, SolveError, SolveGrant, SolveLimits,
    docker::{ContainerJob, MESH_STAGING_PREFIX, Staging, native_platform},
    gmsh::read_bounded,
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    time::Instant,
};

pub const GEOMETRY_GRANT: SolveGrant = SolveGrant {
    cores: NonZeroU32::MIN,
    memory_bytes: NonZeroU64::new(1024 * 1024 * 1024).unwrap(),
    disk_bytes: NonZeroU64::new(256 * 1024 * 1024).unwrap(),
};
pub const MAXIMUM_CAD_BYTES: u64 = 64 * 1024 * 1024;
const REFUSED_EXIT: i32 = 65;
const ALTERED_PACKAGES_EXIT: i32 = 66;
const MAXIMUM_REFUSAL_BYTES: u64 = 64 * 1024;
const SCRIPT: &str = "exec python3 -I -B /input/main.py";
const PROGRAM: [(&str, &str); 6] = [
    ("main.py", include_str!("service/main.py")),
    ("outcome.py", include_str!("service/outcome.py")),
    ("model.py", include_str!("service/model.py")),
    ("step.py", include_str!("service/step.py")),
    ("measure.py", include_str!("service/measure.py")),
    ("repair.py", include_str!("service/repair.py")),
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct GeometryLimits {
    pub small_edge_m: Option<f64>,
    pub sliver_width_m: Option<f64>,
    pub small_radius_m: Option<f64>,
    pub thin_wall_m: Option<f64>,
    pub gap_m: Option<f64>,
    pub maximum_volume_change: f64,
    pub maximum_area_change: f64,
}

impl Default for GeometryLimits {
    fn default() -> Self {
        Self {
            small_edge_m: None,
            sliver_width_m: None,
            small_radius_m: None,
            thin_wall_m: None,
            gap_m: None,
            maximum_volume_change: 0.01,
            maximum_area_change: 0.01,
        }
    }
}

impl GeometryLimits {
    fn validate(&self) -> Result<(), SolveError> {
        let sizes = [
            self.small_edge_m,
            self.sliver_width_m,
            self.small_radius_m,
            self.thin_wall_m,
            self.gap_m,
        ];
        if sizes
            .iter()
            .flatten()
            .any(|size| !size.is_finite() || *size <= 0.)
        {
            return Err(SolveError::Geometry("each size must be positive".into()));
        }
        if [self.maximum_volume_change, self.maximum_area_change]
            .iter()
            .any(|change| !(0. ..1.).contains(change))
        {
            return Err(SolveError::Geometry(
                "maximum_volume_change and maximum_area_change are parts of the whole, from 0 to below 1".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct GeometryJob {
    request: serde_json::Value,
    files: Vec<(String, Vec<u8>)>,
    unchanged_shape: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GeometryResult {
    pub document: GeometryDocument,
    pub view: GeometryView,
    pub shape: Vec<u8>,
    pub packages: EngineDigest,
}

impl GeometryJob {
    pub fn read(step: &Path, limits: GeometryLimits) -> Result<Self, SolveError> {
        Self::on_step(step, limits, "read", serde_json::json!({}))
    }

    pub fn apply(
        step: &Path,
        reviewed: &GeometryDocument,
        decisions: &BTreeMap<ChangeId, ChangeState>,
        limits: GeometryLimits,
    ) -> Result<Self, SolveError> {
        let mut decided = BTreeMap::new();
        for (id, state) in decisions {
            let change = reviewed
                .changes
                .iter()
                .find(|change| change.id == *id)
                .ok_or_else(|| {
                    SolveError::Geometry(format!("{id} is not a change of the reviewed document"))
                })?;
            if *state != ChangeState::Proposed {
                decided.insert(
                    id,
                    Change {
                        state: *state,
                        ..change.clone()
                    },
                );
            }
        }
        let job = Self::on_step(step, limits, "apply", serde_json::json!(decided))?;
        if job.request["source"]["sha256"] != reviewed.source.sha256 {
            return Err(SolveError::Geometry(
                "the CAD file changed after the review. Read it again".into(),
            ));
        }
        Ok(job)
    }

    fn on_step(
        step: &Path,
        limits: GeometryLimits,
        operation: &str,
        decisions: serde_json::Value,
    ) -> Result<Self, SolveError> {
        limits.validate()?;
        let bytes = read_bounded(step, MAXIMUM_CAD_BYTES).map_err(|error| match error {
            SolveError::InvalidMesh(_) => SolveError::Geometry(format!(
                "{} is larger than {} MiB",
                step.display(),
                MAXIMUM_CAD_BYTES >> 20
            )),
            error => error,
        })?;
        if !bytes.trim_ascii_start().starts_with(b"ISO-10303-21;") {
            return Err(SolveError::Geometry(
                "this is not a STEP file. It does not start with ISO-10303-21".into(),
            ));
        }
        let name = step
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Self {
            request: serde_json::json!({
                "operation": operation,
                "source": {"name": name, "sha256": sha256_bytes(&bytes)},
                "limits": limits,
                "decisions": decisions,
            }),
            unchanged_shape: operation == "read",
            files: vec![("geometry.step".into(), bytes)],
        })
    }
}

impl Docker {
    pub fn geometry(
        &self,
        job: &GeometryJob,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<GeometryResult, SolveError> {
        self.geometry_with(
            GeometryPackages::open()?,
            job,
            staging_root,
            limits,
            cancellation,
        )
    }

    pub(super) fn geometry_with(
        &self,
        packages: GeometryPackages,
        job: &GeometryJob,
        staging_root: &Path,
        limits: SolveLimits,
        cancellation: &CancellationToken,
    ) -> Result<GeometryResult, SolveError> {
        if cancellation.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        let started = Instant::now();
        self.discover_gmsh(cancellation)?;
        let staging = Staging::new(staging_root, MESH_STAGING_PREFIX)?;
        let input = staging.input();
        for (name, text) in PROGRAM {
            fs::write(input.join(name), text)?;
        }
        for (name, bytes) in &job.files {
            fs::write(input.join(name), bytes)?;
        }
        fs::write(input.join("job.json"), job.request.to_string())?;
        fs::write(
            input.join("packages.json"),
            serde_json::json!(packages.files).to_string(),
        )?;
        let run = self.run_container(
            &ContainerJob {
                image: GMSH_IMAGE,
                version: "geometry packages",
                platform: native_platform(),
                script: SCRIPT,
                staging: &staging,
                runtime: None,
                packages: Some(&packages.library),
                started,
                limits,
            },
            cancellation,
            |_| None::<()>,
            |()| {},
        )?;
        let output = staging.work();
        match run.exit_code {
            0 => {}
            REFUSED_EXIT => return Err(SolveError::Geometry(refusal(&output)?)),
            ALTERED_PACKAGES_EXIT => {
                return Err(SolveError::Unsupported(format!(
                    "{}. Move the packages out of the engine store and install them again",
                    refusal(&output)?
                )));
            }
            _ => return Err(run.failure(limits)),
        }
        let shape = if job.unchanged_shape {
            job.files[0].1.clone()
        } else {
            read_bounded(&output.join("shape.step"), limits.disk_bytes.get())?
        };
        Ok(GeometryResult {
            document: GeometryDocument::parse(&read_bounded(
                &output.join("geometry.json"),
                DISK_BYTES,
            )?)?,
            view: GeometryView::parse(&read_bounded(&output.join("view.json"), DISK_BYTES)?)?,
            shape,
            packages: packages.digest,
        })
    }
}

fn refusal(output: &Path) -> Result<String, SolveError> {
    #[derive(Deserialize)]
    struct Refusal {
        message: String,
    }
    let bytes = read_bounded(&output.join("refusal.json"), MAXIMUM_REFUSAL_BYTES)?;
    serde_json::from_slice::<Refusal>(&bytes)
        .map(|refusal| refusal.message)
        .map_err(|error| SolveError::Failed(error.to_string()))
}
