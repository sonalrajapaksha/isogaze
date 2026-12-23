//! Bounded async job runner, cancellation, stage reporting, and atomic publication.
//!
//! Wraps [`isogaze_core::graph::bounded_job_queue`], [`isogaze_core::graph::CancellationToken`],
//! [`isogaze_core::publication::PublicationSink`], [`isogaze_core::workflow`], and
//! [`isogaze_core::export`] to enforce `docs/runtime/jobs.md`:
//! - Terminal once (`Completed` / `Cancelled` / `Failed`).
//! - Immediate cancel acknowledgement (`CancelRequested`) independent of worker drain.
//! - Prior committed output and export destinations preserved unchanged on cancel or failure.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, Sender},
};
use std::thread;
use std::time::{Duration, Instant};

use isogaze_core::{
    Dataset,
    adapter::{
        AdapterConfig, AdapterError, AdapterFormat, AdapterRequest, inspect_adapter, read_adapter,
    },
    admission::{AdmissionError, ProductBudgets, SourceAdmission, SourceEstimate},
    catalog::{FieldCatalogEntry, VtuCatalog, catalog_vtu_ascii},
    execution::{
        ExecutionError, ExecutionOutput, estimate_graph_peak_bytes, execute_graph_partial,
    },
    export::{ExportArtifact, ExportError},
    formats::{DECODE_RESERVATION, Format, is_extended_vtu, read_frd_frames, read_mesh},
    graph::{CancellationToken, GraphRevision, NodeId, Operation, SubmitError, bounded_job_queue},
    operators::outline_dataset,
    project::PreviewProject,
    publication::{
        GraphOutputs, PublicationError, PublicationSink, PublicationTicket, PublishedSnapshot,
    },
    resources::{Lease, ResourceError, Resources},
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
    vtk_series::{SourceGeneration, TimeSeries, catalog_vtu_series},
    workflow::{
        OpenedSource, WorkflowError, WorkflowOutputs, build_workflow_graph,
        default_project_for_source, execute_workflow, open_source,
    },
};

use isogaze_pipeline::{ProjectEvidence, Proposal, read_solver_view};

use crate::comparison_panel::{ComparisonSlot, IterationSnapshot};
use crate::hooks::ExportRequest;
use crate::native_open::{SourceKind, classify_source_path};
use crate::project_persistence::{
    AutosaveRefusal, Draft, ProjectFile, ProjectHealth, SaveError, SaveRequest, SavedProject,
    autosave_project, delete_autosave, inspect_health, recover_project, save_project,
};
use crate::project_review::{
    EngineerDecision, LoadedProposals, ReviewedProject, UnreadableProject, decide_proposal,
    load_proposals, review_project,
};
use crate::render::RenderQuality;
use crate::session::{Arrival, FromSession, SessionId, Sessions};
use crate::view_jobs::SampledVolume;
use crate::workflow_bridge::{from_core_quality, run_export_bundle};

const RESULT_MEMORY_PER_BYTE: u64 = 8;

/// Explicit import/compute/export pipeline stages surfaced in the Tasks drawer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStage {
    Queued,
    Indexing,
    Reading,
    Decoding,
    Computing,
    Exporting,
    Uploading,
    Rendering,
}

impl JobStage {
    pub fn label(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Indexing => "Indexing",
            Self::Reading => "Reading",
            Self::Decoding => "Decoding",
            Self::Computing => "Computing",
            Self::Exporting => "Exporting",
            Self::Uploading => "Uploading",
            Self::Rendering => "Rendering",
        }
    }
}

/// Lifecycle state of one job record (`docs/runtime/jobs.md`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobState {
    Queued,
    Running { stage: JobStage },
    CancelRequested { stage: JobStage },
    Completed,
    Cancelled,
    Failed(String),
}

impl JobState {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Running { .. } | Self::CancelRequested { .. }
        )
    }

    pub fn label(&self) -> String {
        match self {
            Self::Queued => "Queued".to_string(),
            Self::Running { stage } => format!("Running ({})", stage.label()),
            Self::CancelRequested { stage } => format!("Cancel requested ({})", stage.label()),
            Self::Completed => "Completed".to_string(),
            Self::Cancelled => "Cancelled".to_string(),
            Self::Failed(err) => format!("Failed: {err}"),
        }
    }
}

/// Diagnostic record shown in the collapsible Tasks drawer.
#[derive(Debug, Clone)]
pub struct JobRecord {
    pub id: u64,
    pub label: String,
    pub revision: u64,
    pub quality: RenderQuality,
    pub state: JobState,
    pub queued_at: Instant,
    pub started_at: Option<Instant>,
    pub finished_at: Option<Instant>,
    pub queue_delay_ms: Option<f64>,
    pub elapsed_ms: Option<f64>,
    pub bytes_decoded: Option<u64>,
}

/// Completion/progress events emitted from the background worker back to the UI thread.
#[derive(Debug)]
pub enum JobEvent {
    Stage {
        job_id: u64,
        stage: JobStage,
    },
    CatalogDiscovered {
        job_id: u64,
        path: PathBuf,
        catalog: VtuCatalog,
    },
    SourceLoaded {
        job_id: u64,
        path: PathBuf,
        kind: SourceKind,
        opened_source: Option<Arc<OpenedSource>>,
        default_project: Option<Box<PreviewProject>>,
        dataset: Arc<Dataset>,
        time_series: Option<Arc<TimeSeries>>,
        boundary_flow: Option<Arc<isogaze_core::flow::BoundaryFlow>>,
        admission: Option<Arc<SourceAdmission>>,
        bytes_read: u64,
    },
    GraphCommitted {
        job_id: u64,
        graph: GraphRevision,
        snapshot: PublishedSnapshot<GraphOutputs>,
        workflow: Option<(Box<PreviewProject>, String)>,
        undeformed: BTreeMap<NodeId, Arc<Dataset>>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
    },
    WorkflowCommitted {
        job_id: u64,
        project: Box<PreviewProject>,
        read_sha256: String,
        snapshot: PublishedSnapshot<WorkflowOutputs>,
        undeformed: BTreeMap<NodeId, Arc<Dataset>>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
    },
    ExportCompleted {
        job_id: u64,
        artifacts: Vec<ExportArtifact>,
    },
    ProjectReviewed {
        job_id: u64,
        project_path: PathBuf,
        result: Box<Result<ReviewedProject, UnreadableProject>>,
    },
    ComparisonIterationLoaded {
        job_id: u64,
        iteration: Box<IterationSnapshot>,
        evidence: Arc<ProjectEvidence>,
    },
    ProposalsLoaded {
        job_id: u64,
        project_path: PathBuf,
        result: Result<LoadedProposals, String>,
    },
    ProposalDecided {
        job_id: u64,
        project_path: PathBuf,
        result: Result<String, String>,
    },
    ProjectSaved {
        job_id: u64,
        result: Box<Result<SavedProject, SaveError>>,
    },
    Autosaved {
        job_id: u64,
        project_path: PathBuf,
        result: Result<u64, AutosaveRefusal>,
    },
    AutosaveDeleted {
        job_id: u64,
        result: Result<(), AutosaveRefusal>,
    },
    HealthInspected {
        job_id: u64,
        health: Box<ProjectHealth>,
    },
    RecentSourcesChecked {
        job_id: u64,
        missing: Vec<PathBuf>,
    },
    ProjectRecovered {
        job_id: u64,
        project_path: PathBuf,
        result: Result<String, String>,
    },
    PictureSaved {
        job_id: u64,
        result: Result<PathBuf, String>,
    },
    VolumeSampled {
        job_id: u64,
        result: Result<SampledVolume, String>,
    },
    Cancelled {
        job_id: u64,
        revision: u64,
    },
    Failed {
        job_id: u64,
        revision: u64,
        error: String,
    },
}

enum WorkerCommand {
    OpenSource {
        job_id: u64,
        revision: u64,
        path: PathBuf,
        cancellation: CancellationToken,
        artificial_delay: Duration,
        budgets: Result<Arc<ProductBudgets>, String>,
    },
    RunGraph {
        job_id: u64,
        graph: GraphRevision,
        ticket: PublicationTicket,
        dataset: Arc<Dataset>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
        artificial_delay: Duration,
        budgets: Result<Arc<ProductBudgets>, String>,
    },
    RunWorkflow {
        job_id: u64,
        project: Box<PreviewProject>,
        source: Arc<OpenedSource>,
        ticket: PublicationTicket,
        time_frame: Option<(usize, u64)>,
        artificial_delay: Duration,
        budgets: Result<Arc<ProductBudgets>, String>,
    },
    RunExport {
        job_id: u64,
        revision: u64,
        outputs: Arc<WorkflowOutputs>,
        project: Box<PreviewProject>,
        source_sha256: String,
        request: Box<ExportRequest>,
        cancellation: CancellationToken,
        artificial_delay: Duration,
    },
    Project {
        job_id: u64,
        task: Box<dyn FnOnce(u64) -> JobEvent + Send>,
    },
}

impl WorkerCommand {
    fn identity(&self) -> (u64, u64) {
        match self {
            Self::OpenSource {
                job_id, revision, ..
            }
            | Self::RunExport {
                job_id, revision, ..
            } => (*job_id, *revision),
            Self::RunGraph { job_id, graph, .. } => (*job_id, graph.revision),
            Self::RunWorkflow { job_id, ticket, .. } => (*job_id, ticket.revision()),
            Self::Project { job_id, .. } => (*job_id, 0),
        }
    }
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("no details")
}

type WorkflowRun = Result<Arc<WorkflowOutputs>, Arc<GraphOutputs>>;

pub(crate) const CREASE_DEGREES: f64 = 30.0;

fn undeformed_outlines<'a>(
    graph: &GraphRevision,
    token: &CancellationToken,
    budgets: &Result<Arc<ProductBudgets>, String>,
    dataset: impl Fn(NodeId) -> Option<&'a Arc<Dataset>>,
) -> BTreeMap<NodeId, Arc<Dataset>> {
    let mut outlines = BTreeMap::new();
    let Ok(budgets) = budgets.as_ref() else {
        return outlines;
    };
    let mut leases = Vec::new();
    for node in graph.nodes() {
        if token.is_cancelled() {
            break;
        }
        if let Operation::Warp(_) = node.operation
            && dataset(node.id).is_some()
            && let Some(&parent) = node.inputs.first()
            && let std::collections::btree_map::Entry::Vacant(entry) = outlines.entry(parent)
            && let Some(input) = dataset(parent)
            && let Ok(lease) = budgets.budget().try_reserve(Resources {
                memory: (input.cells.types.len() as u64).saturating_mul(2048),
                ..Resources::default()
            })
            && let Ok(outline) = outline_dataset(input, CREASE_DEGREES)
        {
            leases.push(lease);
            entry.insert(Arc::new(outline));
        }
    }
    outlines
}

fn workflow_dataset<'a>(
    outputs: &'a WorkflowOutputs,
    source: &'a Arc<Dataset>,
    node: NodeId,
) -> Option<&'a Arc<Dataset>> {
    match node.0 {
        1 => Some(source),
        2 => Some(&outputs.surface.dataset),
        3 => Some(&outputs.slice.dataset),
        4 => Some(&outputs.contour.dataset),
        5 => Some(&outputs.threshold.dataset),
        _ => outputs.filters.get(&node)?.dataset(),
    }
}

fn displayed_dataset(
    project: &PreviewProject,
    source: &OpenedSource,
) -> Result<Arc<Dataset>, String> {
    let frame = project
        .selected_time
        .and_then(|time| source.nearest_frame_index(time))
        .unwrap_or(project.selected_frame_index);
    source
        .frame_dataset(frame)
        .ok_or_else(|| format!("frame index {frame} out of range"))
}

fn reserve_for_graph(
    budgets: &Result<Arc<ProductBudgets>, String>,
    graph: &GraphRevision,
    dataset: &Dataset,
) -> Result<Lease, String> {
    budgets
        .as_ref()
        .map_err(|error| format!("refused: resource budgets are unavailable: {error}"))?
        .budget()
        .try_reserve(Resources {
            memory: estimate_graph_peak_bytes(graph, dataset),
            ..Resources::default()
        })
        .map_err(|error| error.to_string())
}

/// Bounded worker coordinator owning `PublicationSink` instances and job history.
pub struct JobManager {
    submitter: isogaze_core::graph::JobSubmitter<(SessionId, WorkerCommand)>,
    event_rx: Receiver<FromSession<JobEvent>>,
    sessions: Sessions,
    exports: BTreeSet<u64>,
    sink: Arc<PublicationSink<GraphOutputs>>,
    workflow_sink: Arc<PublicationSink<WorkflowRun>>,
    active_cancellation: Option<(u64, CancellationToken)>,
    view_cancellation: Option<(u64, CancellationToken)>,
    next_job_id: u64,
    next_workflow_revision: u64,
    records: Vec<JobRecord>,
    budgets: Result<Arc<ProductBudgets>, String>,
}

impl JobManager {
    /// Spawns a single bounded background worker with queue capacity `queue_capacity`.
    pub fn new(queue_capacity: usize) -> Result<Self, SubmitError> {
        let budgets = ProductBudgets::detect(&std::env::temp_dir())
            .map(Arc::new)
            .map_err(|e| e.to_string());
        Self::with_budgets(queue_capacity, budgets)
    }

    pub fn with_budgets(
        queue_capacity: usize,
        budgets: Result<Arc<ProductBudgets>, String>,
    ) -> Result<Self, SubmitError> {
        let (submitter, receiver) =
            bounded_job_queue::<(SessionId, WorkerCommand)>(queue_capacity)?;
        let (event_tx, event_rx) = mpsc::channel();
        let sink = Arc::new(PublicationSink::<GraphOutputs>::new());
        let workflow_sink = Arc::new(PublicationSink::<WorkflowRun>::new());
        let worker_sink = Arc::clone(&sink);
        let worker_wf_sink = Arc::clone(&workflow_sink);

        thread::Builder::new()
            .name("isogaze-desktop-worker".to_string())
            .spawn(move || worker_loop(receiver, event_tx, worker_sink, worker_wf_sink))
            .expect("failed to spawn desktop worker thread");

        Ok(Self {
            submitter,
            event_rx,
            sessions: Sessions::default(),
            exports: BTreeSet::new(),
            sink,
            workflow_sink,
            active_cancellation: None,
            view_cancellation: None,
            next_job_id: 1,
            next_workflow_revision: 1,
            records: Vec::new(),
            budgets,
        })
    }

    pub fn budgets_result(&self) -> Result<Arc<ProductBudgets>, String> {
        self.budgets.clone()
    }

    pub fn budgets(&self) -> Option<&Arc<ProductBudgets>> {
        self.budgets.as_ref().ok()
    }

    pub fn committed_snapshot(&self) -> Option<PublishedSnapshot<GraphOutputs>> {
        self.sink.snapshot().ok().flatten()
    }

    pub fn committed_workflow_snapshot(&self) -> Option<PublishedSnapshot<WorkflowOutputs>> {
        let snapshot = self.workflow_sink.snapshot().ok().flatten()?;
        Some(PublishedSnapshot {
            revision: snapshot.revision,
            graph_signature: snapshot.graph_signature,
            output: Arc::clone(snapshot.output.as_ref().as_ref().ok()?),
        })
    }

    pub fn authoritative_revision(&self) -> u64 {
        self.sink.authoritative_revision().unwrap_or(0)
    }

    pub fn authoritative_workflow_revision(&self) -> u64 {
        self.workflow_sink.authoritative_revision().unwrap_or(0)
    }

    pub fn records(&self) -> &[JobRecord] {
        &self.records
    }

    pub fn has_active_job(&self) -> bool {
        self.records.iter().any(|r| r.state.is_active())
    }

    pub fn active_job(&self) -> Option<&JobRecord> {
        self.records.iter().rev().find(|r| r.state.is_active())
    }

    fn submit(&self, command: WorkerCommand) -> Result<(), SubmitError> {
        self.submitter
            .try_submit((self.sessions.current(), command))
    }

    pub fn is_opening(&self) -> bool {
        self.sessions.is_opening()
    }

    pub fn show_opening(&mut self) {
        self.sessions.show_opening();
    }

    pub fn give_up_opening(&mut self) {
        self.sessions.give_up_opening();
    }

    pub fn label(&self, job_id: u64) -> Option<&str> {
        self.records
            .iter()
            .find(|record| record.id == job_id)
            .map(|record| record.label.as_str())
    }

    pub fn session(&self) -> SessionId {
        self.sessions.current()
    }

    pub fn is_export(&self, job_id: u64) -> bool {
        self.exports.contains(&job_id)
    }

    pub fn active_exports(&self) -> impl Iterator<Item = u64> {
        self.exports
            .iter()
            .copied()
            .filter(|job_id| self.is_active(*job_id))
    }

    pub fn is_active(&self, job_id: u64) -> bool {
        self.records
            .iter()
            .any(|record| record.id == job_id && record.state.is_active())
    }

    /// Submits an async source open job (`.vtu` catalog+payload or `.pvd` series).
    pub fn submit_open_source(
        &mut self,
        path: PathBuf,
        artificial_delay: Duration,
    ) -> Result<u64, SubmitError> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let cancellation = CancellationToken::default();
        let label = format!(
            "Open {}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("dataset")
        );

        let cmd = WorkerCommand::OpenSource {
            job_id,
            revision: self.authoritative_revision(),
            path,
            cancellation: cancellation.clone(),
            artificial_delay,
            budgets: self.budgets.clone(),
        };
        let session = self.sessions.reserve();
        self.submitter.try_submit((session, cmd))?;
        self.sessions.expect(session);
        if let Some((_, previous)) = self.active_cancellation.replace((job_id, cancellation)) {
            previous.cancel();
        }
        self.push_record(JobRecord {
            id: job_id,
            label,
            revision: self.authoritative_revision(),
            quality: RenderQuality::Exact,
            state: JobState::Queued,
            queued_at: Instant::now(),
            started_at: None,
            finished_at: None,
            queue_delay_ms: None,
            elapsed_ms: None,
            bytes_decoded: None,
        });
        Ok(job_id)
    }

    /// Submits a validated [`GraphRevision`] for background execution and atomic publication.
    pub fn submit_graph_run(
        &mut self,
        label: impl Into<String>,
        graph: GraphRevision,
        dataset: Arc<Dataset>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
        artificial_delay: Duration,
    ) -> Result<u64, String> {
        let ticket = self
            .sink
            .begin_graph_revision(&graph)
            .map_err(|e| e.to_string())?;
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let revision = graph.revision;
        let cancellation = ticket.cancellation().clone();

        let cmd = WorkerCommand::RunGraph {
            job_id,
            graph,
            ticket,
            dataset,
            quality,
            time_frame,
            artificial_delay,
            budgets: self.budgets.clone(),
        };
        if let Err(err) = self.submit(cmd) {
            cancellation.cancel();
            return Err(err.to_string());
        }
        self.active_cancellation = Some((job_id, cancellation));
        self.push_record(JobRecord {
            id: job_id,
            label: label.into(),
            revision,
            quality,
            state: JobState::Queued,
            queued_at: Instant::now(),
            started_at: None,
            finished_at: None,
            queue_delay_ms: None,
            elapsed_ms: None,
            bytes_decoded: None,
        });
        Ok(job_id)
    }

    /// Submits the unified shared-core [`PreviewProject`] workflow for background execution and
    /// atomic [`PublicationSink<WorkflowRun>`] publication.
    pub fn submit_workflow_run(
        &mut self,
        label: impl Into<String>,
        project: PreviewProject,
        source: Arc<OpenedSource>,
        time_frame: Option<(usize, u64)>,
        artificial_delay: Duration,
    ) -> Result<u64, String> {
        project.validate().map_err(|e| e.to_string())?;
        let dataset = displayed_dataset(&project, &source)?;
        let rev = self
            .next_workflow_revision
            .max(self.authoritative_workflow_revision().saturating_add(1));
        self.next_workflow_revision = rev.saturating_add(1);
        let graph = build_workflow_graph(&project, dataset.source_generation, rev)
            .map_err(|e| e.to_string())?;
        let ticket = self
            .workflow_sink
            .begin_graph_revision(&graph)
            .map_err(|e| e.to_string())?;
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let cancellation = ticket.cancellation().clone();
        let quality = from_core_quality(project.quality);

        let cmd = WorkerCommand::RunWorkflow {
            job_id,
            project: Box::new(project),
            source,
            ticket,
            time_frame,
            artificial_delay,
            budgets: self.budgets.clone(),
        };
        if let Err(err) = self.submit(cmd) {
            cancellation.cancel();
            return Err(err.to_string());
        }
        self.active_cancellation = Some((job_id, cancellation));
        self.push_record(JobRecord {
            id: job_id,
            label: label.into(),
            revision: rev,
            quality,
            state: JobState::Queued,
            queued_at: Instant::now(),
            started_at: None,
            finished_at: None,
            queue_delay_ms: None,
            elapsed_ms: None,
            bytes_decoded: None,
        });
        Ok(job_id)
    }

    /// Submits an async exact CSV/SVG/PNG export bundle guarded by a [`CancellationToken`].
    #[allow(clippy::too_many_arguments)]
    pub fn submit_export(
        &mut self,
        label: impl Into<String>,
        outputs: Arc<WorkflowOutputs>,
        project: PreviewProject,
        source_sha256: String,
        request: ExportRequest,
        artificial_delay: Duration,
    ) -> Result<u64, String> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let revision = outputs.revision;
        let quality = from_core_quality(outputs.quality);
        let cancellation = CancellationToken::default();
        let cmd = WorkerCommand::RunExport {
            job_id,
            revision,
            outputs,
            project: Box::new(project),
            source_sha256,
            request: Box::new(request),
            cancellation: cancellation.clone(),
            artificial_delay,
        };
        self.submit(cmd).map_err(|e| e.to_string())?;
        self.exports.insert(job_id);
        self.active_cancellation = Some((job_id, cancellation));
        self.push_record(JobRecord {
            id: job_id,
            label: label.into(),
            revision,
            quality,
            state: JobState::Queued,
            queued_at: Instant::now(),
            started_at: None,
            finished_at: None,
            queue_delay_ms: None,
            elapsed_ms: None,
            bytes_decoded: None,
        });
        Ok(job_id)
    }

    pub(crate) fn submit_project_task(
        &mut self,
        label: String,
        task: impl FnOnce(u64) -> JobEvent + Send + 'static,
    ) -> Result<u64, String> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        self.submit(WorkerCommand::Project {
            job_id,
            task: Box::new(task),
        })
        .map_err(|error| error.to_string())?;
        self.push_record(JobRecord {
            id: job_id,
            label,
            revision: self.authoritative_revision(),
            quality: RenderQuality::Exact,
            state: JobState::Queued,
            queued_at: Instant::now(),
            started_at: None,
            finished_at: None,
            queue_delay_ms: None,
            elapsed_ms: None,
            bytes_decoded: None,
        });
        Ok(job_id)
    }

    pub fn submit_review_project(&mut self, project_path: PathBuf) -> Result<u64, String> {
        self.submit_project_task(format!("Inspect {}", file_name(&project_path)), |job_id| {
            JobEvent::ProjectReviewed {
                job_id,
                result: Box::new(review_project(&project_path)),
                project_path,
            }
        })
    }

    pub fn submit_load_comparison_iteration(
        &mut self,
        slot: ComparisonSlot,
        project_path: PathBuf,
    ) -> Result<u64, String> {
        let label = format!("Load {} ({})", slot.label(), file_name(&project_path));
        self.submit_project_task(label, |job_id| {
            let (iteration, evidence) = match review_project(&project_path) {
                Ok(project) => {
                    let evidence = Arc::clone(&project.evidence);
                    (project.into(), evidence)
                }
                Err(UnreadableProject { error, evidence }) => {
                    (IterationSnapshot::unreadable(project_path, error), evidence)
                }
            };
            JobEvent::ComparisonIterationLoaded {
                job_id,
                iteration: Box::new(iteration),
                evidence,
            }
        })
    }

    pub fn submit_load_proposals(&mut self, project_path: PathBuf) -> Result<u64, String> {
        self.submit_project_task(
            format!("Proposals {}", file_name(&project_path)),
            |job_id| JobEvent::ProposalsLoaded {
                job_id,
                result: load_proposals(&project_path),
                project_path,
            },
        )
    }

    pub fn submit_decide_proposal(
        &mut self,
        project_path: PathBuf,
        proposal: Proposal,
        engineer: String,
        decision: EngineerDecision,
    ) -> Result<u64, String> {
        let action = match decision {
            EngineerDecision::Approve { .. } => "Approve",
            EngineerDecision::Reject { .. } => "Reject",
        };
        self.submit_project_task(format!("{action} {}", proposal.id), move |job_id| {
            JobEvent::ProposalDecided {
                job_id,
                result: decide_proposal(&project_path, &proposal, &engineer, &decision),
                project_path,
            }
        })
    }

    pub fn submit_save_project(&mut self, request: SaveRequest) -> Result<u64, String> {
        self.submit_project_task(format!("Save {}", file_name(&request.path)), |job_id| {
            JobEvent::ProjectSaved {
                job_id,
                result: Box::new(save_project(request)),
            }
        })
    }

    pub fn submit_autosave(
        &mut self,
        file: ProjectFile,
        draft: Draft,
        own: Option<u64>,
    ) -> Result<u64, String> {
        let label = format!("Autosave {}", file_name(&file.path));
        self.submit_project_task(label, move |job_id| JobEvent::Autosaved {
            job_id,
            result: autosave_project(&file, draft, own),
            project_path: file.path,
        })
    }

    pub fn submit_delete_autosave(
        &mut self,
        project_path: PathBuf,
        saved_at_ms: u64,
    ) -> Result<u64, String> {
        let label = format!("Delete autosave of {}", file_name(&project_path));
        self.submit_project_task(label, move |job_id| JobEvent::AutosaveDeleted {
            job_id,
            result: delete_autosave(&project_path, saved_at_ms),
        })
    }

    pub fn submit_inspect_health(&mut self, project_path: PathBuf) -> Result<u64, String> {
        self.submit_project_task(
            format!("Check {}", file_name(&project_path)),
            move |job_id| JobEvent::HealthInspected {
                job_id,
                health: Box::new(inspect_health(&project_path)),
            },
        )
    }

    pub fn submit_check_recent(&mut self, paths: Vec<PathBuf>) -> Result<u64, String> {
        self.submit_project_task("Check recent files".into(), |job_id| {
            JobEvent::RecentSourcesChecked {
                job_id,
                missing: paths.into_iter().filter(|path| !path.is_file()).collect(),
            }
        })
    }

    pub fn submit_recover_project(&mut self, project_path: PathBuf) -> Result<u64, String> {
        self.submit_project_task(format!("Recover {}", file_name(&project_path)), |job_id| {
            JobEvent::ProjectRecovered {
                job_id,
                result: recover_project(&project_path),
                project_path,
            }
        })
    }

    /// Requests cancellation of the currently active job, acknowledging immediately.
    pub(crate) fn let_user_cancel(&mut self, job_id: u64, cancellation: CancellationToken) {
        self.view_cancellation = Some((job_id, cancellation));
    }

    pub fn request_cancel(&mut self) -> bool {
        let _ = self.sink.cancel_active();
        let _ = self.workflow_sink.cancel_active();
        let mut acked = false;
        for (job_id, token) in self
            .active_cancellation
            .iter()
            .chain(&self.view_cancellation)
        {
            token.cancel();
            if let Some(rec) = self.records.iter_mut().find(|r| r.id == *job_id)
                && rec.state.is_active()
            {
                let stage = match rec.state {
                    JobState::Running { stage } | JobState::CancelRequested { stage } => stage,
                    _ => JobStage::Queued,
                };
                rec.state = JobState::CancelRequested { stage };
                acked = true;
            }
        }
        acked
    }

    pub fn next_event(&mut self) -> Option<Arrival<JobEvent>> {
        let arrival = self.sessions.receive(self.event_rx.try_recv().ok()?);
        let (Arrival::Current(event) | Arrival::Opening(event) | Arrival::Late(event)) = &arrival;
        self.record_event(event);
        Some(arrival)
    }

    fn record_event(&mut self, event: &JobEvent) {
        match event {
            JobEvent::Stage { job_id, stage } => {
                if let Some(rec) = self.records.iter_mut().find(|r| r.id == *job_id)
                    && rec.state.is_active()
                {
                    if rec.started_at.is_none() {
                        let now = Instant::now();
                        rec.started_at = Some(now);
                        rec.queue_delay_ms =
                            Some(now.duration_since(rec.queued_at).as_secs_f64() * 1000.0);
                    }
                    rec.state = match rec.state {
                        JobState::CancelRequested { .. } => {
                            JobState::CancelRequested { stage: *stage }
                        }
                        _ => JobState::Running { stage: *stage },
                    };
                }
            }
            JobEvent::SourceLoaded {
                job_id, bytes_read, ..
            } => {
                self.finish_record(*job_id, JobState::Completed, Some(*bytes_read));
            }
            JobEvent::GraphCommitted { job_id, .. }
            | JobEvent::WorkflowCommitted { job_id, .. } => {
                self.finish_record(*job_id, JobState::Completed, None);
            }
            JobEvent::ExportCompleted { job_id, artifacts } => {
                let bytes: u64 = artifacts.iter().map(|a| a.bytes as u64).sum();
                self.finish_record(*job_id, JobState::Completed, Some(bytes));
            }
            JobEvent::ProjectReviewed { job_id, result, .. } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::ComparisonIterationLoaded { job_id, .. } => {
                self.finish_record(*job_id, JobState::Completed, None);
            }
            JobEvent::ProposalsLoaded { job_id, result, .. } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::ProposalDecided { job_id, result, .. }
            | JobEvent::ProjectRecovered { job_id, result, .. } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::ProjectSaved { job_id, result } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::Autosaved { job_id, result, .. } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::AutosaveDeleted { job_id, result } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::HealthInspected { job_id, .. }
            | JobEvent::RecentSourcesChecked { job_id, .. } => {
                self.finish_record(*job_id, JobState::Completed, None);
            }
            JobEvent::PictureSaved { job_id, result } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::VolumeSampled { job_id, result } => {
                self.finish_record(*job_id, outcome(result), None);
            }
            JobEvent::Cancelled { job_id, .. } => {
                self.finish_record(*job_id, JobState::Cancelled, None);
            }
            JobEvent::Failed { job_id, error, .. } => {
                self.finish_record(*job_id, JobState::Failed(error.clone()), None);
            }
            JobEvent::CatalogDiscovered { .. } => {}
        }
    }

    fn push_record(&mut self, record: JobRecord) {
        self.records.push(record);
        if self.records.len() > 64 {
            self.records.remove(0);
        }
    }

    fn finish_record(&mut self, job_id: u64, terminal: JobState, bytes_decoded: Option<u64>) {
        if self
            .active_cancellation
            .as_ref()
            .is_some_and(|(id, _)| *id == job_id)
        {
            self.active_cancellation = None;
        }
        if let Some(rec) = self.records.iter_mut().find(|r| r.id == job_id)
            && rec.state.is_active()
        {
            let now = Instant::now();
            rec.finished_at = Some(now);
            let start = rec.started_at.unwrap_or(rec.queued_at);
            rec.elapsed_ms = Some(now.duration_since(start).as_secs_f64() * 1000.0);
            if bytes_decoded.is_some() {
                rec.bytes_decoded = bytes_decoded;
            }
            rec.state = terminal;
        }
    }
}

fn outcome<T, E: ToString>(result: &Result<T, E>) -> JobState {
    match result {
        Ok(_) => JobState::Completed,
        Err(error) => JobState::Failed(error.to_string()),
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| "project".into(), |name| name.to_string_lossy().into())
}

fn catalog_from_dataset(dataset: &Dataset) -> VtuCatalog {
    let fields = dataset
        .fields
        .iter()
        .map(|f| {
            let expected_tuples = match f.association {
                isogaze_core::Association::Point => dataset.points.len(),
                isogaze_core::Association::Cell => dataset.cells.types.len(),
            };
            FieldCatalogEntry {
                name: f.name.clone(),
                association: f.association,
                dtype: f.values.dtype(),
                components: f.components,
                declared_tuples: Some(f.tuple_count()),
                expected_tuples,
            }
        })
        .collect();
    VtuCatalog {
        schema_version: dataset.schema_version,
        number_of_points: dataset.points.len(),
        number_of_cells: dataset.cells.types.len(),
        points: None,
        cells: None,
        fields,
    }
}

fn sleep_cancellable(duration: Duration, cancel: &CancellationToken) -> bool {
    if duration.is_zero() {
        return !cancel.is_cancelled();
    }
    let start = Instant::now();
    while start.elapsed() < duration {
        if cancel.is_cancelled() {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
    !cancel.is_cancelled()
}

struct SessionEvents<'a> {
    session: SessionId,
    sender: &'a Sender<FromSession<JobEvent>>,
}

impl SessionEvents<'_> {
    fn send(&self, event: JobEvent) {
        let _ = self.sender.send(FromSession::new(self.session, event));
    }
}

fn worker_loop(
    receiver: isogaze_core::graph::JobReceiver<(SessionId, WorkerCommand)>,
    event_tx: Sender<FromSession<JobEvent>>,
    sink: Arc<PublicationSink<GraphOutputs>>,
    workflow_sink: Arc<PublicationSink<WorkflowRun>>,
) {
    loop {
        match receiver.try_receive() {
            Ok((session, command)) => {
                let events = SessionEvents {
                    session,
                    sender: &event_tx,
                };
                let (job_id, revision) = command.identity();
                let finished = catch_unwind(AssertUnwindSafe(|| {
                    handle_command(command, &events, &sink, &workflow_sink);
                }));
                if let Err(panic) = finished {
                    events.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: format!(
                            "Isogaze stopped this job because of an internal error: {}",
                            panic_text(panic.as_ref())
                        ),
                    });
                }
            }
            Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(4)),
            Err(mpsc::TryRecvError::Disconnected) => break,
        }
    }
}

fn handle_command(
    cmd: WorkerCommand,
    event_tx: &SessionEvents,
    sink: &Arc<PublicationSink<GraphOutputs>>,
    workflow_sink: &Arc<PublicationSink<WorkflowRun>>,
) {
    match cmd {
        WorkerCommand::OpenSource {
            job_id,
            revision,
            path,
            cancellation,
            artificial_delay,
            budgets,
        } => {
            if cancellation.is_cancelled() {
                event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            let budgets = match budgets {
                Ok(budgets) => budgets,
                Err(error) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: format!("refused: resource budgets are unavailable: {error}"),
                    });
                    return;
                }
            };
            let kind = match classify_source_path(&path) {
                Ok(kind) => kind,
                Err(err) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err,
                    });
                    return;
                }
            };
            event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Indexing,
            });
            if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }

            let (kind, vtu_admission) = if kind == SourceKind::VtuAscii {
                match budgets.admit_vtu(&path) {
                    Err(AdmissionError::Vtu(error)) if is_extended_vtu(&error) => {
                        (SourceKind::NativeMesh(Format::Vtu), None)
                    }
                    admission => (kind, Some(admission)),
                }
            } else {
                (kind, None)
            };

            match kind {
                SourceKind::VtuAscii | SourceKind::PvdCollection => {
                    let admitted = match kind {
                        SourceKind::VtuAscii => vtu_admission.expect("VTU source was sized"),
                        _ => budgets.admit_pvd_series(&path),
                    };
                    let admission = match admitted {
                        Ok(admission) => admission,
                        Err(error) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: error.to_string(),
                            });
                            return;
                        }
                    };
                    let catalog_res = match kind {
                        SourceKind::VtuAscii => catalog_vtu_ascii(&path).map_err(|e| e.to_string()),
                        SourceKind::PvdCollection => catalog_vtu_series(&path)
                            .map(|pvd| pvd.reference_frame)
                            .map_err(|e| e.to_string()),
                        _ => unreachable!(),
                    };
                    match catalog_res {
                        Ok(catalog) => {
                            event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog,
                            });
                        }
                        Err(error) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error,
                            });
                            return;
                        }
                    }

                    event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Decoding,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        event_tx.send(JobEvent::Cancelled { job_id, revision });
                        return;
                    }

                    let bytes_read = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    match open_source(&path) {
                        Ok(opened) => {
                            if cancellation.is_cancelled() {
                                event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            let dataset = opened
                                .frame_dataset(0)
                                .expect("validated OpenedSource always has frame 0");
                            let time_series = match &opened {
                                OpenedSource::Series { series, .. } => {
                                    Some(Arc::new(series.clone()))
                                }
                                OpenedSource::Static { .. } => None,
                            };
                            let default_project = default_project_for_source(
                                &opened,
                                path.with_file_name("isogaze-desktop-preview.isogaze.json"),
                            );
                            event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: Some(Arc::new(opened)),
                                default_project: default_project.ok().map(Box::new),
                                dataset,
                                time_series,
                                boundary_flow: None,
                                admission: Some(Arc::new(admission)),
                                bytes_read,
                            });
                        }
                        Err(err) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: err.to_string(),
                            });
                        }
                    }
                }
                SourceKind::VtmMultiblock => {
                    let catalog =
                        match MultiblockCatalog::open_with_persistent_index(&path, &cancellation) {
                            Ok((cat, _)) => cat,
                            Err(MultiblockError::Cancelled) => {
                                event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            Err(err) => {
                                event_tx.send(JobEvent::Failed {
                                    job_id,
                                    revision,
                                    error: err.to_string(),
                                });
                                return;
                            }
                        };
                    let Some(first) = catalog.block(0) else {
                        event_tx.send(JobEvent::Failed {
                            job_id,
                            revision,
                            error: "multiblock manifest contains no dataset leaves".to_string(),
                        });
                        return;
                    };
                    event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Decoding,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        event_tx.send(JobEvent::Cancelled { job_id, revision });
                        return;
                    }
                    let leaf_bytes = std::fs::metadata(path.with_file_name(&first.file))
                        .map(|m| m.len())
                        .unwrap_or(0);
                    let mut admission = match budgets.admit_decode(
                        SourceEstimate {
                            points: 0,
                            cells: 0,
                            file_bytes: leaf_bytes.saturating_mul(4),
                        },
                        &path.display().to_string(),
                    ) {
                        Ok(admission) => admission,
                        Err(error) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: error.to_string(),
                            });
                            return;
                        }
                    };
                    match catalog.read_block_cancellable(&first.indices, 1, None, &cancellation) {
                        Ok(dataset) => {
                            if let Err(error) = admission.extend(
                                &budgets,
                                isogaze_core::resources::Resources {
                                    shared: SourceEstimate::from_dataset(&dataset).render_shared(),
                                    ..Default::default()
                                },
                                &path.display().to_string(),
                            ) {
                                event_tx.send(JobEvent::Failed {
                                    job_id,
                                    revision,
                                    error: error.to_string(),
                                });
                                return;
                            }
                            let vtu_catalog = catalog_from_dataset(&dataset);
                            event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog: vtu_catalog,
                            });
                            event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: None,
                                default_project: None,
                                dataset: Arc::new(dataset),
                                time_series: None,
                                boundary_flow: None,
                                admission: Some(Arc::new(admission)),
                                bytes_read: catalog.manifest_bytes_read,
                            });
                        }
                        Err(MultiblockError::Cancelled) => {
                            event_tx.send(JobEvent::Cancelled { job_id, revision });
                        }
                        Err(err) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: err.to_string(),
                            });
                        }
                    }
                }
                SourceKind::SolverResult | SourceKind::NativeMesh(_) => {
                    let bytes_read = std::fs::metadata(&path).map_or(0, |found| found.len());
                    let what = path.display().to_string();
                    let memory = match kind {
                        SourceKind::NativeMesh(_) => DECODE_RESERVATION,
                        _ => bytes_read.saturating_mul(RESULT_MEMORY_PER_BYTE),
                    };
                    let read = budgets
                        .reserve(
                            Resources {
                                memory,
                                disk: 0,
                                shared: 0,
                            },
                            &what,
                        )
                        .map_err(|error| error.to_string())
                        .and_then(|_reading| {
                            let (dataset, series, remaining_field_bytes, boundary_flow) = match kind
                            {
                                SourceKind::NativeMesh(Format::Frd) => {
                                    let frames = read_frd_frames(&path, 1)
                                        .map_err(|error| error.to_string())?;
                                    let dataset = frames[0].dataset.clone();
                                    let fields = frames
                                        .iter()
                                        .skip(1)
                                        .map(|frame| {
                                            SourceEstimate::from_dataset(&frame.dataset).file_bytes
                                        })
                                        .sum();
                                    let series = (frames.len() > 1).then(|| {
                                        Arc::new(TimeSeries {
                                            frames: frames
                                                .into_iter()
                                                .map(|frame| isogaze_core::vtk_series::Frame {
                                                    time: frame.time,
                                                    dataset: frame.dataset,
                                                })
                                                .collect(),
                                        })
                                    });
                                    (dataset, series, fields, None)
                                }
                                SourceKind::NativeMesh(format) => (
                                    Arc::new(
                                        read_mesh(&path, format, 1)
                                            .map_err(|error| error.to_string())?,
                                    ),
                                    None,
                                    0,
                                    None,
                                ),
                                _ => {
                                    let view = read_solver_view(&path, &cancellation)
                                        .map_err(|error| error.to_string())?;
                                    (
                                        Arc::new(view.dataset),
                                        None,
                                        0,
                                        view.boundary_flow.map(Arc::new),
                                    )
                                }
                            };
                            let mut estimate = SourceEstimate::from_dataset(&dataset);
                            estimate.file_bytes += remaining_field_bytes;
                            let admission = budgets
                                .admit_estimate(estimate, 1, &what)
                                .map_err(|error| error.to_string())?;
                            Ok((dataset, series, admission, boundary_flow))
                        });
                    if cancellation.is_cancelled() {
                        event_tx.send(JobEvent::Cancelled { job_id, revision });
                        return;
                    }
                    match read {
                        Ok((dataset, time_series, admission, boundary_flow)) => {
                            event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog: catalog_from_dataset(&dataset),
                            });
                            event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: None,
                                default_project: None,
                                dataset,
                                time_series,
                                boundary_flow,
                                admission: Some(Arc::new(admission)),
                                bytes_read,
                            });
                        }
                        Err(error) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error,
                            });
                        }
                    }
                }
                SourceKind::OpenFoam
                | SourceKind::VtkHdf
                | SourceKind::Exodus
                | SourceKind::VtkCompatibility(_) => {
                    let Some(format) = AdapterFormat::detect_from_path(&path) else {
                        event_tx.send(JobEvent::Failed {
                            job_id,
                            revision,
                            error: format!("cannot detect adapter format for {}", path.display()),
                        });
                        return;
                    };
                    let config = match AdapterConfig::discover_default() {
                        Ok(cfg) => cfg,
                        Err(err) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: err.to_string(),
                            });
                            return;
                        }
                    };
                    let inspected =
                        match inspect_adapter(&config, format.as_str(), &path, &cancellation) {
                            Ok(cat) => cat,
                            Err(AdapterError::Resource(ResourceError::Cancelled)) => {
                                event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            Err(err) => {
                                event_tx.send(JobEvent::Failed {
                                    job_id,
                                    revision,
                                    error: err.to_string(),
                                });
                                return;
                            }
                        };
                    event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Decoding,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        event_tx.send(JobEvent::Cancelled { job_id, revision });
                        return;
                    }
                    let block = inspected.default_block.or_else(|| {
                        matches!(
                            format,
                            AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed
                        )
                        .then(|| "internalMesh".to_string())
                    });
                    let request = AdapterRequest {
                        format: format.as_str().to_string(),
                        source: path.clone(),
                        block,
                        object_kind: None,
                        time: inspected.times.first().copied(),
                        fields: None,
                        extent: None,
                    };
                    let authority = SourceGeneration::default();
                    match read_adapter(
                        &config,
                        &request,
                        budgets.budget(),
                        &cancellation,
                        &authority,
                        authority.current(),
                    ) {
                        Ok(result) => {
                            let render = match budgets.admit_estimate(
                                SourceEstimate::from_dataset(&result.dataset),
                                1,
                                &path.display().to_string(),
                            ) {
                                Ok(render) => render,
                                Err(error) => {
                                    event_tx.send(JobEvent::Failed {
                                        job_id,
                                        revision,
                                        error: error.to_string(),
                                    });
                                    return;
                                }
                            };
                            let vtu_catalog = catalog_from_dataset(&result.dataset);
                            event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog: vtu_catalog,
                            });
                            let bytes_read = result.output_bytes;
                            let dataset = Arc::new(result.dataset);
                            event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: None,
                                default_project: None,
                                dataset,
                                time_series: None,
                                boundary_flow: None,
                                admission: Some(Arc::new(render)),
                                bytes_read,
                            });
                        }
                        Err(AdapterError::Resource(ResourceError::Cancelled)) => {
                            event_tx.send(JobEvent::Cancelled { job_id, revision });
                        }
                        Err(err) => {
                            event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: if matches!(
                                    err,
                                    AdapterError::WorkerMemory { .. }
                                        | AdapterError::Resource(
                                            ResourceError::TooLarge | ResourceError::Busy
                                        )
                                ) {
                                    format!("refused: {err}; the current source was left unchanged")
                                } else {
                                    err.to_string()
                                },
                            });
                        }
                    }
                }
            }
        }
        WorkerCommand::RunGraph {
            job_id,
            graph,
            ticket,
            dataset,
            quality,
            time_frame,
            artificial_delay,
            budgets,
        } => {
            let revision = graph.revision;
            event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Computing,
            });
            if !sleep_cancellable(artificial_delay, ticket.cancellation()) {
                event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            let _memory = match reserve_for_graph(&budgets, &graph, &dataset) {
                Ok(lease) => lease,
                Err(error) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error,
                    });
                    return;
                }
            };
            let ready = (|| {
                let outputs = execute_graph_partial(
                    &graph,
                    dataset,
                    sink.authoritative_revision()?,
                    ticket.cancellation(),
                )?;
                let undeformed =
                    undeformed_outlines(&graph, ticket.cancellation(), &budgets, |node| {
                        outputs.get(&node).and_then(ExecutionOutput::dataset)
                    });
                let snapshot = sink.publish_ticket(&ticket, outputs)?;
                Ok((snapshot, undeformed))
            })();
            match ready {
                Ok((snapshot, undeformed)) => {
                    event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Uploading,
                    });
                    event_tx.send(JobEvent::GraphCommitted {
                        job_id,
                        graph,
                        snapshot,
                        workflow: None,
                        undeformed,
                        quality,
                        time_frame,
                    });
                }
                Err(
                    PublicationError::Cancelled { .. }
                    | PublicationError::StaleRevision { .. }
                    | PublicationError::Execution(
                        ExecutionError::Cancelled | ExecutionError::StaleRevision { .. },
                    ),
                ) => {
                    event_tx.send(JobEvent::Cancelled { job_id, revision });
                }
                Err(err) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err.to_string(),
                    });
                }
            }
        }
        WorkerCommand::RunWorkflow {
            job_id,
            project,
            source,
            ticket,
            time_frame,
            artificial_delay,
            budgets,
        } => {
            let revision = ticket.revision();
            let quality = from_core_quality(project.quality);
            event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Computing,
            });
            if !sleep_cancellable(artificial_delay, ticket.cancellation()) {
                event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            let reserved = displayed_dataset(&project, &source).and_then(|dataset| {
                let graph = build_workflow_graph(&project, dataset.source_generation, revision)
                    .map_err(|error| error.to_string())?;
                let lease = reserve_for_graph(&budgets, &graph, &dataset)?;
                Ok((graph, dataset, lease))
            });
            let (graph, dataset, _memory) = match reserved {
                Ok(run) => run,
                Err(error) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error,
                    });
                    return;
                }
            };
            let run = match execute_workflow(&project, &source, revision, ticket.cancellation()) {
                Ok(outputs) => Ok(Arc::new(outputs)),
                Err(WorkflowError::PartialGraph(outputs)) => Err(Arc::new(outputs)),
                Err(WorkflowError::Cancelled) => {
                    event_tx.send(JobEvent::Cancelled { job_id, revision });
                    return;
                }
                Err(error) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: error.to_string(),
                    });
                    return;
                }
            };
            let undeformed =
                undeformed_outlines(&graph, ticket.cancellation(), &budgets, |node| match &run {
                    Ok(outputs) => workflow_dataset(outputs, &dataset, node),
                    Err(outputs) => outputs.get(&node)?.dataset(),
                });
            match workflow_sink.publish_ticket(&ticket, run) {
                Ok(snapshot) => {
                    event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Uploading,
                    });
                    let read_sha256 = source.sha256().to_owned();
                    let event = match snapshot.output.as_ref() {
                        Ok(outputs) => JobEvent::WorkflowCommitted {
                            job_id,
                            project,
                            read_sha256,
                            quality,
                            time_frame,
                            undeformed,
                            snapshot: PublishedSnapshot {
                                revision,
                                graph_signature: snapshot.graph_signature,
                                output: Arc::clone(outputs),
                            },
                        },
                        Err(outputs) => JobEvent::GraphCommitted {
                            job_id,
                            graph,
                            quality,
                            time_frame,
                            workflow: Some((project, read_sha256)),
                            undeformed,
                            snapshot: PublishedSnapshot {
                                revision,
                                graph_signature: snapshot.graph_signature,
                                output: Arc::clone(outputs),
                            },
                        },
                    };
                    event_tx.send(event);
                }
                Err(
                    PublicationError::Cancelled { .. } | PublicationError::StaleRevision { .. },
                ) => {
                    event_tx.send(JobEvent::Cancelled { job_id, revision });
                }
                Err(error) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: error.to_string(),
                    });
                }
            }
        }
        WorkerCommand::RunExport {
            job_id,
            revision,
            outputs,
            project,
            source_sha256,
            request,
            cancellation,
            artificial_delay,
        } => {
            event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Exporting,
            });
            if !sleep_cancellable(artificial_delay, &cancellation) {
                event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            for dest in [
                request.history_csv.as_ref(),
                request.slice_csv.as_ref(),
                request.history_svg.as_ref(),
                request.history_png.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                if let Some(parent) = dest.parent()
                    && !parent.as_os_str().is_empty()
                    && let Err(err) = std::fs::create_dir_all(parent)
                {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err.to_string(),
                    });
                    return;
                }
            }
            match run_export_bundle(&outputs, &project, &source_sha256, &request, &cancellation) {
                Ok(artifacts) => {
                    event_tx.send(JobEvent::ExportCompleted { job_id, artifacts });
                }
                Err(ExportError::Cancelled) => {
                    event_tx.send(JobEvent::Cancelled { job_id, revision });
                }
                Err(err) => {
                    event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err.to_string(),
                    });
                }
            }
        }
        WorkerCommand::Project { job_id, task } => {
            event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Reading,
            });
            event_tx.send(task(job_id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{
        graph::{Node, NodeId, Operation},
        project::QualityMode,
        synthetic::unit_cube_pressure,
    };

    fn drain(manager: &mut JobManager) -> Vec<JobEvent> {
        std::iter::from_fn(|| manager.next_event())
            .map(|(Arrival::Current(event) | Arrival::Opening(event) | Arrival::Late(event))| event)
            .collect()
    }

    fn open_and_collect(manager: &mut JobManager, path: PathBuf) -> Vec<JobEvent> {
        manager.submit_open_source(path, Duration::ZERO).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            events.extend(drain(manager));
            if events.iter().any(|e| {
                matches!(
                    e,
                    JobEvent::SourceLoaded { .. }
                        | JobEvent::Failed { .. }
                        | JobEvent::Cancelled { .. }
                )
            }) {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        events
    }

    #[test]
    fn open_source_over_budget_is_refused_and_keeps_the_open_source_reserved() {
        let fixtures =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02");
        let cube = fixtures.join("f-cube.vtu");
        let mesh = fixtures.join("f-mesh.vtu");
        let one_cube = ProductBudgets::with_limits(isogaze_core::resources::Resources {
            memory: 20 * 1024 * 1024,
            disk: 0,
            shared: 40 * 1024 * 1024,
        });
        let budgets = Arc::new(one_cube);
        let mut manager = JobManager::with_budgets(8, Ok(Arc::clone(&budgets))).unwrap();

        let first = open_and_collect(&mut manager, cube.clone());
        let admission = first
            .into_iter()
            .find_map(|e| match e {
                JobEvent::SourceLoaded { admission, .. } => admission,
                _ => None,
            })
            .expect("first source loads under the budget");
        let held = budgets.held();
        assert_eq!(held, admission.reserved);
        assert!(held.memory > 0 && held.shared > 0);

        let second = open_and_collect(&mut manager, mesh);
        let error = second
            .iter()
            .find_map(|e| match e {
                JobEvent::Failed { error, .. } => Some(error.clone()),
                _ => None,
            })
            .expect("second source is refused");
        assert!(error.contains("refused"), "{error}");
        assert!(
            !second
                .iter()
                .any(|e| matches!(e, JobEvent::SourceLoaded { .. }))
        );
        assert_eq!(
            budgets.held(),
            held,
            "refusal must not disturb the open source"
        );

        drop(admission);
        assert_eq!(
            budgets.held(),
            isogaze_core::resources::Resources::default()
        );
        let third = open_and_collect(&mut manager, cube);
        assert!(
            third
                .iter()
                .any(|e| matches!(e, JobEvent::SourceLoaded { .. }))
        );
    }

    #[test]
    fn unavailable_budgets_refuse_every_open() {
        let cube = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu");
        let mut manager = JobManager::with_budgets(8, Err("bad override".into())).unwrap();
        let events = open_and_collect(&mut manager, cube);
        assert!(events.iter().any(|e| matches!(
            e,
            JobEvent::Failed { error, .. } if error.contains("budgets are unavailable")
        )));
    }

    #[test]
    fn cancelling_running_job_preserves_prior_committed_snapshot() {
        let mut manager = JobManager::new(8).unwrap();
        let ds1 = Arc::new(unit_cube_pressure(1).unwrap());
        let g1 = GraphRevision::build(
            1,
            vec![Node {
                id: NodeId(1),
                operation: Operation::Source { generation: 1 },
                inputs: vec![],
            }],
        )
        .unwrap();

        manager
            .submit_graph_run(
                "Initial commit",
                g1,
                ds1.clone(),
                RenderQuality::Exact,
                None,
                Duration::ZERO,
            )
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            let events = drain(&mut manager);
            if events
                .iter()
                .any(|e| matches!(e, JobEvent::GraphCommitted { .. }))
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(manager.committed_snapshot().unwrap().revision, 1);

        // Launch a delayed second revision, then cancel it while running.
        let g2 = GraphRevision::build(
            2,
            vec![
                Node {
                    id: NodeId(1),
                    operation: Operation::Source { generation: 1 },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(2),
                    operation: Operation::Surface,
                    inputs: vec![NodeId(1)],
                },
            ],
        )
        .unwrap();
        manager
            .submit_graph_run(
                "Delayed surface",
                g2,
                ds1,
                RenderQuality::Exact,
                None,
                Duration::from_millis(200),
            )
            .unwrap();
        thread::sleep(Duration::from_millis(25));
        assert!(manager.request_cancel());

        let deadline = Instant::now() + Duration::from_secs(2);
        let mut saw_cancel = false;
        while Instant::now() < deadline {
            for ev in drain(&mut manager) {
                if matches!(ev, JobEvent::Cancelled { revision: 2, .. }) {
                    saw_cancel = true;
                }
            }
            if saw_cancel {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(saw_cancel);
        assert_eq!(manager.committed_snapshot().unwrap().revision, 1);
    }

    #[test]
    fn workflow_publishes_independent_nodes_when_a_filter_fails() {
        let path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        let source = Arc::new(open_source(&path).unwrap());
        let mut project =
            default_project_for_source(&source, path.with_file_name("p.json")).unwrap();
        project.contour.field = "absent".into();
        let mut chain = isogaze_core::filters::FilterChain::default();
        chain.inputs.insert(5, 4);
        chain.store(&mut project).unwrap();

        let mut manager = JobManager::new(8).unwrap();
        manager
            .submit_workflow_run("Partial graph", project, source, None, Duration::ZERO)
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            for event in drain(&mut manager) {
                if let JobEvent::GraphCommitted {
                    snapshot, workflow, ..
                } = event
                {
                    assert!(workflow.is_some());
                    assert!(snapshot.output[&NodeId(2)].dataset().is_some());
                    assert!(
                        snapshot.output[&NodeId(4)]
                            .failure()
                            .unwrap()
                            .reason
                            .contains("absent")
                    );
                    assert_eq!(
                        snapshot.output[&NodeId(5)].failure().unwrap().upstream,
                        Some(NodeId(4))
                    );
                    return;
                }
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("partial workflow did not publish");
    }

    #[test]
    fn cancelling_running_shared_workflow_preserves_prior_exact_outputs() {
        let pvd = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-03/openfoam-channel/channel.pvd");
        let source = Arc::new(open_source(&pvd).unwrap());
        let project = default_project_for_source(&source, pvd.with_file_name("p.json")).unwrap();

        let mut manager = JobManager::new(8).unwrap();
        manager
            .submit_workflow_run(
                "Exact channel",
                project.clone(),
                source.clone(),
                None,
                Duration::ZERO,
            )
            .unwrap();

        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if drain(&mut manager)
                .iter()
                .any(|e| matches!(e, JobEvent::WorkflowCommitted { .. }))
            {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let first = manager.committed_workflow_snapshot().unwrap();
        assert_eq!(first.revision, 1);
        assert_eq!(first.output.quality, QualityMode::Exact);

        let mut preview_proj = project;
        preview_proj.quality = QualityMode::Preview;
        manager
            .submit_workflow_run(
                "Delayed preview",
                preview_proj,
                source,
                None,
                Duration::from_millis(200),
            )
            .unwrap();
        thread::sleep(Duration::from_millis(25));
        assert!(manager.request_cancel());

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut cancelled = false;
        while Instant::now() < deadline {
            if drain(&mut manager)
                .iter()
                .any(|e| matches!(e, JobEvent::Cancelled { revision: 2, .. }))
            {
                cancelled = true;
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(cancelled);
        let after = manager.committed_workflow_snapshot().unwrap();
        assert_eq!(after.revision, 1);
        assert_eq!(after.output.quality, QualityMode::Exact);
    }
}
