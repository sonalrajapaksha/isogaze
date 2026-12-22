mod calculix;
mod case;
mod docker;
#[cfg(test)]
mod equilibrium_tests;
mod flow;
mod geometry;
mod gmsh;
mod mesh;
mod mesh_export;
mod mesh_quality;
mod openfoam;
mod polymesh;
mod prepared;
mod section;
mod solid;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_meshes;
mod tetmesh;
mod verification;

pub use case::*;
pub use docker::Docker;
pub use gmsh::{
    Axis, BoundarySelection, BoundarySelector, GMSH_IMAGE, GMSH_KERNEL, GMSH_VERSION,
    GeometryFormat, MeshJob, MeshProgress, MeshProvenance, MeshRequest, MeshResult, MeshSummary,
    Sweep, VolumeSelection, VolumeSelector,
};
use isogaze_core::{
    Dataset,
    graph::{CancellationToken, StageOperation},
};
pub use mesh::{
    BoundaryRegion, CellFace, Element, MeshParts, RegionSummary, VolumeMesh, VolumeRegion,
};
pub use mesh_export::{write_calculix_mesh, write_poly_mesh};
pub use mesh_quality::MeshQuality;
pub use prepared::PreparedCase;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Write},
    path::Path,
    time::Duration,
};
use thiserror::Error;

pub const MEMORY_BYTES: u64 = 256 * 1024 * 1024;
pub const DISK_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum SolveError {
    #[error("external tool unavailable: {0}")]
    Unavailable(String),
    #[error("unsupported request: {0}")]
    Unsupported(String),
    #[error("invalid case: {0}")]
    InvalidCase(String),
    #[error("invalid case: {0}")]
    Case(#[from] CaseError),
    #[error("invalid mesh request: {0}")]
    InvalidMesh(String),
    #[error("run cancelled")]
    Cancelled,
    #[error("external tool resource limit exceeded: {0}")]
    Budget(String),
    #[error("external tool failed: {0}")]
    Failed(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Solver {
    OpenFoam,
    Calculix,
}

impl Solver {
    pub const fn image(self) -> &'static str {
        match self {
            Self::OpenFoam => {
                "opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483"
            }
            Self::Calculix => {
                "ale10tech/calculix-core@sha256:cb7a2dfb40482a322f6ebc38750a2e03c9487933149c7385de0efdda86eef370"
            }
        }
    }

    pub const fn version(self) -> &'static str {
        match self {
            Self::OpenFoam => "2412",
            Self::Calculix => "2.23",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub version: u32,
    pub physics: Physics,
    pub reference_relative_tolerance: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "problem", rename_all = "snake_case", deny_unknown_fields)]
pub enum Physics {
    Pipe {
        radius_m: f64,
        length_m: f64,
        density_kg_m3: f64,
        kinematic_viscosity_m2_s: f64,
        inlet_mean_velocity_m_s: f64,
        axial_cells: u32,
        radial_cells: u32,
        iterations: u32,
    },
    Cantilever {
        length_m: f64,
        width_m: f64,
        height_m: f64,
        young_modulus_pa: f64,
        poisson_ratio: f64,
        tip_force_n: f64,
        axial_elements: u32,
    },
}

impl Case {
    pub fn read(path: &Path) -> Result<Self, SolveError> {
        Self::parse(&case::read_document(path)?)
    }

    fn parse(bytes: &[u8]) -> Result<Self, SolveError> {
        match case::document_version(bytes)? {
            1 => {}
            version => {
                return Err(SolveError::Unsupported(format!(
                    "case version {version} needs an exported mesh, prepare it with `isogaze case write`"
                )));
            }
        }
        let case: Self = serde_json::from_slice(bytes)
            .map_err(|error| SolveError::InvalidCase(error.to_string()))?;
        case.validate()?;
        Ok(case)
    }

    pub fn solver(&self) -> Solver {
        match self.physics {
            Physics::Pipe { .. } => Solver::OpenFoam,
            Physics::Cantilever { .. } => Solver::Calculix,
        }
    }

    fn validate(&self) -> Result<(), SolveError> {
        if self.version != 1 {
            return Err(SolveError::Unsupported(format!(
                "case version {}",
                self.version
            )));
        }
        if !self.reference_relative_tolerance.is_finite()
            || self.reference_relative_tolerance <= 0.0
            || self.reference_relative_tolerance >= 1.0
        {
            return Err(SolveError::InvalidCase(
                "reference tolerance must be between 0 and 1".into(),
            ));
        }
        let positive = |values: &[f64]| values.iter().all(|v| v.is_finite() && *v > 0.0);
        let valid = match self.physics {
            Physics::Pipe {
                radius_m,
                length_m,
                density_kg_m3,
                kinematic_viscosity_m2_s,
                inlet_mean_velocity_m_s,
                axial_cells,
                radial_cells,
                iterations,
            } => {
                positive(&[
                    radius_m,
                    length_m,
                    density_kg_m3,
                    kinematic_viscosity_m2_s,
                    inlet_mean_velocity_m_s,
                ]) && 2.0 * radius_m * inlet_mean_velocity_m_s / kinematic_viscosity_m2_s < 2000.0
                    && (4..=2000).contains(&axial_cells)
                    && (4..=128).contains(&radial_cells)
                    && (1..=100_000).contains(&iterations)
            }
            Physics::Cantilever {
                length_m,
                width_m,
                height_m,
                young_modulus_pa,
                poisson_ratio,
                tip_force_n,
                axial_elements,
            } => {
                positive(&[length_m, width_m, height_m, young_modulus_pa, tip_force_n])
                    && (-1.0..0.5).contains(&poisson_ratio)
                    && poisson_ratio > -1.0
                    && (2..=4096).contains(&axial_elements)
            }
        };
        if valid {
            Ok(())
        } else {
            Err(SolveError::InvalidCase(
                "parameters lie outside the supported template".into(),
            ))
        }
    }

    pub fn stage(&self) -> Result<StageOperation, SolveError> {
        PreparedCase::structured(self.clone())?.stage()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Progress {
    Iteration {
        iteration: u32,
    },
    Residual {
        iteration: u32,
        equation: String,
        initial: f64,
        final_value: f64,
    },
    Step {
        step: u32,
    },
    Increment {
        increment: u32,
    },
}

#[derive(Default)]
struct ProgressParser {
    iteration: u32,
}

impl ProgressParser {
    fn line(&mut self, line: &str) -> Option<Progress> {
        let line = line.trim();
        if let Some(iteration) = line
            .strip_prefix("Time = ")
            .and_then(|value| value.parse().ok())
        {
            self.iteration = iteration;
            return Some(Progress::Iteration { iteration });
        }
        if let Some(step) = line
            .strip_prefix("STEP ")
            .and_then(|value| value.trim().parse().ok())
        {
            return Some(Progress::Step { step });
        }
        if let Some(increment) = line
            .strip_prefix("increment ")
            .or_else(|| line.strip_prefix("Increment "))
            .and_then(|value| value.split_whitespace().next()?.parse().ok())
        {
            return Some(Progress::Increment { increment });
        }
        let (_, residual) = line.split_once("Solving for ")?;
        let (equation, values) = residual.split_once(", Initial residual = ")?;
        let (initial, values) = values.split_once(", Final residual = ")?;
        let (final_value, _) = values.split_once(',')?;
        let (initial, final_value): (f64, f64) = (initial.parse().ok()?, final_value.parse().ok()?);
        (initial.is_finite() && final_value.is_finite() && equation.len() <= 32).then(|| {
            Progress::Residual {
                iteration: self.iteration,
                equation: equation.into(),
                initial,
                final_value,
            }
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Patch {
    pub name: String,
    pub faces: u64,
    pub area_m2: f64,
    pub outward_flow_m3_s: Option<f64>,
    pub mean_pressure_pa: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum Evidence {
    Pipe {
        patches: Vec<Patch>,
        pressure_drop_pa: f64,
    },
    Cantilever {
        tip_displacement_m: f64,
        root_stress_pa: f64,
        root_reaction_n: [f64; 3],
    },
}

#[derive(Debug, Serialize)]
pub struct Provenance {
    pub solver: Solver,
    pub version: &'static str,
    pub image: &'static str,
    pub platform: &'static str,
    pub host_os: &'static str,
    pub container_memory_limit_bytes: u64,
    pub staging_limit_bytes: u64,
    pub wall_time_limit_ms: u128,
    pub case: CaseDocument,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mesh_sha256: Option<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub supporting_sha256: BTreeMap<String, String>,
    pub exit_code: i32,
    pub solver_wall_ms: u128,
    pub connector_wall_ms: u128,
    pub docker_client_peak_bytes: Option<u64>,
    pub container_peak_bytes: Option<u64>,
}

#[derive(Debug)]
pub struct SolveResult {
    pub dataset: Dataset,
    pub progress: Vec<Progress>,
    pub log: String,
    pub evidence: Evidence,
    pub provenance: Provenance,
    pub verification_report: isogaze_verify::VerificationReport,
}

#[derive(Debug, Clone, Copy)]
pub struct SolveLimits {
    pub wall_time: Duration,
}

impl Default for SolveLimits {
    fn default() -> Self {
        Self {
            wall_time: Duration::from_secs(120),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, schemars::JsonSchema)]
pub struct SolveSummary {
    pub status: String,
    pub destination: Option<std::path::PathBuf>,
    pub solver: Solver,
    pub version: String,
    pub image: String,
    pub points: usize,
    pub cells: usize,
    pub progress_events: usize,
    pub evidence: Evidence,
    pub solver_wall_ms: u64,
    pub connector_wall_ms: u64,
    pub verification_verdict: isogaze_verify::Verdict,
    pub verification_report: isogaze_verify::VerificationReport,
}

impl SolveResult {
    pub fn summary(&self, destination: Option<std::path::PathBuf>) -> SolveSummary {
        SolveSummary {
            status: "solved".into(),
            destination,
            solver: self.provenance.solver,
            version: self.provenance.version.into(),
            image: self.provenance.image.into(),
            points: self.dataset.points.len(),
            cells: self.dataset.cells.types.len(),
            progress_events: self.progress.len(),
            evidence: self.evidence.clone(),
            solver_wall_ms: self.provenance.solver_wall_ms as u64,
            connector_wall_ms: self.provenance.connector_wall_ms as u64,
            verification_verdict: self.verification_report.verdict,
            verification_report: self.verification_report.clone(),
        }
    }

    pub fn publish(&self, destination: &Path, token: &CancellationToken) -> Result<(), SolveError> {
        #[derive(Serialize)]
        struct SolveArtifact<'a> {
            schema_version: u32,
            provenance: &'a Provenance,
            progress: &'a [Progress],
            log: &'a str,
            evidence: &'a Evidence,
            dataset: DatasetArtifact<'a>,
            verification_verdict: isogaze_verify::Verdict,
            verification_report: &'a isogaze_verify::VerificationReport,
        }

        publish_artifact(
            &SolveArtifact {
                schema_version: 1,
                provenance: &self.provenance,
                progress: &self.progress,
                log: &self.log,
                evidence: &self.evidence,
                dataset: DatasetArtifact(&self.dataset),
                verification_verdict: self.verification_report.verdict,
                verification_report: &self.verification_report,
            },
            destination,
            token,
        )
    }
}

fn publish_directory(
    destination: &Path,
    write: impl FnOnce(&Path) -> Result<(), SolveError>,
) -> Result<(), SolveError> {
    if destination.symlink_metadata().is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already exists", destination.display()),
        )
        .into());
    }
    let staging = tempfile::Builder::new()
        .prefix(".isogaze-staged-")
        .tempdir_in(parent_directory(destination))?;
    let files = staging.path().join("files");
    std::fs::create_dir(&files)?;
    write(&files)?;
    std::fs::rename(&files, destination)?;
    Ok(())
}

fn parent_directory(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn publish_artifact(
    artifact: &impl Serialize,
    destination: &Path,
    token: &CancellationToken,
) -> Result<(), SolveError> {
    let mut staged = tempfile::NamedTempFile::new_in(parent_directory(destination))?;
    {
        let mut writer = io::BufWriter::new(ArtifactWriter {
            file: staged.as_file_mut(),
            remaining: DISK_BYTES,
            token,
        });
        let result = serde_json::to_writer(&mut writer, artifact);
        if token.is_cancelled() {
            return Err(SolveError::Cancelled);
        }
        result.map_err(|error| {
            if error.io_error_kind() == Some(io::ErrorKind::FileTooLarge) {
                SolveError::Budget("result artifact bytes".into())
            } else {
                SolveError::Failed(error.to_string())
            }
        })?;
        writer.flush().map_err(|error| match error.kind() {
            io::ErrorKind::FileTooLarge => SolveError::Budget("result artifact bytes".into()),
            io::ErrorKind::BrokenPipe if token.is_cancelled() => SolveError::Cancelled,
            _ => SolveError::Io(error),
        })?;
    }
    staged.as_file().sync_all()?;
    if token.is_cancelled() {
        return Err(SolveError::Cancelled);
    }
    staged
        .persist_noclobber(destination)
        .map_err(|error| error.error)?;
    Ok(())
}

struct ArtifactWriter<'a> {
    file: &'a mut File,
    remaining: u64,
    token: &'a CancellationToken,
}

impl Write for ArtifactWriter<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if self.token.is_cancelled() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "solve cancelled"));
        }
        if buffer.len() as u64 > self.remaining {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        let written = self.file.write(buffer)?;
        self.remaining -= written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

struct DatasetArtifact<'a>(&'a Dataset);

impl Serialize for DatasetArtifact<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeStruct;

        #[derive(Serialize)]
        struct Cells<'a> {
            types: &'a [u8],
            offsets: &'a [u64],
            connectivity: &'a [u64],
        }

        #[derive(Serialize)]
        struct Field<'a> {
            name: &'a str,
            association: &'static str,
            components: usize,
            values: Vec<f64>,
        }

        let data = self.0;
        let mut dataset = serializer.serialize_struct("Dataset", 5)?;
        dataset.serialize_field("schema_version", &data.schema_version)?;
        dataset.serialize_field("source_generation", &data.source_generation)?;
        dataset.serialize_field("points", data.points.as_ref())?;
        dataset.serialize_field(
            "cells",
            &Cells {
                types: &data.cells.types,
                offsets: &data.cells.offsets,
                connectivity: &data.cells.connectivity,
            },
        )?;
        let fields = data
            .fields
            .iter()
            .map(|field| Field {
                name: &field.name,
                association: match field.association {
                    isogaze_core::Association::Point => "point",
                    isogaze_core::Association::Cell => "cell",
                },
                components: field.components,
                values: (0..field.values.len())
                    .map(|index| field.values.value_f64(index).unwrap())
                    .collect(),
            })
            .collect::<Vec<_>>();
        dataset.serialize_field("fields", &fields)?;
        dataset.end()
    }
}
