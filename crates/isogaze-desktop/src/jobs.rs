//! Bounded async job runner, cancellation, stage reporting, and atomic publication.
//!
//! Wraps [`isogaze_core::graph::bounded_job_queue`], [`isogaze_core::graph::CancellationToken`],
//! [`isogaze_core::publication::PublicationSink`], [`isogaze_core::workflow`], and
//! [`isogaze_core::export`] to enforce `docs/runtime/jobs.md`:
//! - Terminal once (`Completed` / `Cancelled` / `Failed`).
//! - Immediate cancel acknowledgement (`CancelRequested`) independent of worker drain.
//! - Prior committed output and export destinations preserved unchanged on cancel or failure.

use std::path::PathBuf;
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
    admission::{ProductBudgets, SourceAdmission, SourceEstimate},
    catalog::{FieldCatalogEntry, VtuCatalog, catalog_vtu_ascii},
    export::{ExportArtifact, ExportError},
    graph::{CancellationToken, GraphRevision, SubmitError, bounded_job_queue},
    project::{LoadedProject, PreviewProject},
    publication::{
        GraphOutputs, PublicationError, PublicationSink, PublicationTicket, PublishedSnapshot,
        execute_ticket_and_publish,
    },
    resources::ResourceError,
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
    vtk_series::{SourceGeneration, TimeSeries, catalog_vtu_series},
    workflow::{
        OpenedSource, WorkflowError, WorkflowOutputs, build_workflow_graph, execute_workflow,
        open_source,
    },
};

use isogaze_pipeline::{
    AgentJournal, CaseDocument, JournalTail, MeshJob, ParameterValue, PipelineDocument, Proposal,
    ProposalStore, ResultCurrency, StageStoreSnapshot, inspect_project_currency,
};
use isogaze_verify::{ReportError, VerificationReport};

use crate::comparison_panel::{ComparisonSlot, InputParam, InputValue, IterationSnapshot};
use crate::hooks::ExportRequest;
use crate::native_open::{SourceKind, classify_source_path};
use crate::proposal_review_panel::ProposalView;
use crate::render::RenderQuality;
use crate::workflow_bridge::{from_core_quality, run_export_bundle};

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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewJobKind {
    InspectPipeline(PathBuf),
    LoadProposals(PathBuf),
    DecideProposal(PathBuf),
}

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
        dataset: Arc<Dataset>,
        time_series: Option<Arc<TimeSeries>>,
        admission: Option<Arc<SourceAdmission>>,
        bytes_read: u64,
    },
    GraphCommitted {
        job_id: u64,
        graph: GraphRevision,
        snapshot: PublishedSnapshot<GraphOutputs>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
    },
    WorkflowCommitted {
        job_id: u64,
        project: Box<PreviewProject>,
        snapshot: PublishedSnapshot<WorkflowOutputs>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
    },
    ExportCompleted {
        job_id: u64,
        artifacts: Vec<ExportArtifact>,
    },
    PipelineProjectInspected {
        job_id: u64,
        project_path: PathBuf,
        has_pipeline: bool,
        snapshot: StageStoreSnapshot,
        report: Box<Result<VerificationReport, String>>,
        unfinished_run: bool,
        currency: ResultCurrency,
        iteration: Box<IterationSnapshot>,
        loaded_preview: Option<Box<LoadedProject>>,
    },
    ComparisonIterationLoaded {
        job_id: u64,
        slot: ComparisonSlot,
        iteration: Box<IterationSnapshot>,
    },
    ProposalsAndJournalLoaded {
        job_id: u64,
        project_path: PathBuf,
        proposals: Vec<ProposalView>,
        unreadable_proposals: Vec<String>,
        journal: JournalTail,
    },
    ProposalDecided {
        job_id: u64,
        project_path: PathBuf,
        message: String,
        is_error: bool,
    },
    ReviewJobFailed {
        job_id: u64,
        kind: ReviewJobKind,
        error: String,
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
    },
    RunWorkflow {
        job_id: u64,
        project: Box<PreviewProject>,
        source: Arc<OpenedSource>,
        ticket: PublicationTicket,
        time_frame: Option<(usize, u64)>,
        artificial_delay: Duration,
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
    InspectPipelineProject {
        job_id: u64,
        project_path: PathBuf,
        cancellation: CancellationToken,
    },
    LoadComparisonIteration {
        job_id: u64,
        slot: ComparisonSlot,
        project_path: PathBuf,
        cancellation: CancellationToken,
    },
    LoadProposalsAndJournal {
        job_id: u64,
        project_path: PathBuf,
        cancellation: CancellationToken,
    },
    DecideProposal {
        job_id: u64,
        project_path: PathBuf,
        proposal: Box<Proposal>,
        approve: bool,
        engineer: String,
        reason: Option<String>,
    },
}

/// Bounded worker coordinator owning `PublicationSink` instances and job history.
pub struct JobManager {
    submitter: isogaze_core::graph::JobSubmitter<WorkerCommand>,
    event_rx: Receiver<JobEvent>,
    sink: Arc<PublicationSink<GraphOutputs>>,
    workflow_sink: Arc<PublicationSink<WorkflowOutputs>>,
    active_cancellation: Option<(u64, CancellationToken)>,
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
        let (submitter, receiver) = bounded_job_queue::<WorkerCommand>(queue_capacity)?;
        let (event_tx, event_rx) = mpsc::channel();
        let sink = Arc::new(PublicationSink::<GraphOutputs>::new());
        let workflow_sink = Arc::new(PublicationSink::<WorkflowOutputs>::new());
        let worker_sink = Arc::clone(&sink);
        let worker_wf_sink = Arc::clone(&workflow_sink);

        thread::Builder::new()
            .name("isogaze-desktop-worker".to_string())
            .spawn(move || worker_loop(receiver, event_tx, worker_sink, worker_wf_sink))
            .expect("failed to spawn desktop worker thread");

        Ok(Self {
            submitter,
            event_rx,
            sink,
            workflow_sink,
            active_cancellation: None,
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
        self.workflow_sink.snapshot().ok().flatten()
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

    /// Submits an async source open job (`.vtu` catalog+payload or `.pvd` series).
    pub fn submit_open_source(
        &mut self,
        path: PathBuf,
        artificial_delay: Duration,
    ) -> Result<u64, SubmitError> {
        if let Some((_, prev_token)) = self.active_cancellation.take() {
            prev_token.cancel();
        }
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
        self.submitter.try_submit(cmd)?;
        self.active_cancellation = Some((job_id, cancellation));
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
        };
        if let Err(err) = self.submitter.try_submit(cmd) {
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
    /// atomic [`PublicationSink<WorkflowOutputs>`] publication.
    pub fn submit_workflow_run(
        &mut self,
        label: impl Into<String>,
        project: PreviewProject,
        source: Arc<OpenedSource>,
        time_frame: Option<(usize, u64)>,
        artificial_delay: Duration,
    ) -> Result<u64, String> {
        project.validate().map_err(|e| e.to_string())?;
        let frame_idx = project
            .selected_time
            .and_then(|t| source.nearest_frame_index(t))
            .unwrap_or(project.selected_frame_index);
        let dataset = source
            .frame_dataset(frame_idx)
            .ok_or_else(|| format!("frame index {frame_idx} out of range"))?;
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
        };
        if let Err(err) = self.submitter.try_submit(cmd) {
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
        self.submitter.try_submit(cmd).map_err(|e| e.to_string())?;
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

    pub fn submit_inspect_pipeline_project(
        &mut self,
        project_path: PathBuf,
    ) -> Result<u64, String> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let cancellation = CancellationToken::default();
        let label = format!(
            "Inspect {}",
            project_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
        );
        let cmd = WorkerCommand::InspectPipelineProject {
            job_id,
            project_path,
            cancellation,
        };
        self.submitter.try_submit(cmd).map_err(|e| e.to_string())?;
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

    pub fn submit_load_comparison_iteration(
        &mut self,
        slot: ComparisonSlot,
        project_path: PathBuf,
    ) -> Result<u64, String> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let cancellation = CancellationToken::default();
        let label = format!(
            "Load {} ({})",
            slot.label(),
            project_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
        );
        let cmd = WorkerCommand::LoadComparisonIteration {
            job_id,
            slot,
            project_path,
            cancellation,
        };
        self.submitter.try_submit(cmd).map_err(|e| e.to_string())?;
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

    pub fn submit_load_proposals_and_journal(
        &mut self,
        project_path: PathBuf,
    ) -> Result<u64, String> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let cancellation = CancellationToken::default();
        let label = format!(
            "Proposals {}",
            project_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("project")
        );
        let cmd = WorkerCommand::LoadProposalsAndJournal {
            job_id,
            project_path,
            cancellation,
        };
        self.submitter.try_submit(cmd).map_err(|e| e.to_string())?;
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

    pub fn submit_decide_proposal(
        &mut self,
        project_path: PathBuf,
        proposal: Proposal,
        approve: bool,
        engineer: String,
        reason: Option<String>,
    ) -> Result<u64, String> {
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let action_label = if approve { "Approve" } else { "Reject" };
        let label = format!("{action_label} {}", proposal.id);
        let cmd = WorkerCommand::DecideProposal {
            job_id,
            project_path,
            proposal: Box::new(proposal),
            approve,
            engineer,
            reason,
        };
        self.submitter.try_submit(cmd).map_err(|e| e.to_string())?;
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

    /// Requests cancellation of the currently active job, acknowledging immediately.
    pub fn request_cancel(&mut self) -> bool {
        let _ = self.sink.cancel_active();
        let _ = self.workflow_sink.cancel_active();
        let mut acked = false;
        if let Some((job_id, token)) = &self.active_cancellation {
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

    /// Drains all pending worker events, updating [`JobRecord`] timings and terminal states.
    pub fn poll_events(&mut self) -> Vec<JobEvent> {
        let mut events = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            match &ev {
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
                JobEvent::PipelineProjectInspected { job_id, .. }
                | JobEvent::ComparisonIterationLoaded { job_id, .. }
                | JobEvent::ProposalsAndJournalLoaded { job_id, .. }
                | JobEvent::ProposalDecided { job_id, .. } => {
                    self.finish_record(*job_id, JobState::Completed, None);
                }
                JobEvent::Cancelled { job_id, .. } => {
                    self.finish_record(*job_id, JobState::Cancelled, None);
                }
                JobEvent::Failed { job_id, error, .. } => {
                    self.finish_record(*job_id, JobState::Failed(error.clone()), None);
                }
                JobEvent::ReviewJobFailed { job_id, error, .. } => {
                    self.finish_record(*job_id, JobState::Failed(error.clone()), None);
                }
                JobEvent::CatalogDiscovered { .. } => {}
            }
            events.push(ev);
        }
        events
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

fn worker_loop(
    receiver: isogaze_core::graph::JobReceiver<WorkerCommand>,
    event_tx: Sender<JobEvent>,
    sink: Arc<PublicationSink<GraphOutputs>>,
    workflow_sink: Arc<PublicationSink<WorkflowOutputs>>,
) {
    loop {
        match receiver.try_receive() {
            Ok(cmd) => handle_command(cmd, &event_tx, &sink, &workflow_sink),
            Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(4)),
            Err(mpsc::TryRecvError::Disconnected) => break,
        }
    }
}

fn handle_command(
    cmd: WorkerCommand,
    event_tx: &Sender<JobEvent>,
    sink: &Arc<PublicationSink<GraphOutputs>>,
    workflow_sink: &Arc<PublicationSink<WorkflowOutputs>>,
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
                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            let budgets = match budgets {
                Ok(budgets) => budgets,
                Err(error) => {
                    let _ = event_tx.send(JobEvent::Failed {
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
                    let _ = event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err,
                    });
                    return;
                }
            };
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Indexing,
            });
            if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }

            match kind {
                SourceKind::VtuAscii | SourceKind::PvdCollection => {
                    let admitted = match kind {
                        SourceKind::VtuAscii => budgets.admit_vtu(&path),
                        _ => budgets.admit_pvd_series(&path),
                    };
                    let admission = match admitted {
                        Ok(admission) => admission,
                        Err(error) => {
                            let _ = event_tx.send(JobEvent::Failed {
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
                            let _ = event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog,
                            });
                        }
                        Err(error) => {
                            let _ = event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error,
                            });
                            return;
                        }
                    }

                    let _ = event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Decoding,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                        return;
                    }

                    let bytes_read = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                    match open_source(&path) {
                        Ok(opened) => {
                            if cancellation.is_cancelled() {
                                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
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
                            let _ = event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: Some(Arc::new(opened)),
                                dataset,
                                time_series,
                                admission: Some(Arc::new(admission)),
                                bytes_read,
                            });
                        }
                        Err(err) => {
                            let _ = event_tx.send(JobEvent::Failed {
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
                                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            Err(err) => {
                                let _ = event_tx.send(JobEvent::Failed {
                                    job_id,
                                    revision,
                                    error: err.to_string(),
                                });
                                return;
                            }
                        };
                    let Some(first) = catalog.block(0) else {
                        let _ = event_tx.send(JobEvent::Failed {
                            job_id,
                            revision,
                            error: "multiblock manifest contains no dataset leaves".to_string(),
                        });
                        return;
                    };
                    let _ = event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Decoding,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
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
                            let _ = event_tx.send(JobEvent::Failed {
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
                                let _ = event_tx.send(JobEvent::Failed {
                                    job_id,
                                    revision,
                                    error: error.to_string(),
                                });
                                return;
                            }
                            let vtu_catalog = catalog_from_dataset(&dataset);
                            let _ = event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog: vtu_catalog,
                            });
                            let _ = event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: None,
                                dataset: Arc::new(dataset),
                                time_series: None,
                                admission: Some(Arc::new(admission)),
                                bytes_read: catalog.manifest_bytes_read,
                            });
                        }
                        Err(MultiblockError::Cancelled) => {
                            let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                        }
                        Err(err) => {
                            let _ = event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: err.to_string(),
                            });
                        }
                    }
                }
                SourceKind::OpenFoam | SourceKind::VtkHdf | SourceKind::Exodus => {
                    let Some(format) = AdapterFormat::detect_from_path(&path) else {
                        let _ = event_tx.send(JobEvent::Failed {
                            job_id,
                            revision,
                            error: format!("cannot detect adapter format for {}", path.display()),
                        });
                        return;
                    };
                    let config = match AdapterConfig::discover_default() {
                        Ok(cfg) => cfg,
                        Err(err) => {
                            let _ = event_tx.send(JobEvent::Failed {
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
                                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            Err(err) => {
                                let _ = event_tx.send(JobEvent::Failed {
                                    job_id,
                                    revision,
                                    error: err.to_string(),
                                });
                                return;
                            }
                        };
                    let _ = event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Decoding,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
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
                                    let _ = event_tx.send(JobEvent::Failed {
                                        job_id,
                                        revision,
                                        error: error.to_string(),
                                    });
                                    return;
                                }
                            };
                            let vtu_catalog = catalog_from_dataset(&result.dataset);
                            let _ = event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog: vtu_catalog,
                            });
                            let bytes_read = result.output_bytes;
                            let dataset = Arc::new(result.dataset);
                            let _ = event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                opened_source: None,
                                dataset,
                                time_series: None,
                                admission: Some(Arc::new(render)),
                                bytes_read,
                            });
                        }
                        Err(AdapterError::Resource(ResourceError::Cancelled)) => {
                            let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                        }
                        Err(err) => {
                            let _ = event_tx.send(JobEvent::Failed {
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
        } => {
            let revision = graph.revision;
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Computing,
            });
            if !sleep_cancellable(artificial_delay, ticket.cancellation()) {
                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            match execute_ticket_and_publish(sink, &ticket, &graph, dataset) {
                Ok(snapshot) => {
                    let _ = event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Uploading,
                    });
                    let _ = event_tx.send(JobEvent::GraphCommitted {
                        job_id,
                        graph,
                        snapshot,
                        quality,
                        time_frame,
                    });
                }
                Err(
                    PublicationError::Cancelled { .. } | PublicationError::StaleRevision { .. },
                ) => {
                    let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                }
                Err(err) => {
                    let _ = event_tx.send(JobEvent::Failed {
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
        } => {
            let revision = ticket.revision();
            let quality = from_core_quality(project.quality);
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Computing,
            });
            if !sleep_cancellable(artificial_delay, ticket.cancellation()) {
                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
            match execute_workflow(&project, &source, revision, ticket.cancellation()) {
                Ok(outputs) => match workflow_sink.publish_ticket(&ticket, outputs) {
                    Ok(snapshot) => {
                        let _ = event_tx.send(JobEvent::Stage {
                            job_id,
                            stage: JobStage::Uploading,
                        });
                        let _ = event_tx.send(JobEvent::WorkflowCommitted {
                            job_id,
                            project,
                            snapshot,
                            quality,
                            time_frame,
                        });
                    }
                    Err(
                        PublicationError::Cancelled { .. } | PublicationError::StaleRevision { .. },
                    ) => {
                        let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                    }
                    Err(err) => {
                        let _ = event_tx.send(JobEvent::Failed {
                            job_id,
                            revision,
                            error: err.to_string(),
                        });
                    }
                },
                Err(WorkflowError::Cancelled) => {
                    let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                }
                Err(err) => {
                    let _ = event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err.to_string(),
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
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Exporting,
            });
            if !sleep_cancellable(artificial_delay, &cancellation) {
                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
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
                    let _ = event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err.to_string(),
                    });
                    return;
                }
            }
            match run_export_bundle(&outputs, &project, &source_sha256, &request, &cancellation) {
                Ok(artifacts) => {
                    let _ = event_tx.send(JobEvent::ExportCompleted { job_id, artifacts });
                }
                Err(ExportError::Cancelled) => {
                    let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                }
                Err(err) => {
                    let _ = event_tx.send(JobEvent::Failed {
                        job_id,
                        revision,
                        error: err.to_string(),
                    });
                }
            }
        }
        WorkerCommand::InspectPipelineProject {
            job_id,
            project_path,
            cancellation,
        } => {
            if cancellation.is_cancelled() {
                let _ = event_tx.send(JobEvent::Cancelled {
                    job_id,
                    revision: 0,
                });
                return;
            }
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Reading,
            });
            match inspect_pipeline_project_off_ui(&project_path) {
                Ok(inspected) => {
                    let _ = event_tx.send(JobEvent::PipelineProjectInspected {
                        job_id,
                        project_path: inspected.canonical,
                        has_pipeline: inspected.has_pipeline,
                        snapshot: inspected.snapshot,
                        report: Box::new(inspected.report),
                        unfinished_run: inspected.unfinished_run,
                        currency: inspected.currency,
                        iteration: Box::new(inspected.iteration),
                        loaded_preview: inspected.loaded_preview.map(Box::new),
                    });
                }
                Err(error) => {
                    let canonical = project_path
                        .canonicalize()
                        .unwrap_or_else(|_| project_path.clone());
                    let _ = event_tx.send(JobEvent::ReviewJobFailed {
                        job_id,
                        kind: ReviewJobKind::InspectPipeline(canonical),
                        error,
                    });
                }
            }
        }
        WorkerCommand::LoadComparisonIteration {
            job_id,
            slot,
            project_path,
            cancellation,
        } => {
            if cancellation.is_cancelled() {
                let _ = event_tx.send(JobEvent::Cancelled {
                    job_id,
                    revision: 0,
                });
                return;
            }
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Reading,
            });
            match inspect_pipeline_project_off_ui(&project_path) {
                Ok(inspected) => {
                    let _ = event_tx.send(JobEvent::ComparisonIterationLoaded {
                        job_id,
                        slot,
                        iteration: Box::new(inspected.iteration),
                    });
                }
                Err(error) => {
                    let iteration = IterationSnapshot {
                        label: project_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("project")
                            .to_string(),
                        project_path: Some(project_path),
                        inputs: Vec::new(),
                        input_errors: vec![error.clone()],
                        uncomparable_inputs: Vec::new(),
                        results: Vec::new(),
                        overall_verdict: None,
                        currency: ResultCurrency::Unknown(error.clone()),
                        stale: true,
                        stale_reason: Some(error.clone()),
                        report_error: Some(error),
                    };
                    let _ = event_tx.send(JobEvent::ComparisonIterationLoaded {
                        job_id,
                        slot,
                        iteration: Box::new(iteration),
                    });
                }
            }
        }
        WorkerCommand::LoadProposalsAndJournal {
            job_id,
            project_path,
            cancellation,
        } => {
            if cancellation.is_cancelled() {
                let _ = event_tx.send(JobEvent::ReviewJobFailed {
                    job_id,
                    kind: ReviewJobKind::LoadProposals(project_path),
                    error: "Cancelled".to_string(),
                });
                return;
            }
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Reading,
            });
            match load_proposals_and_journal_off_ui(&project_path) {
                Ok((canonical, proposals, unreadable_proposals, journal)) => {
                    let _ = event_tx.send(JobEvent::ProposalsAndJournalLoaded {
                        job_id,
                        project_path: canonical,
                        proposals,
                        unreadable_proposals,
                        journal,
                    });
                }
                Err(error) => {
                    let canonical = project_path
                        .canonicalize()
                        .unwrap_or_else(|_| project_path.clone());
                    let _ = event_tx.send(JobEvent::ReviewJobFailed {
                        job_id,
                        kind: ReviewJobKind::LoadProposals(canonical),
                        error,
                    });
                }
            }
        }
        WorkerCommand::DecideProposal {
            job_id,
            project_path,
            proposal,
            approve,
            engineer,
            reason,
        } => {
            let _ = event_tx.send(JobEvent::Stage {
                job_id,
                stage: JobStage::Computing,
            });
            let canonical = project_path
                .canonicalize()
                .unwrap_or_else(|_| project_path.clone());
            let (message, is_error) = match decide_proposal_off_ui(
                &canonical,
                &proposal,
                approve,
                &engineer,
                reason.as_deref(),
            ) {
                Ok(msg) => (msg, false),
                Err(err) => (err, true),
            };
            let _ = event_tx.send(JobEvent::ProposalDecided {
                job_id,
                project_path: canonical,
                message,
                is_error,
            });
        }
    }
}

fn load_proposals_and_journal_off_ui(
    project_path: &std::path::Path,
) -> Result<(PathBuf, Vec<ProposalView>, Vec<String>, JournalTail), String> {
    let canonical = project_path
        .canonicalize()
        .map_err(|e| format!("Failed to locate {}: {e}", project_path.display()))?;
    let store = ProposalStore::new(&canonical).map_err(|e| e.to_string())?;
    let list = store.list().map_err(|e| e.to_string())?;
    let proposals = list
        .proposals
        .into_iter()
        .map(|proposal| {
            let staleness = store.staleness(&proposal);
            ProposalView {
                proposal,
                staleness,
            }
        })
        .collect();
    let unreadable = list.unreadable.into_iter().map(|e| e.to_string()).collect();
    let journal = AgentJournal::read_tail(&canonical, 100).map_err(|e| e.to_string())?;
    Ok((canonical, proposals, unreadable, journal))
}

fn decide_proposal_off_ui(
    project_path: &std::path::Path,
    proposal: &Proposal,
    approve: bool,
    engineer: &str,
    reason: Option<&str>,
) -> Result<String, String> {
    let canonical = project_path
        .canonicalize()
        .map_err(|e| format!("Failed to locate {}: {e}", project_path.display()))?;
    let store = ProposalStore::new(&canonical).map_err(|e| e.to_string())?;
    let decided = if approve {
        store.approve(proposal, engineer, reason)
    } else {
        let reject_reason = reason
            .map(str::trim)
            .filter(|r| !r.is_empty())
            .ok_or_else(|| "Rejecting a proposal requires a reason".to_string())?;
        store.reject(&proposal.id, engineer, reject_reason)
    }
    .map_err(|e| e.to_string())?;
    let state_label = match decided.proposal.status {
        isogaze_pipeline::ProposalState::Approved { .. } => {
            "approved (not yet applied; writing design inputs was interrupted)"
        }
        isogaze_pipeline::ProposalState::Applied { .. } => "approved and applied",
        isogaze_pipeline::ProposalState::Rejected { .. } => "rejected",
        _ => decided.proposal.status.name(),
    };
    let mut msg = format!("Proposal {} {state_label}", decided.proposal.id);
    if !decided.warnings.is_empty() {
        msg.push_str(&format!(" ({})", decided.warnings.join("; ")));
    }
    Ok(msg)
}

struct InspectedPipelineProject {
    canonical: PathBuf,
    has_pipeline: bool,
    snapshot: StageStoreSnapshot,
    report: Result<VerificationReport, String>,
    unfinished_run: bool,
    currency: ResultCurrency,
    iteration: IterationSnapshot,
    loaded_preview: Option<LoadedProject>,
}

fn inspect_pipeline_project_off_ui(
    project_path: &std::path::Path,
) -> Result<InspectedPipelineProject, String> {
    let canonical = project_path
        .canonicalize()
        .map_err(|e| format!("Failed to locate {}: {e}", project_path.display()))?;
    let loaded = PreviewProject::load_safe(&canonical)
        .map_err(|e| format!("Failed to load project {}: {e}", canonical.display()))?;
    let has_pipeline = loaded.project.extensions.get("pipeline").is_some();

    let (report, unfinished_run) = match VerificationReport::read_solver_project(&loaded.project) {
        Ok(rep) => (Ok(rep), false),
        Err(ReportError::UnfinishedRun) => (Err(ReportError::UnfinishedRun.to_string()), true),
        Err(ReportError::MissingReport) => match VerificationReport::read_project(&loaded) {
            Ok(rep) => (Ok(rep), false),
            Err(err) => (Err(err.to_string()), false),
        },
        Err(err) => (Err(err.to_string()), false),
    };

    let snapshot = inspect_project_currency(
        &canonical,
        &loaded.project,
        report.as_ref().ok(),
        unfinished_run,
    );
    let currency = snapshot.currency.clone();

    let (inputs, input_errors, uncomparable_inputs) =
        extract_pipeline_inputs(&loaded.project, &canonical);
    let label = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("project")
        .to_string();
    let iteration = IterationSnapshot::from_report(
        label,
        Some(canonical.clone()),
        inputs,
        input_errors,
        uncomparable_inputs,
        report.clone(),
        unfinished_run,
        currency.clone(),
    );

    Ok(InspectedPipelineProject {
        canonical,
        has_pipeline,
        snapshot,
        report,
        unfinished_run,
        currency,
        iteration,
        loaded_preview: if !has_pipeline { Some(loaded) } else { None },
    })
}

pub(crate) fn extract_pipeline_inputs(
    project: &PreviewProject,
    project_path: &std::path::Path,
) -> (Vec<InputParam>, Vec<String>, Vec<String>) {
    let mut params = Vec::new();
    let mut input_errors = Vec::new();
    let mut uncomparable = Vec::new();
    let mut covered_keys = std::collections::BTreeSet::new();

    let mut has_case_params = false;
    match ProposalStore::new(project_path) {
        Ok(store) => match store.parameters() {
            Ok(design_params) => {
                for dp in design_params {
                    if dp.document == isogaze_pipeline::DesignDocument::Case {
                        has_case_params = true;
                    }
                    covered_keys.insert(format!("{}.{}", dp.document, dp.parameter));
                    let key = format!("{}.{}", dp.document, dp.label);
                    let value = match dp.value {
                        ParameterValue::Number(n) => match n.as_f64() {
                            Some(f) => InputValue::Number(f),
                            None => InputValue::Text(n.to_string()),
                        },
                        ParameterValue::Text(t) => InputValue::Text(t),
                        ParameterValue::Numbers(nums) => {
                            let s: Vec<String> = nums.iter().map(|n| n.to_string()).collect();
                            InputValue::Text(format!("[{}]", s.join(", ")))
                        }
                        ParameterValue::Texts(texts) => {
                            InputValue::Text(format!("[{}]", texts.join(", ")))
                        }
                        ParameterValue::Absent => InputValue::Text("absent".to_string()),
                    };
                    params.push(InputParam {
                        key,
                        label: dp.label,
                        value,
                        unit: dp.unit.unwrap_or_default(),
                    });
                }
            }
            Err(err) => input_errors.push(format!("Design parameters: {err}")),
        },
        Err(err) => input_errors.push(format!("Proposal store: {err}")),
    }

    let Some(pipeline_json) = project.extensions.get("pipeline") else {
        return (params, input_errors, uncomparable);
    };
    let doc = match serde_json::from_str::<PipelineDocument>(&pipeline_json) {
        Ok(doc) => doc,
        Err(err) => {
            input_errors.push(format!("Pipeline entry: {err}"));
            return (params, input_errors, uncomparable);
        }
    };
    params.push(InputParam {
        key: "pipeline.wall_time_s".to_string(),
        label: "Wall time limit".to_string(),
        value: InputValue::Number(doc.wall_time_s.duration().as_secs_f64()),
        unit: "s".to_string(),
    });
    let dir = project_path.parent().unwrap_or(std::path::Path::new("."));
    match MeshJob::read(&dir.join(&doc.mesh)) {
        Ok(mesh) => {
            let req = mesh.request();
            let geo_path = dir
                .join(&doc.mesh)
                .parent()
                .unwrap_or(dir)
                .join(&req.geometry);
            match isogaze_core::project::sha256_file(&geo_path) {
                Ok(digest) => {
                    params.push(InputParam {
                        key: "geometry.sha256".to_string(),
                        label: format!("Geometry file ({}) SHA-256", req.geometry.display()),
                        value: InputValue::Text(digest),
                        unit: String::new(),
                    });
                }
                Err(err) => {
                    input_errors.push(format!("Geometry {}: {err}", req.geometry.display()))
                }
            }
            if !covered_keys.contains("mesh./maximum_size_m") {
                params.push(InputParam {
                    key: "mesh.maximum_size_m".to_string(),
                    label: "Mesh max size".to_string(),
                    value: InputValue::Number(req.maximum_size_m),
                    unit: "m".to_string(),
                });
            }
            if !covered_keys.contains("mesh./selection_tolerance_m") {
                params.push(InputParam {
                    key: "mesh.selection_tolerance_m".to_string(),
                    label: "Selection tolerance".to_string(),
                    value: InputValue::Number(req.selection_tolerance_m),
                    unit: "m".to_string(),
                });
            }
            if let Some(edges) = req.edges_per_turn
                && !covered_keys.contains("mesh./edges_per_turn")
            {
                params.push(InputParam {
                    key: "mesh.edges_per_turn".to_string(),
                    label: "Sweep edges/turn".to_string(),
                    value: InputValue::Number(edges as f64),
                    unit: "1".to_string(),
                });
            }
        }
        Err(err) => input_errors.push(format!("Mesh request {}: {err}", doc.mesh.display())),
    }
    match CaseDocument::read(&dir.join(&doc.case)) {
        Ok(CaseDocument::External(ext)) => {
            if !has_case_params && let Ok(val) = serde_json::to_value(&ext) {
                collect_case_inputs("", &val, &mut params);
            }
        }
        Ok(CaseDocument::Structured(_)) => {
            uncomparable.push("Structured version 1 case inputs".to_string());
        }
        Err(err) => input_errors.push(format!("Case document {}: {err}", doc.case.display())),
    }
    (params, input_errors, uncomparable)
}

fn collect_case_inputs(prefix: &str, value: &serde_json::Value, out: &mut Vec<InputParam>) {
    match value {
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                let key = if prefix.is_empty() {
                    format!("case.{k}")
                } else {
                    format!("{prefix}.{k}")
                };
                collect_case_inputs(&key, v, out);
            }
        }
        serde_json::Value::Array(arr) => {
            if arr
                .iter()
                .all(|v| v.is_number() || v.is_string() || v.is_boolean())
            {
                let items: Vec<String> = arr.iter().map(|v| v.to_string()).collect();
                let unit = infer_unit_from_key(prefix);
                out.push(InputParam {
                    key: prefix.to_string(),
                    label: prefix.strip_prefix("case.").unwrap_or(prefix).to_string(),
                    value: InputValue::Text(format!("[{}]", items.join(", "))),
                    unit: unit.to_string(),
                });
            } else {
                for (idx, item) in arr.iter().enumerate() {
                    let identity = item
                        .as_object()
                        .and_then(|obj| {
                            obj.get("region")
                                .or_else(|| obj.get("name"))
                                .or_else(|| obj.get("id"))
                        })
                        .and_then(|r| r.as_str())
                        .map(|r| format!("[name={r}]"))
                        .unwrap_or_else(|| format!("[{idx}]"));
                    let key = format!("{prefix}{identity}");
                    collect_case_inputs(&key, item, out);
                }
            }
        }
        serde_json::Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                let unit = infer_unit_from_key(prefix);
                out.push(InputParam {
                    key: prefix.to_string(),
                    label: prefix.strip_prefix("case.").unwrap_or(prefix).to_string(),
                    value: InputValue::Number(f),
                    unit: unit.to_string(),
                });
            }
        }
        serde_json::Value::String(s) if !prefix.ends_with(".version") => {
            out.push(InputParam {
                key: prefix.to_string(),
                label: prefix.strip_prefix("case.").unwrap_or(prefix).to_string(),
                value: InputValue::Text(s.clone()),
                unit: String::new(),
            });
        }
        serde_json::Value::Bool(b) => {
            out.push(InputParam {
                key: prefix.to_string(),
                label: prefix.strip_prefix("case.").unwrap_or(prefix).to_string(),
                value: InputValue::Text(b.to_string()),
                unit: String::new(),
            });
        }
        serde_json::Value::Null => {
            out.push(InputParam {
                key: prefix.to_string(),
                label: prefix.strip_prefix("case.").unwrap_or(prefix).to_string(),
                value: InputValue::Text("null".to_string()),
                unit: String::new(),
            });
        }
        _ => {}
    }
}

fn infer_unit_from_key(key: &str) -> &'static str {
    if key.ends_with("_kg_m3") {
        "kg/m^3"
    } else if key.ends_with("_m2_s") {
        "m^2/s"
    } else if key.ends_with("_m_s") {
        "m/s"
    } else if key.ends_with("_pa") {
        "Pa"
    } else if key.ends_with("_m") {
        "m"
    } else if key.ends_with("_n") {
        "N"
    } else if key.ends_with("_s") {
        "s"
    } else {
        "1"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{
        graph::{Node, NodeId, Operation},
        project::QualityMode,
        synthetic::unit_cube_pressure,
        workflow::default_project_for_source,
    };

    fn open_and_collect(manager: &mut JobManager, path: PathBuf) -> Vec<JobEvent> {
        manager.submit_open_source(path, Duration::ZERO).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut events = Vec::new();
        while Instant::now() < deadline {
            events.extend(manager.poll_events());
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
            let events = manager.poll_events();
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
            for ev in manager.poll_events() {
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
            if manager
                .poll_events()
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
            if manager
                .poll_events()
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
