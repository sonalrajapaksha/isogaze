mod agent_journal;
mod b29;
mod beam_accuracy;
mod boundary_flow;
mod built_mesh;
#[cfg(test)]
mod built_mesh_tests;
mod cad;
mod calculix;
mod capability;
mod case;
mod checkpoint;
mod checkpoint_calculix;
mod connector;
mod convergence;
mod elements;
pub use elements::{
    Collapse, CondensedPart, CutTransfer, CutTriangle, EndBlock, JointSolution, LaminateResponse,
    PathPoint, Ply, PlyPoint, SectionSolution, SolidPatch, SolidPatchCheck, TwoBarArch,
    collapse_peak, imperfect_nodes, laminate_response, solid_patch_check, transfer_cut,
};
mod docker;
pub mod draft;
pub mod durability;
mod elmer_flow;
mod engine_store;
mod engineer_override;
#[cfg(test)]
mod equilibrium_tests;
mod faces;
mod flow;
mod flow_accuracy;
mod flow_outputs;
mod flow_range;
mod flow_settling;
mod general_evidence;
mod local_refinement;
mod refined_places;
mod static_study;
mod stress_peak;
pub use local_refinement::{Comparison as MeshComparison, Sampling as MeshSampling};
pub use refined_places::RefinedPlace;
pub use static_study::{AccuracyDecision, AccuracyGoal, StaticStudy};
pub use stress_peak::{PeakCause, StressPeak};
mod general_flow;
mod geometry;
mod gmsh;
mod interior_drop;
pub mod materials;
mod mesh;
mod mesh_budget;
mod mesh_export;
mod mesh_parts;
mod mesh_quality;
pub mod model_import;
mod native_engine;
mod natural_convection;
mod openfoam;
mod openfoam_velocity_check;
mod pipeline;
mod polymesh;
mod polymesh_quality;
mod prepared;
mod pressure_samples;
mod product;
mod project_evidence;
mod proposal;
mod quality;
mod regions;
mod result_fields;
mod section;
pub mod sketch;
pub mod sketch_solver;
mod solid;
mod solid_analysis;
pub use solid_analysis::{
    MappedTemperature, map_dataset_temperature_to_points, map_temperature_conservative,
};
mod solid_cylinder;
mod solid_mesh;
mod solution;
mod solve_estimate;
mod solve_limits;
mod solved_dataset;
mod stage_inspect;
mod stage_store;
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod test_meshes;
mod tetmesh;
mod verification;
mod wall_time;

pub use agent_journal::{AgentJournal, JournalEntry, JournalTail};
pub use b29::{
    B29Clock, B29Comparison, B29FailureCause, B29FailureGroup, B29FailureOwner, B29FileResult,
    B29Limits, B29Metrics, B29Options, B29Report, B29Simplification, B29StageTimes, B29Summary,
    DEFAULT_B29_AREA_DEVIATION, DEFAULT_B29_MAX_ASPECT_RATIO, DEFAULT_B29_MIN_SCALED_JACOBIAN,
    DEFAULT_B29_TARGET_PASS_RATE, DEFAULT_B29_VOLUME_DEVIATION, DEFAULT_B29_WALL_TIME_SECS,
    build_report, discover_step_files, evaluate_metrics,
};
pub use built_mesh::{
    Annulus, Block, BlockFace, BlockLine, BuiltMesh, CylinderSector, HexahedronOrder, HollowSphere,
    Layer, LineAxis, PipeWedge, SectorFace, SphereFace,
};
pub use cad::*;
pub use capability::*;
pub use case::*;
pub use checkpoint::{CheckpointPart, CheckpointUnit, Continuation, ContinuedRun};
pub use convergence::*;
pub use docker::{Docker, RecoveredStaging};
pub use durability::{
    PipelineDurabilityError, PipelineInputKind, PipelineRecoveryReport, PipelineRelinkOutcome,
    PipelineSafeOpenReport, recover_pipeline_project, relink_pipeline_input,
    safe_open_pipeline_project,
};
pub use engine_store::EngineDigest;
pub use engineer_override::OverrideStore;
pub use general_evidence::{
    AnalysisEvidence, BucklingEvidence, FrequencyEvidence, GeneralEvidence, HarmonicEvidence,
    NonlinearEvidence, OutputValue, StaticEvidence, StepEvidence,
};
pub use gmsh::{
    Axis, BodyPlace, BoundarySelection, BoundarySelector, FacePlace, GMSH_IMAGE, GMSH_KERNEL,
    GMSH_VERSION, GeometryFormat, MeshJob, MeshProgress, MeshProvenance, MeshRequest, MeshResult,
    MeshSummary, RepairedCells, StraightEdges, Sweep, VolumeSelection, VolumeSelector,
    requested_geometry,
};
pub use interior_drop::InteriorPressureDrop;
use isogaze_core::graph::{CancellationToken, StageOperation};
pub use mesh::{
    BoundaryRegion, CellFace, Element, MeshParts, RegionSummary, VolumeMesh, VolumeRegion,
};
pub use mesh_export::{write_calculix_mesh, write_poly_mesh};
pub use mesh_quality::{MeshQuality, TetrahedronQuality};
pub use pipeline::{
    Pipeline, PipelineDocument, PipelineProgress, PipelineRun, RefusedMesh, StageRun,
};
pub use prepared::{CaseSummary, PreparedCase};
pub use product::*;
pub use project_evidence::ProjectEvidence;
pub use proposal::{
    ApprovalConflict, ChangeRequest, ConflictInput, DecidedProposal, Decision, DesignDocument,
    DesignInputs, DesignParameter, DesignValue, DocumentRevision, InputState, KeptVersion,
    ParameterValue, ProjectRevision, Proposal, ProposalAction, ProposalDraft, ProposalError,
    ProposalId, ProposalList, ProposalState, ProposalStore, ProposedChange, Staleness, Submitter,
    design_inputs,
};
pub use quality::AdmittedCase;
pub use regions::*;
pub use result_fields::{
    SolverView, is_solver_result, read_solver_result, read_solver_result_cancellable,
    read_solver_view,
};
use serde::{Deserialize, Serialize};
pub use solid_cylinder::{CylinderFace, SolidCylinder};
pub use solution::{Provenance, Solution, SolveResult, SolveSummary};
pub use solve_estimate::{read_solve_provenance, solve_estimate};
pub use solve_limits::{SolveGrant, SolveLimits};
pub use solved_dataset::SolvedDataset;
pub use stage_inspect::{
    FinishedSolution, ProjectInspection, ResultCurrency, StageEntryStatus, StageInspectionState,
    inspect_project,
};
pub use stage_store::{StageName, StageStore};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Write},
    path::Path,
};
use thiserror::Error;
pub use wall_time::WallTime;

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
    Case(#[source] CaseError),
    #[error("invalid mesh request: {0}")]
    InvalidMesh(String),
    #[error(
        "mesh {mesh_sha256} fails its quality limits, so it was not solved: {}. Change the mesh, or have an engineer review it",
        list(failures)
    )]
    MeshQuality {
        mesh_sha256: String,
        failures: Vec<isogaze_verify::MeshFailure>,
    },
    #[error(
        "the shape changed and these named regions could not be found again, so nothing was run: {0}. An engineer can assign them again"
    )]
    Regions(RegionRefusal),
    #[error("no fluid volume: {0}")]
    Fluid(FluidRefusal),
    #[error("geometry refused: {0}")]
    Geometry(String),
    #[error("{0}")]
    Draft(String),
    #[error("run cancelled")]
    Cancelled,
    #[error(
        "the run reached its wall time limit of {seconds} s and was stopped. Raise the limit or reduce the problem"
    )]
    WallTimeExceeded { seconds: f64 },
    #[error("{cause}. {detail}")]
    Interrupted { cause: Box<Self>, detail: String },
    #[error("external tool resource limit exceeded: {0}")]
    Budget(String),
    #[error("the solve stopped. {0}")]
    Stopped(Box<StoppedSolve>),
    #[error("external tool failed: {0}")]
    Failed(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<isogaze_verify::ReportError> for SolveError {
    fn from(error: isogaze_verify::ReportError) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<CaseError> for SolveError {
    fn from(error: CaseError) -> Self {
        match error {
            CaseError::Cancelled => Self::Cancelled,
            error => Self::Case(error),
        }
    }
}

pub(crate) fn list(failures: &[isogaze_verify::MeshFailure]) -> String {
    failures
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Solver {
    OpenFoam,
    Calculix,
    CodeAster,
    Elmer,
}

impl Solver {
    pub const fn image(self) -> &'static str {
        match self {
            Self::OpenFoam => {
                "opencfd/openfoam-dev@sha256:2b206bc51fd428996d0ebbe67d751cc8f7e8d86aa431a62e6b409a40a5f38483"
            }
            Self::Elmer => GMSH_IMAGE,
            Self::Calculix | Self::CodeAster => {
                "ale10tech/calculix-core@sha256:cb7a2dfb40482a322f6ebc38750a2e03c9487933149c7385de0efdda86eef370"
            }
        }
    }

    pub const fn version(self) -> &'static str {
        match self {
            Self::OpenFoam => "2412",
            Self::Calculix => "2.23",
            Self::CodeAster => "18.2.1",
            Self::Elmer => "9.0",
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
                    "case version {version} needs an exported mesh"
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
                    && tip_force_n >= case::MINIMUM_FORCE_N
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Progress {
    Estimate {
        expected_memory_bytes: Option<u64>,
        expected_wall_ms: Option<u64>,
        reason: String,
    },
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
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
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        outputs: BTreeMap<String, general_evidence::OutputValue>,
    },
    Cantilever {
        tip_displacement_m: f64,
        root_stress_pa: f64,
        root_reaction_n: [f64; 3],
    },
    General(GeneralEvidence),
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

fn full_file() -> SolveError {
    SolveError::Budget(format!(
        "the result does not fit in the {} MiB allowed for one file. Use larger cells",
        DISK_BYTES >> 20
    ))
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
                full_file()
            } else {
                SolveError::Failed(error.to_string())
            }
        })?;
        writer.flush().map_err(|error| match error.kind() {
            io::ErrorKind::FileTooLarge => full_file(),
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
