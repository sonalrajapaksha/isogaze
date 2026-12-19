//! Bounded async job runner, cancellation, stage reporting, and atomic publication.
//!
//! Wraps [`isogaze_core::graph::bounded_job_queue`], [`isogaze_core::graph::CancellationToken`],
//! and [`isogaze_core::publication::PublicationSink`] to enforce the job invariants in
//! `docs/runtime/jobs.md`:
//! - Terminal once (`Completed` / `Cancelled` / `Failed`).
//! - Immediate cancel acknowledgement (`CancelRequested`) independent of worker drain.
//! - Prior committed output preserved unchanged while newer work runs or when cancelled/failed.

use std::path::PathBuf;
use std::sync::{
    Arc,
    mpsc::{self, Receiver, Sender},
};
use std::thread;
use std::time::{Duration, Instant};

use isogaze_core::{
    Dataset,
    catalog::{VtuCatalog, catalog_vtu_ascii},
    graph::{CancellationToken, GraphRevision, SubmitError, bounded_job_queue},
    publication::{
        GraphOutputs, PublicationError, PublicationSink, PublicationTicket, PublishedSnapshot,
        execute_ticket_and_publish,
    },
    vtk_series::{TimeSeries, read_vtu_series_with_base_generation},
    vtk_xml::read_vtu_ascii,
};

use crate::native_open::{SourceKind, classify_source_path};
use crate::render::RenderQuality;

/// Explicit import/compute pipeline stages surfaced in the Tasks drawer (`docs/design/interaction.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobStage {
    Queued,
    Indexing,
    Reading,
    Decoding,
    Computing,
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
        dataset: Arc<Dataset>,
        time_series: Option<Arc<TimeSeries>>,
        bytes_read: u64,
    },
    GraphCommitted {
        job_id: u64,
        graph: GraphRevision,
        snapshot: PublishedSnapshot<GraphOutputs>,
        quality: RenderQuality,
        time_frame: Option<(usize, u64)>,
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
        generation: u64,
        cancellation: CancellationToken,
        artificial_delay: Duration,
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
}

/// Bounded worker coordinator owning the `isogaze-core` [`PublicationSink`] and job history.
pub struct JobManager {
    submitter: isogaze_core::graph::JobSubmitter<WorkerCommand>,
    event_rx: Receiver<JobEvent>,
    sink: Arc<PublicationSink<GraphOutputs>>,
    active_cancellation: Option<(u64, CancellationToken)>,
    next_job_id: u64,
    next_generation: u64,
    records: Vec<JobRecord>,
}

impl JobManager {
    /// Spawns a single bounded background worker with queue capacity `queue_capacity`.
    pub fn new(queue_capacity: usize) -> Result<Self, SubmitError> {
        let (submitter, receiver) = bounded_job_queue::<WorkerCommand>(queue_capacity)?;
        let (event_tx, event_rx) = mpsc::channel();
        let sink = Arc::new(PublicationSink::<GraphOutputs>::new());
        let worker_sink = Arc::clone(&sink);

        thread::Builder::new()
            .name("isogaze-desktop-worker".to_string())
            .spawn(move || worker_loop(receiver, event_tx, worker_sink))
            .expect("failed to spawn desktop worker thread");

        Ok(Self {
            submitter,
            event_rx,
            sink,
            active_cancellation: None,
            next_job_id: 1,
            next_generation: 1,
            records: Vec::new(),
        })
    }

    /// Returns the last atomically committed graph snapshot, if any.
    pub fn committed_snapshot(&self) -> Option<PublishedSnapshot<GraphOutputs>> {
        self.sink.snapshot().ok().flatten()
    }

    pub fn authoritative_revision(&self) -> u64 {
        self.sink.authoritative_revision().unwrap_or(0)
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

    /// Allocates the next monotonic positive `source_generation`.
    pub fn allocate_generation(&mut self) -> u64 {
        let gen_id = self.next_generation;
        self.next_generation += 1;
        gen_id
    }

    /// Submits an async source open job (`.vtu` catalog+payload or `.pvd` series).
    pub fn submit_open_source(
        &mut self,
        path: PathBuf,
        artificial_delay: Duration,
    ) -> Result<u64, SubmitError> {
        // Supersede any in-flight source open cancellation token without disturbing committed data.
        if let Some((_, prev_token)) = self.active_cancellation.take() {
            prev_token.cancel();
        }
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let generation = self.allocate_generation();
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
            generation,
            cancellation: cancellation.clone(),
            artificial_delay,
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

    /// Requests cancellation of the currently active job, acknowledging immediately.
    pub fn request_cancel(&mut self) -> bool {
        let _ = self.sink.cancel_active();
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
                JobEvent::GraphCommitted { job_id, .. } => {
                    self.finish_record(*job_id, JobState::Completed, None);
                }
                JobEvent::Cancelled { job_id, .. } => {
                    self.finish_record(*job_id, JobState::Cancelled, None);
                }
                JobEvent::Failed { job_id, error, .. } => {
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
) {
    loop {
        match receiver.try_receive() {
            Ok(cmd) => handle_command(cmd, &event_tx, &sink),
            Err(mpsc::TryRecvError::Empty) => thread::sleep(Duration::from_millis(4)),
            Err(mpsc::TryRecvError::Disconnected) => break,
        }
    }
}

fn handle_command(
    cmd: WorkerCommand,
    event_tx: &Sender<JobEvent>,
    sink: &Arc<PublicationSink<GraphOutputs>>,
) {
    match cmd {
        WorkerCommand::OpenSource {
            job_id,
            revision,
            path,
            generation,
            cancellation,
            artificial_delay,
        } => {
            if cancellation.is_cancelled() {
                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                return;
            }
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
            let bytes_read = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            match kind {
                SourceKind::VtuAscii => {
                    match catalog_vtu_ascii(&path) {
                        Ok(catalog) => {
                            let _ = event_tx.send(JobEvent::CatalogDiscovered {
                                job_id,
                                path: path.clone(),
                                catalog,
                            });
                        }
                        Err(err) => {
                            let _ = event_tx.send(JobEvent::Failed {
                                job_id,
                                revision,
                                error: err.to_string(),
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
                    match read_vtu_ascii(&path, generation) {
                        Ok(dataset) => {
                            if cancellation.is_cancelled() {
                                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            let _ = event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                dataset: Arc::new(dataset),
                                time_series: None,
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
                SourceKind::PvdCollection => {
                    let _ = event_tx.send(JobEvent::Stage {
                        job_id,
                        stage: JobStage::Reading,
                    });
                    if !sleep_cancellable(artificial_delay / 2, &cancellation) {
                        let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                        return;
                    }
                    match read_vtu_series_with_base_generation(&path, generation) {
                        Ok(series) => {
                            if cancellation.is_cancelled() {
                                let _ = event_tx.send(JobEvent::Cancelled { job_id, revision });
                                return;
                            }
                            let first_dataset = Arc::new(series.frames[0].dataset.clone());
                            let _ = event_tx.send(JobEvent::SourceLoaded {
                                job_id,
                                path,
                                kind,
                                dataset: first_dataset,
                                time_series: Some(Arc::new(series)),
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{
        graph::{Node, NodeId, Operation},
        synthetic::unit_cube_pressure,
    };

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
}
