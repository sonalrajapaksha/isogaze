//! Unified Phase 03 open -> slice -> plot -> probe/history workflow engine shared by the
//! desktop UI and headless CLI so both execute identical typed graphs and produce exact parity.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use thiserror::Error;

mod imported;
pub use imported::{open_imported_source, open_imported_source_with_progress};

use crate::{
    Association, Dataset, FieldRange, VtkDtype,
    admission::{AdmissionError, ProductBudgets, SourceAdmission},
    catalog::{FieldCatalogEntry, VtuCatalog, catalog_vtu_ascii},
    execution::{ExecutionError, ExecutionOutput, Filtered, execute_graph_partial, first_failure},
    filters::{FilterChain, STANDARD_IDS},
    graph::{CancellationToken, GraphError, GraphRevision, Node, NodeId, Operation},
    operators::{
        CellThreshold, ContourResult, OperatorError, ProbeResult, SliceResult, SurfaceResult,
        probe_point_scalar,
    },
    project::{
        ContourSpec, LoadedProject, PROJECT_SCHEMA_VERSION, PreviewProject, ProjectError,
        QualityMode, SliceSpec, SourceKind, ThresholdSpec, portable_relative_source_path,
        source_fingerprint,
    },
    project_source::{IMPORTED_PROJECT_VERSION, SourceSelection},
    publication::{GraphOutputs, PublicationError, PublicationSink, PublishedSnapshot},
    vtk_series::{
        PointScalarHistory, PvdCatalog, ScalarHistorySample, SeriesError, TimeSeries,
        catalog_vtu_series, locate_series_frames, read_vtu_series,
    },
    vtk_xml::{VtkXmlError, read_vtu_ascii},
};

/// Opened and validated VTK source (static `.vtu` or temporal `.pvd` collection) with cached
/// catalog metadata and SHA-256 fingerprint.
#[derive(Debug, Clone)]
pub enum OpenedSource {
    Static {
        path: PathBuf,
        sha256: String,
        catalog: VtuCatalog,
        dataset: Arc<Dataset>,
    },
    Series {
        path: PathBuf,
        sha256: String,
        catalog: PvdCatalog,
        series: TimeSeries,
    },
    Imported {
        path: PathBuf,
        fingerprint: Result<String, String>,
        catalog: VtuCatalog,
        series: TimeSeries,
        selection: SourceSelection,
    },
}

impl OpenedSource {
    pub(crate) fn imported(
        path: PathBuf,
        fingerprint: Result<String, String>,
        selection: SourceSelection,
        series: TimeSeries,
    ) -> Result<Self, WorkflowError> {
        let dataset = series
            .frames
            .first()
            .ok_or_else(|| WorkflowError::Imported("the source has no frames".into()))?;
        let catalog = VtuCatalog::from_dataset(&dataset.dataset);
        Ok(Self::Imported {
            path,
            fingerprint,
            catalog,
            series,
            selection,
        })
    }

    pub fn series(&self) -> Option<&TimeSeries> {
        match self {
            Self::Series { series, .. } => Some(series),
            Self::Imported { series, .. } if series.len() > 1 => Some(series),
            _ => None,
        }
    }

    pub fn record_selection(&self, project: &mut PreviewProject) -> Result<(), ProjectError> {
        self.project_fingerprint()?;
        if let Self::Imported { selection, .. } = self {
            selection.set(&mut project.extensions)?;
        }
        Ok(())
    }

    pub fn verify_selection(&self, project: &PreviewProject) -> Result<(), ProjectError> {
        let Self::Imported {
            selection:
                SourceSelection::Adapter {
                    decoded_sha256: Some(observed),
                    ..
                },
            path,
            ..
        } = self
        else {
            return Ok(());
        };
        if let Some(SourceSelection::Adapter {
            decoded_sha256: Some(expected),
            ..
        }) = SourceSelection::from_project(project)?
            && expected != *observed
        {
            return Err(ProjectError::SourceFingerprintMismatch {
                path: path.clone(),
                expected,
                observed: observed.clone(),
            });
        }
        Ok(())
    }

    pub fn source_kind(&self) -> SourceKind {
        match self {
            Self::Static { .. } => SourceKind::Vtu,
            Self::Series { .. } => SourceKind::Pvd,
            Self::Imported { .. } => SourceKind::Imported,
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Static { path, .. } | Self::Series { path, .. } | Self::Imported { path, .. } => {
                path
            }
        }
    }

    pub fn sha256(&self) -> &str {
        match self {
            Self::Static { sha256, .. } | Self::Series { sha256, .. } => sha256,
            Self::Imported { fingerprint, .. } => fingerprint.as_deref().unwrap_or_default(),
        }
    }

    pub fn save_unavailable_reason(&self) -> Option<&str> {
        match self {
            Self::Imported {
                fingerprint: Err(reason),
                ..
            } => Some(reason),
            _ => None,
        }
    }

    fn project_fingerprint(&self) -> Result<&str, ProjectError> {
        if let Some(reason) = self.save_unavailable_reason() {
            Err(ProjectError::InvalidField {
                field: "source_sha256",
                reason: reason.to_owned(),
            })
        } else {
            Ok(self.sha256())
        }
    }

    pub fn frame_count(&self) -> usize {
        match self {
            Self::Static { .. } => 1,
            Self::Series { series, .. } | Self::Imported { series, .. } => series.len(),
        }
    }

    pub fn times(&self) -> Vec<f64> {
        match self {
            Self::Static { .. } => vec![0.0],
            Self::Series { series, .. } | Self::Imported { series, .. } => series.times(),
        }
    }

    pub fn vtu_catalog(&self) -> &VtuCatalog {
        match self {
            Self::Static { catalog, .. } | Self::Imported { catalog, .. } => catalog,
            Self::Series { catalog, .. } => &catalog.reference_frame,
        }
    }

    pub fn catalog_fields(&self) -> &[FieldCatalogEntry] {
        &self.vtu_catalog().fields
    }

    /// Case-insensitive substring filter over catalog field declarations for desktop catalog search.
    pub fn search_fields(&self, query: &str) -> Vec<&FieldCatalogEntry> {
        let needle = query.trim().to_ascii_lowercase();
        self.catalog_fields()
            .iter()
            .filter(|entry| needle.is_empty() || entry.name.to_ascii_lowercase().contains(&needle))
            .collect()
    }

    pub fn frame_time(&self, frame_index: usize) -> Option<f64> {
        match self {
            Self::Static { .. } => (frame_index == 0).then_some(0.0),
            Self::Series { series, .. } | Self::Imported { series, .. } => {
                series.frame_at(frame_index).map(|frame| frame.time)
            }
        }
    }

    pub fn frame_dataset(&self, frame_index: usize) -> Option<Arc<Dataset>> {
        match self {
            Self::Static { dataset, .. } => (frame_index == 0).then(|| Arc::clone(dataset)),
            Self::Series { series, .. } | Self::Imported { series, .. } => series
                .frame_at(frame_index)
                .map(|frame| Arc::clone(&frame.dataset)),
        }
    }

    pub fn nearest_frame_index(&self, requested_time: f64) -> Option<usize> {
        match self {
            Self::Static { .. } => requested_time.is_finite().then_some(0),
            Self::Series { series, .. } | Self::Imported { series, .. } => {
                series.frame_index_for_time(requested_time)
            }
        }
    }
}

/// Complete typed outputs produced by running a [`PreviewProject`] workflow at one graph revision.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkflowOutputs {
    pub revision: u64,
    pub graph_signature: u64,
    pub frame_index: usize,
    pub physical_time: Option<f64>,
    pub source_generation: u64,
    pub quality: QualityMode,
    pub bounds: Option<[[f64; 2]; 3]>,
    pub display_field: String,
    pub display_association: Association,
    pub display_field_range: Option<FieldRange>,
    pub surface: Option<Filtered<SurfaceResult>>,
    pub slice: Option<Filtered<SliceResult>>,
    pub contour: Option<Filtered<ContourResult>>,
    pub threshold: Option<Filtered<CellThreshold>>,
    pub probe: Option<ProbeResult>,
    pub history: PointScalarHistory,
    pub filters: GraphOutputs,
}

impl WorkflowOutputs {
    pub fn graph_outputs(&self, dataset: Arc<Dataset>) -> GraphOutputs {
        let mut graph = self.filters.clone();
        let standard = [
            self.surface.clone().map(ExecutionOutput::Surface),
            self.slice.clone().map(ExecutionOutput::Slice),
            self.contour.clone().map(ExecutionOutput::Contour),
            self.threshold.clone().map(ExecutionOutput::Threshold),
            self.probe.clone().map(ExecutionOutput::Probe),
        ];
        graph.insert(NodeId(1), ExecutionOutput::Source(dataset));
        graph.extend(
            STANDARD_IDS
                .zip(standard)
                .filter_map(|(id, output)| Some((NodeId(id), output?))),
        );
        graph
    }
}

/// Typed errors returned by the Phase 03 workflow engine.
#[derive(Debug, Error)]
pub enum WorkflowError {
    #[error("{0}")]
    Imported(String),
    #[error(transparent)]
    ImportedFormat(crate::formats::FormatError),
    #[error("unsupported source extension for '{path}'; expected .vtu or .pvd")]
    UnsupportedSourceExtension { path: PathBuf },
    #[error(transparent)]
    Admission(#[from] AdmissionError),
    #[error(transparent)]
    Vtu(#[from] VtkXmlError),
    #[error(
        "source {path} changed while it was read; open it again when the program that writes it has finished"
    )]
    SourceChanged { path: PathBuf },
    #[error(transparent)]
    Series(#[from] SeriesError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error(transparent)]
    Execution(#[from] ExecutionError),
    #[error(transparent)]
    Operator(#[from] OperatorError),
    #[error(transparent)]
    Publication(#[from] PublicationError),
    #[error("requested frame index {frame_index} is out of range for {frame_count} frame(s)")]
    FrameOutOfRange {
        frame_index: usize,
        frame_count: usize,
    },
    #[error("{}", describe_failures(.0))]
    PartialGraph(GraphOutputs),
    #[error("workflow graph produced unexpected output variants")]
    UnexpectedOutputs,
    #[error("workflow cancelled")]
    Cancelled,
}

const MAX_SOURCE_READS: usize = 3;

#[derive(PartialEq, Eq)]
struct FileVersion {
    path: PathBuf,
    length: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    identity: Option<[u64; 4]>,
}

impl FileVersion {
    fn of(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            length: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            identity: file_identity(path),
        })
    }
}

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<[u64; 4]> {
    use std::os::unix::fs::MetadataExt;
    let metadata = fs::metadata(path).ok()?;
    Some([
        metadata.dev(),
        metadata.ino(),
        metadata.ctime().cast_unsigned(),
        metadata.ctime_nsec().cast_unsigned(),
    ])
}

#[cfg(windows)]
fn file_identity(path: &Path) -> Option<[u64; 4]> {
    let file = fs::File::open(path).ok()?;
    let information = winapi_util::file::information(&file).ok()?;
    Some([
        information.volume_serial_number(),
        information.file_index(),
        information.last_write_time().unwrap_or_default(),
        information.file_size(),
    ])
}

fn file_versions(path: &Path, kind: SourceKind) -> Vec<Option<FileVersion>> {
    let source = FileVersion::of(path);
    let frames = match kind {
        SourceKind::Vtu => Vec::new(),
        SourceKind::Pvd => locate_series_frames(path).unwrap_or_default(),
        SourceKind::Imported => unreachable!(),
    };
    std::iter::once(source)
        .chain(
            frames
                .iter()
                .map(|frame| FileVersion::of(&frame.resolved_path)),
        )
        .collect()
}

/// Opens a `.vtu` or `.pvd` source, computes its SHA-256 fingerprint, and populates catalog metadata.
pub fn open_source(path: impl AsRef<Path>) -> Result<OpenedSource, WorkflowError> {
    let path = path.as_ref();
    let Some(kind) = SourceKind::from_path(path) else {
        return Err(WorkflowError::UnsupportedSourceExtension {
            path: path.to_path_buf(),
        });
    };
    for _ in 0..MAX_SOURCE_READS {
        let before = file_versions(path, kind);
        let read = read_source(path, kind);
        if before == file_versions(path, kind) {
            return read;
        }
    }
    Err(WorkflowError::SourceChanged {
        path: path.to_path_buf(),
    })
}

fn read_source(path: &Path, kind: SourceKind) -> Result<OpenedSource, WorkflowError> {
    let sha256 = source_fingerprint(path)?;
    match kind {
        SourceKind::Imported => unreachable!(),
        SourceKind::Vtu => {
            let catalog = catalog_vtu_ascii(path)?;
            let dataset = Arc::new(read_vtu_ascii(path, 1)?);
            Ok(OpenedSource::Static {
                path: path.to_path_buf(),
                sha256,
                catalog,
                dataset,
            })
        }
        SourceKind::Pvd => {
            let catalog = catalog_vtu_series(path)?;
            let series = read_vtu_series(path)?;
            Ok(OpenedSource::Series {
                path: path.to_path_buf(),
                sha256,
                catalog,
                series,
            })
        }
    }
}

/// Creates a sensible, validated default [`PreviewProject`] for an opened source so both desktop
/// "Open" and CLI `save-project` start from an immediately runnable exact workflow.
pub fn default_project_for_source(
    source: &OpenedSource,
    project_path: impl AsRef<Path>,
) -> Result<PreviewProject, WorkflowError> {
    let sha256 = source.project_fingerprint()?;
    let rel_path = portable_relative_source_path(&project_path, source.path())?;
    let frame_index = if source.frame_count() >= 3 {
        source.frame_count() / 2
    } else {
        0
    };
    let dataset = source
        .frame_dataset(frame_index)
        .ok_or(WorkflowError::FrameOutOfRange {
            frame_index,
            frame_count: source.frame_count(),
        })?;
    let bounds = dataset.bounds().unwrap_or([[0.0, 1.0]; 3]);
    let center = [
        0.5 * (bounds[0][0] + bounds[0][1]),
        0.5 * (bounds[1][0] + bounds[1][1]),
        0.5 * (bounds[2][0] + bounds[2][1]),
    ];

    let scalar_point = preferred_scalar_field(&dataset, Association::Point)
        .unwrap_or_else(|| "pressure".to_string());
    let scalar_cell =
        preferred_scalar_field(&dataset, Association::Cell).unwrap_or_else(|| scalar_point.clone());

    let point_range = dataset
        .field(Association::Point, &scalar_point)
        .map(|f| f.finite_range())
        .and_then(|r| r.min.zip(r.max))
        .unwrap_or((0.0, 1.0));
    let mid_value = 0.5 * (point_range.0 + point_range.1);

    let cell_range = dataset
        .field(Association::Cell, &scalar_cell)
        .map(|f| f.finite_range())
        .and_then(|r| r.min.zip(r.max))
        .unwrap_or(point_range);

    let name = source
        .path()
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("isogaze-preview")
        .to_string();

    let mut project = PreviewProject {
        extensions: Default::default(),
        schema_version: PROJECT_SCHEMA_VERSION,
        name,
        source_path: rel_path,
        source_kind: source.source_kind(),
        source_sha256: sha256.to_owned(),
        selected_frame_index: frame_index,
        selected_time: source.frame_time(frame_index),
        display_field: scalar_point.clone(),
        display_association: Association::Point,
        quality: QualityMode::Exact,
        slice: SliceSpec {
            field: scalar_point.clone(),
            normal: [0.0, 0.0, 1.0],
            offset: center[2],
        },
        contour: ContourSpec {
            field: scalar_point.clone(),
            isovalue: mid_value,
        },
        threshold: ThresholdSpec {
            field: scalar_cell,
            minimum: cell_range.0,
            maximum: cell_range.1,
        },
        probe_point: center,
        history_field: scalar_point,
    };
    if let OpenedSource::Imported { selection, .. } = source {
        project.schema_version = IMPORTED_PROJECT_VERSION;
        selection.set(&mut project.extensions)?;
        FilterChain {
            removed: STANDARD_IDS.collect(),
            hidden: Vec::new(),
            ..Default::default()
        }
        .store(&mut project)?;
    }
    project.validate()?;
    Ok(project)
}

fn preferred_scalar_field(dataset: &Dataset, association: Association) -> Option<String> {
    for preferred in ["p", "pressure"] {
        if let Some(f) = dataset.field(association, preferred)
            && f.components == 1
        {
            return Some(f.name.clone());
        }
    }
    dataset
        .fields
        .iter()
        .find(|f| f.association == association && f.components == 1)
        .map(|f| f.name.clone())
}

fn describe_failures(outputs: &GraphOutputs) -> String {
    let count = outputs
        .values()
        .filter(|output| output.failure().is_some())
        .count();
    match first_failure(outputs) {
        Some((id, failure)) if count == 1 => {
            format!(
                "Filter {} ({}) failed: {}",
                id.0, failure.filter, failure.reason
            )
        }
        Some((id, failure)) => format!(
            "{count} workflow filters failed or were skipped. Filter {} ({}) failed: {}",
            id.0, failure.filter, failure.reason
        ),
        None => "The workflow is incomplete".into(),
    }
}

/// Builds the canonical typed DAG for a [`PreviewProject`] at a given `source_generation` and
/// `revision`. Desktop and CLI both execute through this exact graph structure.
pub fn build_workflow_graph(
    project: &PreviewProject,
    source_generation: u64,
    revision: u64,
) -> Result<GraphRevision, GraphError> {
    let chain = FilterChain::of(project)?;
    let mut nodes = vec![
        Node {
            id: NodeId(1),
            operation: Operation::Source {
                generation: source_generation,
            },
            inputs: vec![],
        },
        Node {
            id: NodeId(2),
            operation: Operation::Surface,
            inputs: vec![chain.input_of_standard_node(2)],
        },
        Node {
            id: NodeId(3),
            operation: Operation::Slice {
                field: project.slice.field.clone(),
                normal: project.slice.normal,
                offset: project.slice.offset,
            },
            inputs: vec![chain.input_of_standard_node(3)],
        },
        Node {
            id: NodeId(4),
            operation: Operation::Contour {
                field: project.contour.field.clone(),
                value: project.contour.isovalue,
            },
            inputs: vec![chain.input_of_standard_node(4)],
        },
        Node {
            id: NodeId(5),
            operation: Operation::Threshold {
                field: project.threshold.field.clone(),
                minimum: project.threshold.minimum,
                maximum: project.threshold.maximum,
            },
            inputs: vec![chain.input_of_standard_node(5)],
        },
        Node {
            id: NodeId(6),
            operation: Operation::Probe {
                point: project.probe_point,
            },
            inputs: vec![chain.input_of_standard_node(6)],
        },
    ];
    nodes.retain(|node| !chain.leaves_out(node.id));
    nodes.extend(chain.graph_nodes());
    GraphRevision::build(revision, nodes)
}

/// Executes a validated [`PreviewProject`] against an [`OpenedSource`] at `revision`, checking
/// `cancellation` before graph execution, between nodes, before each temporal history frame, and
/// before returning outputs.
pub fn execute_workflow(
    project: &PreviewProject,
    source: &OpenedSource,
    revision: u64,
    cancellation: &CancellationToken,
) -> Result<WorkflowOutputs, WorkflowError> {
    if cancellation.is_cancelled() {
        return Err(WorkflowError::Cancelled);
    }
    project.validate()?;

    let frame_index = resolve_frame_index(project, source)?;
    let dataset = source
        .frame_dataset(frame_index)
        .ok_or(WorkflowError::FrameOutOfRange {
            frame_index,
            frame_count: source.frame_count(),
        })?;
    let physical_time = source.frame_time(frame_index);

    let graph = build_workflow_graph(project, dataset.source_generation, revision)?;
    let mut outputs = execute_graph_partial(&graph, Arc::clone(&dataset), revision, cancellation)
        .map_err(|err| match err {
        ExecutionError::Cancelled => WorkflowError::Cancelled,
        other => WorkflowError::Execution(other),
    })?;

    if outputs.values().any(|output| output.failure().is_some()) {
        return Err(WorkflowError::PartialGraph(outputs));
    }

    let surface = match outputs.remove(&NodeId(2)) {
        Some(ExecutionOutput::Surface(surface)) => Some(surface),
        None => None,
        Some(_) => return Err(WorkflowError::UnexpectedOutputs),
    };
    let slice = match outputs.remove(&NodeId(3)) {
        Some(ExecutionOutput::Slice(slice)) => Some(slice),
        None => None,
        Some(_) => return Err(WorkflowError::UnexpectedOutputs),
    };
    let contour = match outputs.remove(&NodeId(4)) {
        Some(ExecutionOutput::Contour(contour)) => Some(contour),
        None => None,
        Some(_) => return Err(WorkflowError::UnexpectedOutputs),
    };
    let threshold = match outputs.remove(&NodeId(5)) {
        Some(ExecutionOutput::Threshold(threshold)) => Some(threshold),
        None => None,
        Some(_) => return Err(WorkflowError::UnexpectedOutputs),
    };
    let probe = match outputs.remove(&NodeId(6)) {
        Some(ExecutionOutput::Probe(probe)) => Some(probe),
        None => None,
        Some(_) => return Err(WorkflowError::UnexpectedOutputs),
    };
    outputs.remove(&NodeId(1));

    if cancellation.is_cancelled() {
        return Err(WorkflowError::Cancelled);
    }

    let history =
        match read_history(project, source, physical_time, cancellation) {
            Err(
                WorkflowError::Operator(_) | WorkflowError::Series(SeriesError::Operator { .. }),
            ) if probe.is_none() => PointScalarHistory {
                field_name: project.history_field.clone(),
                point: project.probe_point,
                source_association: Association::Point,
                source_dtype: VtkDtype::Float64,
                samples: Vec::new(),
            },
            history => history?,
        };

    if cancellation.is_cancelled() {
        return Err(WorkflowError::Cancelled);
    }

    let display_field_range = dataset
        .field(project.display_association, &project.display_field)
        .map(|f| f.finite_range());

    Ok(WorkflowOutputs {
        revision: graph.revision,
        graph_signature: graph.signature,
        frame_index,
        physical_time,
        source_generation: dataset.source_generation,
        quality: project.quality,
        bounds: dataset.bounds(),
        display_field: project.display_field.clone(),
        display_association: project.display_association,
        display_field_range,
        surface,
        slice,
        contour,
        threshold,
        probe,
        history,
        filters: outputs,
    })
}

fn read_history(
    project: &PreviewProject,
    source: &OpenedSource,
    physical_time: Option<f64>,
    cancellation: &CancellationToken,
) -> Result<PointScalarHistory, WorkflowError> {
    Ok(match source {
        OpenedSource::Series { series, .. } | OpenedSource::Imported { series, .. } => series
            .probe_point_scalar_history_cancellable(
                &project.history_field,
                project.probe_point,
                cancellation,
            )
            .map_err(|err| match err {
                SeriesError::Cancelled => WorkflowError::Cancelled,
                other => WorkflowError::Series(other),
            })?,
        OpenedSource::Static { dataset, .. } => {
            let probed = probe_point_scalar(dataset, &project.history_field, project.probe_point)?;
            PointScalarHistory {
                field_name: probed.field_name,
                point: probed.point,
                source_association: probed.source_association,
                source_dtype: probed.source_dtype,
                samples: vec![ScalarHistorySample {
                    time: physical_time.unwrap_or(0.0),
                    source_generation: dataset.source_generation,
                    value: probed.interpolated_value,
                }],
            }
        }
    })
}

/// Installs `revision` on `sink`, runs the workflow, and atomically commits the outputs.
/// Stale, superseded, or cancelled runs leave the previous published snapshot intact.
pub fn execute_and_publish_workflow(
    sink: &PublicationSink<WorkflowOutputs>,
    project: &PreviewProject,
    source: &OpenedSource,
    revision: u64,
) -> Result<PublishedSnapshot<WorkflowOutputs>, WorkflowError> {
    project.validate()?;
    let frame_index = resolve_frame_index(project, source)?;
    let dataset = source
        .frame_dataset(frame_index)
        .ok_or(WorkflowError::FrameOutOfRange {
            frame_index,
            frame_count: source.frame_count(),
        })?;
    let graph = build_workflow_graph(project, dataset.source_generation, revision)?;
    let ticket = sink.begin_graph_revision(&graph)?;
    let outputs = execute_workflow(project, source, revision, ticket.cancellation())?;
    let snapshot = sink.publish_ticket(&ticket, outputs)?;
    Ok(snapshot)
}

/// Safe-opens a saved project file, optionally enforces source SHA-256 identity, opens the
/// referenced source, and executes the exact workflow.
pub fn open_source_admitted(
    path: impl AsRef<Path>,
    budgets: &ProductBudgets,
) -> Result<(OpenedSource, SourceAdmission), WorkflowError> {
    open_source_admitted_cancellable(path, budgets, &CancellationToken::default())
}

pub fn open_source_admitted_cancellable(
    path: impl AsRef<Path>,
    budgets: &ProductBudgets,
    cancellation: &CancellationToken,
) -> Result<(OpenedSource, SourceAdmission), WorkflowError> {
    ProductBudgets::check_cancelled(cancellation)?;
    let path = path.as_ref();
    let admission = match SourceKind::from_path(path) {
        Some(SourceKind::Vtu) => match budgets.admit_vtu(path) {
            Err(AdmissionError::Vtu(error)) if crate::formats::is_extended_vtu(&error) => {
                return open_imported_source(path, None, budgets, cancellation, 1);
            }
            admission => admission?,
        },
        Some(SourceKind::Pvd) => budgets.admit_pvd_series(path)?,
        Some(SourceKind::Imported) => unreachable!(),
        None => return open_imported_source(path, None, budgets, cancellation, 1),
    };
    Ok((open_source(path)?, admission))
}

pub fn open_loaded_source_admitted(
    loaded: &LoadedProject,
    budgets: &ProductBudgets,
    cancellation: &CancellationToken,
) -> Result<(OpenedSource, SourceAdmission), WorkflowError> {
    let path = &loaded.resolved_source_path;
    if let Some(selection) = SourceSelection::from_project(&loaded.project)? {
        open_imported_source(path, Some(&selection), budgets, cancellation, 1)
    } else {
        open_source_admitted_cancellable(path, budgets, cancellation)
    }
}

pub fn run_project_file_admitted(
    project_path: impl AsRef<Path>,
    revision: u64,
    strict_fingerprint: bool,
    cancellation: &CancellationToken,
    budgets: &ProductBudgets,
) -> Result<
    (
        LoadedProject,
        OpenedSource,
        WorkflowOutputs,
        SourceAdmission,
    ),
    WorkflowError,
> {
    if cancellation.is_cancelled() {
        return Err(WorkflowError::Cancelled);
    }
    let loaded = PreviewProject::load_safe(project_path)?;
    if strict_fingerprint {
        loaded.verify_source_fingerprint()?;
    }
    let (source, admission) = open_loaded_source_admitted(&loaded, budgets, cancellation)?;
    let loaded = loaded.with_opened_source(source.sha256());
    if strict_fingerprint {
        loaded.verify_source_fingerprint()?;
        source.verify_selection(&loaded.project)?;
    }
    let outputs = execute_workflow(&loaded.project, &source, revision, cancellation)?;
    Ok((loaded, source, outputs, admission))
}

pub fn run_project_file(
    project_path: impl AsRef<Path>,
    revision: u64,
    strict_fingerprint: bool,
    cancellation: &CancellationToken,
) -> Result<(LoadedProject, OpenedSource, WorkflowOutputs), WorkflowError> {
    if cancellation.is_cancelled() {
        return Err(WorkflowError::Cancelled);
    }
    let loaded = PreviewProject::load_safe(project_path)?;
    if strict_fingerprint {
        loaded.verify_source_fingerprint()?;
    }
    let budgets = (loaded.project.source_kind == SourceKind::Imported)
        .then(|| ProductBudgets::detect(&std::env::temp_dir()))
        .transpose()?;
    let (source, _lease) = if let Some(budgets) = &budgets {
        let (source, lease) = open_loaded_source_admitted(&loaded, budgets, cancellation)?;
        (source, Some(lease))
    } else {
        (open_source(&loaded.resolved_source_path)?, None)
    };
    let loaded = loaded.with_opened_source(source.sha256());
    if strict_fingerprint {
        loaded.verify_source_fingerprint()?;
        source.verify_selection(&loaded.project)?;
    }
    let outputs = execute_workflow(&loaded.project, &source, revision, cancellation)?;
    Ok((loaded, source, outputs))
}

fn resolve_frame_index(
    project: &PreviewProject,
    source: &OpenedSource,
) -> Result<usize, WorkflowError> {
    if let Some(requested_time) = project.selected_time
        && source.series().is_some()
        && let Some(idx) = source.nearest_frame_index(requested_time)
    {
        return Ok(idx);
    }
    if project.selected_frame_index >= source.frame_count() {
        return Err(WorkflowError::FrameOutOfRange {
            frame_index: project.selected_frame_index,
            frame_count: source.frame_count(),
        });
    }
    Ok(project.selected_frame_index)
}
