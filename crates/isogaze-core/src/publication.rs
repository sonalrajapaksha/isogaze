//! Atomic revision- and cancellation-guarded output publication for Phase 02 execution sinks.
//!
//! # Publication Contract
//! - Each revision installed on a [`PublicationSink`] must be strictly greater than zero and
//!   strictly greater than any previously installed authoritative revision.
//! - Installing a newer revision immediately cancels the previous active revision's
//!   [`CancellationToken`] while leaving the last committed [`PublishedSnapshot`] untouched until
//!   a valid result commits.
//! - Committing an output acquires the sink's mutex once and verifies revision authority,
//!   [`may_publish`], sink-side active cancellation, graph signature agreement, and at-most-once
//!   publication per revision before atomically swapping the committed snapshot.
//! - Rejected stale, cancelled, duplicate, or mismatched publications never mutate or clear the
//!   previously published output.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use thiserror::Error;

use crate::{
    Dataset,
    execution::{ExecutionError, ExecutionOutput, execute_graph, execute_graph_partial},
    graph::{CancellationToken, GraphRevision, NodeId, may_publish},
};

/// Map of graph node outputs produced by [`execute_graph`].
pub type GraphOutputs = BTreeMap<NodeId, ExecutionOutput>;

/// Immutable snapshot of the latest atomically published output for a sink.
#[derive(Debug, PartialEq, Eq)]
pub struct PublishedSnapshot<T> {
    pub revision: u64,
    pub graph_signature: u64,
    pub output: Arc<T>,
}

impl<T> Clone for PublishedSnapshot<T> {
    fn clone(&self) -> Self {
        Self {
            revision: self.revision,
            graph_signature: self.graph_signature,
            output: Arc::clone(&self.output),
        }
    }
}

/// Revision lease returned by [`PublicationSink::begin_revision`] for an in-flight job.
#[derive(Debug, Clone)]
pub struct PublicationTicket {
    revision: u64,
    graph_signature: u64,
    cancellation: CancellationToken,
}

impl PublicationTicket {
    /// Revision number bound to this ticket.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Graph signature bound to this ticket.
    pub fn graph_signature(&self) -> u64 {
        self.graph_signature
    }

    /// Shared cancellation token observed by execution and publication guards.
    pub fn cancellation(&self) -> &CancellationToken {
        &self.cancellation
    }

    /// Marks this ticket as cancelled without altering any previously published output.
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    /// Returns `true` if this ticket has been cancelled or superseded by a newer revision.
    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }
}

/// Typed errors returned by [`PublicationSink`] and publication helpers.
#[derive(Debug, Error, PartialEq)]
pub enum PublicationError {
    #[error("publication revision must be greater than zero")]
    ZeroRevision,
    #[error("revision {requested} must be strictly greater than current revision {current}")]
    NonMonotonicRevision { requested: u64, current: u64 },
    #[error(
        "job revision {job_revision} is stale for authoritative revision {authoritative_revision}"
    )]
    StaleRevision {
        job_revision: u64,
        authoritative_revision: u64,
    },
    #[error("publication for revision {revision} was cancelled")]
    Cancelled { revision: u64 },
    #[error(
        "graph signature {actual_signature:#018x} does not match active revision {revision} signature {expected_signature:#018x}"
    )]
    SignatureMismatch {
        revision: u64,
        expected_signature: u64,
        actual_signature: u64,
    },
    #[error("revision {revision} has already been published")]
    AlreadyPublished { revision: u64 },
    #[error("publication sink lock was poisoned")]
    LockPoisoned,
    #[error(transparent)]
    Execution(#[from] ExecutionError),
}

#[derive(Debug)]
struct SinkState<T> {
    authoritative_revision: u64,
    active_signature: Option<u64>,
    active_cancellation: Option<CancellationToken>,
    published: Option<PublishedSnapshot<T>>,
}

impl<T> Default for SinkState<T> {
    fn default() -> Self {
        Self {
            authoritative_revision: 0,
            active_signature: None,
            active_cancellation: None,
            published: None,
        }
    }
}

/// Thread-safe sink that atomically commits outputs guarded by revision authority and cancellation.
#[derive(Debug)]
pub struct PublicationSink<T> {
    state: Mutex<SinkState<T>>,
}

impl<T> Default for PublicationSink<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> PublicationSink<T> {
    /// Creates an empty sink with no active revision and no published output.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(SinkState::default()),
        }
    }

    /// Returns the latest authoritative revision installed on this sink (`0` if none yet).
    pub fn authoritative_revision(&self) -> Result<u64, PublicationError> {
        let state = self
            .state
            .lock()
            .map_err(|_| PublicationError::LockPoisoned)?;
        Ok(state.authoritative_revision)
    }

    /// Returns a cloned handle to the last committed snapshot, if any.
    pub fn snapshot(&self) -> Result<Option<PublishedSnapshot<T>>, PublicationError> {
        let state = self
            .state
            .lock()
            .map_err(|_| PublicationError::LockPoisoned)?;
        Ok(state.published.clone())
    }

    /// Installs a strictly newer authoritative revision and supersedes any prior active job.
    ///
    /// Any previously committed output remains intact until a valid output for the new revision
    /// is published.
    pub fn begin_revision(
        &self,
        revision: u64,
        graph_signature: u64,
    ) -> Result<PublicationTicket, PublicationError> {
        if revision == 0 {
            return Err(PublicationError::ZeroRevision);
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| PublicationError::LockPoisoned)?;
        if revision <= state.authoritative_revision {
            return Err(PublicationError::NonMonotonicRevision {
                requested: revision,
                current: state.authoritative_revision,
            });
        }
        if let Some(previous) = state.active_cancellation.take() {
            previous.cancel();
        }
        let cancellation = CancellationToken::default();
        state.authoritative_revision = revision;
        state.active_signature = Some(graph_signature);
        state.active_cancellation = Some(cancellation.clone());
        Ok(PublicationTicket {
            revision,
            graph_signature,
            cancellation,
        })
    }

    /// Convenience wrapper around [`Self::begin_revision`] for a validated [`GraphRevision`].
    pub fn begin_graph_revision(
        &self,
        graph: &GraphRevision,
    ) -> Result<PublicationTicket, PublicationError> {
        self.begin_revision(graph.revision, graph.signature)
    }

    /// Cancels the currently active revision without modifying any previously published output.
    pub fn cancel_active(&self) -> Result<(), PublicationError> {
        let state = self
            .state
            .lock()
            .map_err(|_| PublicationError::LockPoisoned)?;
        if let Some(active) = &state.active_cancellation {
            active.cancel();
        }
        Ok(())
    }

    /// Atomically publishes `output` if `revision` is still authoritative and uncancelled.
    ///
    /// On any error, the previously committed snapshot is preserved unchanged.
    pub fn try_publish(
        &self,
        revision: u64,
        graph_signature: u64,
        cancellation: &CancellationToken,
        output: T,
    ) -> Result<PublishedSnapshot<T>, PublicationError> {
        if revision == 0 {
            return Err(PublicationError::ZeroRevision);
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| PublicationError::LockPoisoned)?;
        if revision != state.authoritative_revision {
            return Err(PublicationError::StaleRevision {
                job_revision: revision,
                authoritative_revision: state.authoritative_revision,
            });
        }
        let active_cancelled = state
            .active_cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled);
        if !may_publish(revision, state.authoritative_revision, cancellation) || active_cancelled {
            return Err(PublicationError::Cancelled { revision });
        }
        if let Some(expected_signature) = state.active_signature
            && expected_signature != graph_signature
        {
            return Err(PublicationError::SignatureMismatch {
                revision,
                expected_signature,
                actual_signature: graph_signature,
            });
        }
        if state
            .published
            .as_ref()
            .is_some_and(|existing| existing.revision >= revision)
        {
            return Err(PublicationError::AlreadyPublished { revision });
        }

        let snapshot = PublishedSnapshot {
            revision,
            graph_signature,
            output: Arc::new(output),
        };
        state.published = Some(snapshot.clone());
        Ok(snapshot)
    }

    /// Atomically publishes `output` using the revision, signature, and token from `ticket`.
    pub fn publish_ticket(
        &self,
        ticket: &PublicationTicket,
        output: T,
    ) -> Result<PublishedSnapshot<T>, PublicationError> {
        self.try_publish(
            ticket.revision,
            ticket.graph_signature,
            &ticket.cancellation,
            output,
        )
    }
}

/// Installs `graph` on `sink`, executes it against `source`, and atomically publishes the outputs.
pub fn execute_and_publish(
    sink: &PublicationSink<GraphOutputs>,
    graph: &GraphRevision,
    source: Arc<Dataset>,
) -> Result<PublishedSnapshot<GraphOutputs>, PublicationError> {
    let ticket = sink.begin_graph_revision(graph)?;
    execute_ticket_and_publish(sink, &ticket, graph, source)
}

/// Executes `graph` under an existing `ticket` and atomically publishes the outputs to `sink`.
///
/// If execution fails, is cancelled, or is superseded by a newer revision before commit, any
/// previously published snapshot on `sink` remains unchanged.
pub fn execute_ticket_and_publish(
    sink: &PublicationSink<GraphOutputs>,
    ticket: &PublicationTicket,
    graph: &GraphRevision,
    source: Arc<Dataset>,
) -> Result<PublishedSnapshot<GraphOutputs>, PublicationError> {
    execute_ticket(sink, ticket, graph, source, false)
}

pub fn execute_partial_ticket_and_publish(
    sink: &PublicationSink<GraphOutputs>,
    ticket: &PublicationTicket,
    graph: &GraphRevision,
    source: Arc<Dataset>,
) -> Result<PublishedSnapshot<GraphOutputs>, PublicationError> {
    execute_ticket(sink, ticket, graph, source, true)
}

fn execute_ticket(
    sink: &PublicationSink<GraphOutputs>,
    ticket: &PublicationTicket,
    graph: &GraphRevision,
    source: Arc<Dataset>,
    partial: bool,
) -> Result<PublishedSnapshot<GraphOutputs>, PublicationError> {
    let authoritative = sink.authoritative_revision()?;
    if graph.revision != ticket.revision() {
        return Err(PublicationError::StaleRevision {
            job_revision: graph.revision,
            authoritative_revision: authoritative,
        });
    }
    if graph.signature != ticket.graph_signature() {
        return Err(PublicationError::SignatureMismatch {
            revision: ticket.revision(),
            expected_signature: ticket.graph_signature(),
            actual_signature: graph.signature,
        });
    }
    if ticket.revision() != authoritative {
        return Err(PublicationError::StaleRevision {
            job_revision: ticket.revision(),
            authoritative_revision: authoritative,
        });
    }
    let execute = if partial {
        execute_graph_partial
    } else {
        execute_graph
    };
    let outputs = execute(graph, source, authoritative, ticket.cancellation())?;
    sink.publish_ticket(ticket, outputs)
}

#[cfg(test)]
mod tests {
    use std::sync::Barrier;
    use std::thread;

    use super::*;
    use crate::{
        graph::{Node, Operation},
        vtk_xml::parse_vtu_ascii,
    };

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    fn f_cube(generation: u64) -> Arc<Dataset> {
        Arc::new(parse_vtu_ascii(F_CUBE, generation).expect("F-CUBE fixture should parse"))
    }

    fn probe_graph(revision: u64, generation: u64, point: [f64; 3]) -> GraphRevision {
        GraphRevision::build(
            revision,
            vec![
                Node {
                    id: NodeId(10),
                    operation: Operation::Source { generation },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(2),
                    operation: Operation::Probe { point },
                    inputs: vec![NodeId(10)],
                },
            ],
        )
        .expect("probe graph should build")
    }

    fn probed_point_pressure(outputs: &GraphOutputs) -> f64 {
        match outputs.get(&NodeId(2)) {
            Some(ExecutionOutput::Probe(probe)) => probe
                .interpolated_point_scalar("pressure")
                .expect("pressure point scalar should exist"),
            other => panic!("expected Probe output at NodeId(2), got {other:?}"),
        }
    }

    #[test]
    fn publishes_initial_and_newer_revisions_atomically() {
        let sink = PublicationSink::new();
        assert_eq!(sink.authoritative_revision(), Ok(0));
        assert_eq!(sink.snapshot(), Ok(None));

        let ticket_1 = sink.begin_revision(1, 0x1111).unwrap();
        assert_eq!(sink.authoritative_revision(), Ok(1));
        assert!(!ticket_1.is_cancelled());
        assert_eq!(sink.snapshot(), Ok(None));

        let snap_1 = sink.publish_ticket(&ticket_1, "rev-1").unwrap();
        assert_eq!(snap_1.revision, 1);
        assert_eq!(snap_1.graph_signature, 0x1111);
        assert_eq!(*snap_1.output, "rev-1");
        assert_eq!(sink.snapshot().unwrap(), Some(snap_1.clone()));

        // Installing revision 2 cancels revision 1's token but preserves snap_1 until commit.
        let ticket_2 = sink.begin_revision(2, 0x2222).unwrap();
        assert!(ticket_1.is_cancelled());
        assert!(!ticket_2.is_cancelled());
        let still_snap_1 = sink.snapshot().unwrap().unwrap();
        assert!(Arc::ptr_eq(&still_snap_1.output, &snap_1.output));

        let snap_2 = sink.publish_ticket(&ticket_2, "rev-2").unwrap();
        assert_eq!(snap_2.revision, 2);
        assert_eq!(snap_2.graph_signature, 0x2222);
        assert_eq!(*snap_2.output, "rev-2");
        assert_eq!(sink.snapshot().unwrap(), Some(snap_2));
    }

    #[test]
    fn stale_revision_is_rejected_and_preserves_previous_published_output() {
        let sink = PublicationSink::new();
        let ticket_1 = sink.begin_revision(1, 0xaaa1).unwrap();
        let snap_1 = sink.publish_ticket(&ticket_1, vec![10, 20, 30]).unwrap();

        let ticket_2 = sink.begin_revision(2, 0xaaa2).unwrap();
        let ticket_3 = sink.begin_revision(3, 0xaaa3).unwrap();
        assert!(ticket_2.is_cancelled());

        assert_eq!(
            sink.publish_ticket(&ticket_2, vec![99]),
            Err(PublicationError::StaleRevision {
                job_revision: 2,
                authoritative_revision: 3,
            })
        );
        assert_eq!(
            sink.try_publish(1, 0xaaa1, &CancellationToken::default(), vec![88]),
            Err(PublicationError::StaleRevision {
                job_revision: 1,
                authoritative_revision: 3,
            })
        );

        let preserved = sink.snapshot().unwrap().unwrap();
        assert_eq!(preserved, snap_1);
        assert!(Arc::ptr_eq(&preserved.output, &snap_1.output));

        // The authoritative revision can still commit cleanly afterwards.
        let snap_3 = sink.publish_ticket(&ticket_3, vec![40, 50]).unwrap();
        assert_eq!(snap_3.revision, 3);
        assert_eq!(*sink.snapshot().unwrap().unwrap().output, vec![40, 50]);
    }

    #[test]
    fn cancelled_revision_is_rejected_and_preserves_previous_published_output() {
        let sink = PublicationSink::new();
        let ticket_1 = sink.begin_revision(1, 0x1001).unwrap();
        let snap_1 = sink.publish_ticket(&ticket_1, "committed-v1").unwrap();

        // Ticket-level cancellation blocks publication and preserves snap_1.
        let ticket_2 = sink.begin_revision(2, 0x1002).unwrap();
        ticket_2.cancel();
        assert_eq!(
            sink.publish_ticket(&ticket_2, "cancelled-v2"),
            Err(PublicationError::Cancelled { revision: 2 })
        );
        let preserved = sink.snapshot().unwrap().unwrap();
        assert_eq!(preserved, snap_1);
        assert!(Arc::ptr_eq(&preserved.output, &snap_1.output));

        // Sink-level cancel_active blocks publication even if caller passes a fresh token.
        let _ticket_3 = sink.begin_revision(3, 0x1003).unwrap();
        sink.cancel_active().unwrap();
        let fresh_token = CancellationToken::default();
        assert_eq!(
            sink.try_publish(3, 0x1003, &fresh_token, "cancelled-v3"),
            Err(PublicationError::Cancelled { revision: 3 })
        );
        let still_preserved = sink.snapshot().unwrap().unwrap();
        assert_eq!(still_preserved, snap_1);
        assert!(Arc::ptr_eq(&still_preserved.output, &snap_1.output));
    }

    #[test]
    fn rejects_zero_non_monotonic_signature_mismatch_and_duplicate_revisions() {
        let sink = PublicationSink::new();

        assert_eq!(
            sink.begin_revision(0, 1).unwrap_err(),
            PublicationError::ZeroRevision
        );
        assert_eq!(
            sink.try_publish(0, 1, &CancellationToken::default(), "bad"),
            Err(PublicationError::ZeroRevision)
        );

        let ticket_5 = sink.begin_revision(5, 0x5555).unwrap();
        assert_eq!(
            sink.begin_revision(5, 0x5555).unwrap_err(),
            PublicationError::NonMonotonicRevision {
                requested: 5,
                current: 5,
            }
        );
        assert_eq!(
            sink.begin_revision(4, 0x4444).unwrap_err(),
            PublicationError::NonMonotonicRevision {
                requested: 4,
                current: 5,
            }
        );

        assert_eq!(
            sink.try_publish(5, 0x9999, ticket_5.cancellation(), "wrong-sig"),
            Err(PublicationError::SignatureMismatch {
                revision: 5,
                expected_signature: 0x5555,
                actual_signature: 0x9999,
            })
        );
        assert_eq!(sink.snapshot(), Ok(None));

        let committed = sink.publish_ticket(&ticket_5, "first-commit").unwrap();
        assert_eq!(
            sink.publish_ticket(&ticket_5, "duplicate-commit"),
            Err(PublicationError::AlreadyPublished { revision: 5 })
        );
        let current = sink.snapshot().unwrap().unwrap();
        assert!(Arc::ptr_eq(&current.output, &committed.output));
        assert_eq!(*current.output, "first-commit");
    }

    #[test]
    fn end_to_end_graph_execution_preserves_previous_f_cube_output_on_stale_and_cancel() {
        let dataset = f_cube(4);
        let sink = PublicationSink::new();

        // Revision 1: center probe => 135.0.
        let graph_1 = probe_graph(1, 4, [0.5, 0.5, 0.5]);
        let snap_1 = execute_and_publish(&sink, &graph_1, Arc::clone(&dataset)).unwrap();
        assert_eq!(snap_1.revision, 1);
        assert!((probed_point_pressure(&snap_1.output) - 135.0).abs() <= 1e-12);

        // Revision 2: cancelled before execution => fails and preserves revision 1 output.
        let graph_2 = probe_graph(2, 4, [0.0, 0.0, 0.0]);
        let ticket_2 = sink.begin_graph_revision(&graph_2).unwrap();
        ticket_2.cancel();
        assert_eq!(
            execute_ticket_and_publish(&sink, &ticket_2, &graph_2, Arc::clone(&dataset)),
            Err(PublicationError::Execution(ExecutionError::Cancelled))
        );
        let after_cancel = sink.snapshot().unwrap().unwrap();
        assert_eq!(after_cancel.revision, 1);
        assert!(Arc::ptr_eq(&after_cancel.output, &snap_1.output));
        assert!((probed_point_pressure(&after_cancel.output) - 135.0).abs() <= 1e-12);

        // Revision 3: computes outputs, but revision 4 supersedes before commit.
        let graph_3 = probe_graph(3, 4, [1.0, 1.0, 1.0]);
        let ticket_3 = sink.begin_graph_revision(&graph_3).unwrap();
        let computed_3 =
            execute_graph(&graph_3, Arc::clone(&dataset), 3, ticket_3.cancellation()).unwrap();
        assert!((probed_point_pressure(&computed_3) - 170.0).abs() <= 1e-12);

        let graph_4 = probe_graph(4, 4, [0.0, 0.0, 0.0]);
        let ticket_4 = sink.begin_graph_revision(&graph_4).unwrap();
        assert_eq!(
            sink.publish_ticket(&ticket_3, computed_3),
            Err(PublicationError::StaleRevision {
                job_revision: 3,
                authoritative_revision: 4,
            })
        );
        let after_stale = sink.snapshot().unwrap().unwrap();
        assert_eq!(after_stale.revision, 1);
        assert!(Arc::ptr_eq(&after_stale.output, &snap_1.output));

        // Revision 4 commits cleanly and replaces revision 1.
        let snap_4 = execute_ticket_and_publish(&sink, &ticket_4, &graph_4, dataset).unwrap();
        assert_eq!(snap_4.revision, 4);
        assert!((probed_point_pressure(&snap_4.output) - 100.0).abs() <= 1e-12);
        let final_snap = sink.snapshot().unwrap().unwrap();
        assert!(Arc::ptr_eq(&final_snap.output, &snap_4.output));
    }

    #[test]
    fn concurrent_superseding_workers_never_overwrite_newer_revision_with_stale_output() {
        let sink = Arc::new(PublicationSink::new());
        let ticket_1 = sink.begin_revision(1, 0x01).unwrap();
        let _snap_1 = sink.publish_ticket(&ticket_1, 100_u64).unwrap();

        let ticket_2 = sink.begin_revision(2, 0x02).unwrap();
        let barrier = Arc::new(Barrier::new(2));

        let worker_result = thread::scope(|scope| {
            let sink_ref = Arc::clone(&sink);
            let barrier_ref = Arc::clone(&barrier);
            let handle = scope.spawn(move || {
                barrier_ref.wait();
                sink_ref.publish_ticket(&ticket_2, 200_u64)
            });

            let ticket_3 = sink.begin_revision(3, 0x03).unwrap();
            let snap_3 = sink.publish_ticket(&ticket_3, 300_u64).unwrap();
            assert_eq!(*snap_3.output, 300);

            barrier.wait();
            handle.join().expect("worker thread should not panic")
        });

        assert_eq!(
            worker_result,
            Err(PublicationError::StaleRevision {
                job_revision: 2,
                authoritative_revision: 3,
            })
        );
        let current = sink.snapshot().unwrap().unwrap();
        assert_eq!(current.revision, 3);
        assert_eq!(*current.output, 300);
    }
}
