//! Small immutable graph revisions and bounded job admission primitives.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
};

use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Source {
        generation: u64,
    },
    Surface,
    Slice {
        field: String,
        normal: [f64; 3],
        offset: f64,
    },
    Contour {
        field: String,
        value: f64,
    },
    Threshold {
        field: String,
        minimum: f64,
        maximum: f64,
    },
    Probe {
        point: [f64; 3],
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub operation: Operation,
    pub inputs: Vec<NodeId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphRevision {
    pub revision: u64,
    pub signature: u64,
    nodes: Arc<[Node]>,
}

impl GraphRevision {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn build(revision: u64, nodes: Vec<Node>) -> Result<Self, GraphError> {
        if revision == 0 {
            return Err(GraphError::ZeroRevision);
        }
        let mut sorted = nodes;
        sorted.sort_by_key(|node| node.id);
        for (index, node) in sorted.iter().enumerate() {
            if index > 0 && sorted[index - 1].id == node.id {
                return Err(GraphError::DuplicateNode(node.id));
            }
            let expected_inputs = match &node.operation {
                Operation::Source { .. } => 0,
                Operation::Surface
                | Operation::Slice { .. }
                | Operation::Contour { .. }
                | Operation::Threshold { .. }
                | Operation::Probe { .. } => 1,
            };
            if node.inputs.len() != expected_inputs {
                return Err(GraphError::InvalidInputCount {
                    node: node.id,
                    expected: expected_inputs,
                    actual: node.inputs.len(),
                });
            }
            if let Operation::Source { generation } = node.operation
                && generation == 0
            {
                return Err(GraphError::ZeroSourceGeneration(node.id));
            }
            for input in &node.inputs {
                if sorted
                    .binary_search_by_key(input, |candidate| candidate.id)
                    .is_err()
                {
                    return Err(GraphError::MissingInput {
                        node: node.id,
                        input: *input,
                    });
                }
            }
            validate_parameters(node)?;
        }

        let mut marks = vec![0_u8; sorted.len()];
        for index in 0..sorted.len() {
            visit(index, &sorted, &mut marks)?;
        }
        let signature = signature(&sorted);
        Ok(Self {
            revision,
            signature,
            nodes: sorted.into(),
        })
    }
}

fn validate_parameters(node: &Node) -> Result<(), GraphError> {
    match &node.operation {
        Operation::Slice {
            normal,
            offset,
            field,
        } => {
            if field.trim().is_empty()
                || normal.iter().any(|v| !v.is_finite())
                || !offset.is_finite()
                || normal.iter().all(|v| *v == 0.0)
            {
                return Err(GraphError::InvalidParameters(node.id));
            }
        }
        Operation::Contour { field, value } => {
            if field.trim().is_empty() || !value.is_finite() {
                return Err(GraphError::InvalidParameters(node.id));
            }
        }
        Operation::Threshold {
            field,
            minimum,
            maximum,
        } => {
            if field.trim().is_empty()
                || !minimum.is_finite()
                || !maximum.is_finite()
                || minimum > maximum
            {
                return Err(GraphError::InvalidParameters(node.id));
            }
        }
        Operation::Probe { point } if point.iter().any(|v| !v.is_finite()) => {
            return Err(GraphError::InvalidParameters(node.id));
        }
        _ => {}
    }
    Ok(())
}

fn visit(index: usize, nodes: &[Node], marks: &mut [u8]) -> Result<(), GraphError> {
    match marks[index] {
        1 => return Err(GraphError::Cycle(nodes[index].id)),
        2 => return Ok(()),
        _ => {}
    }
    marks[index] = 1;
    for input in &nodes[index].inputs {
        let upstream = nodes
            .binary_search_by_key(input, |node| node.id)
            .map_err(|_| GraphError::MissingInput {
                node: nodes[index].id,
                input: *input,
            })?;
        visit(upstream, nodes, marks)?;
    }
    marks[index] = 2;
    Ok(())
}

fn signature(nodes: &[Node]) -> u64 {
    // FNV-1a is used as a stable cache discriminator, not as a security boundary.
    let mut hash = 0xcbf29ce484222325_u64;
    let mut add = |bytes: &[u8]| {
        for byte in bytes {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    };
    for node in nodes {
        add(&node.id.0.to_le_bytes());
        match &node.operation {
            Operation::Source { generation } => {
                add(b"source");
                add(&generation.to_le_bytes());
            }
            Operation::Surface => add(b"surface"),
            Operation::Slice {
                normal,
                offset,
                field,
            } => {
                add(b"slice");
                add(&(field.len() as u64).to_le_bytes());
                add(field.as_bytes());
                for v in normal {
                    add(&v.to_bits().to_le_bytes());
                }
                add(&offset.to_bits().to_le_bytes());
            }
            Operation::Contour { field, value } => {
                add(b"contour");
                add(field.as_bytes());
                add(&value.to_bits().to_le_bytes());
            }
            Operation::Threshold {
                field,
                minimum,
                maximum,
            } => {
                add(b"threshold");
                add(field.as_bytes());
                add(&minimum.to_bits().to_le_bytes());
                add(&maximum.to_bits().to_le_bytes());
            }
            Operation::Probe { point } => {
                add(b"probe");
                for v in point {
                    add(&v.to_bits().to_le_bytes());
                }
            }
        }
        for input in &node.inputs {
            add(&input.0.to_le_bytes());
        }
        add(&[0xff]);
    }
    hash
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("graph revision must be greater than zero")]
    ZeroRevision,
    #[error("node ID {0:?} is duplicated")]
    DuplicateNode(NodeId),
    #[error("node {node:?} references missing input {input:?}")]
    MissingInput { node: NodeId, input: NodeId },
    #[error("graph contains a cycle at node {0:?}")]
    Cycle(NodeId),
    #[error("source node {0:?} has generation zero")]
    ZeroSourceGeneration(NodeId),
    #[error("node {0:?} has invalid operation parameters")]
    InvalidParameters(NodeId),
    #[error("node {node:?} has {actual} inputs; expected {expected}")]
    InvalidInputCount {
        node: NodeId,
        expected: usize,
        actual: usize,
    },
}

/// A cancellation flag owned by a job request. It is safe to share with workers.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SubmitError {
    #[error("job queue is full")]
    Full,
    #[error("job queue capacity must be greater than zero")]
    InvalidCapacity,
    #[error("job queue has been closed")]
    Closed,
}

pub struct JobSubmitter<T>(SyncSender<T>);
pub struct JobReceiver<T>(Mutex<Receiver<T>>);

/// Create a non-blocking bounded queue. A zero capacity is rejected.
pub fn bounded_job_queue<T>(
    capacity: usize,
) -> Result<(JobSubmitter<T>, JobReceiver<T>), SubmitError> {
    if capacity == 0 {
        return Err(SubmitError::InvalidCapacity);
    }
    let (sender, receiver) = mpsc::sync_channel(capacity);
    Ok((JobSubmitter(sender), JobReceiver(Mutex::new(receiver))))
}

impl<T> JobSubmitter<T> {
    pub fn try_submit(&self, job: T) -> Result<(), SubmitError> {
        self.0.try_send(job).map_err(|error| match error {
            TrySendError::Full(_) => SubmitError::Full,
            TrySendError::Disconnected(_) => SubmitError::Closed,
        })
    }
}

impl<T> JobReceiver<T> {
    pub fn try_receive(&self) -> Result<T, TryRecvError> {
        self.0
            .lock()
            .map_err(|_| TryRecvError::Disconnected)?
            .try_recv()
    }
}

/// Whether a completed result is still allowed to replace the current sink value.
pub fn may_publish(
    job_revision: u64,
    current_revision: u64,
    cancelled: &CancellationToken,
) -> bool {
    job_revision == current_revision && !cancelled.is_cancelled()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_have_stable_signatures_and_validate_edges() {
        let source = Node {
            id: NodeId(1),
            operation: Operation::Source { generation: 7 },
            inputs: vec![],
        };
        let output = Node {
            id: NodeId(2),
            operation: Operation::Threshold {
                field: "pressure".into(),
                minimum: 1.0,
                maximum: 4.0,
            },
            inputs: vec![NodeId(1)],
        };
        let a = GraphRevision::build(1, vec![source.clone(), output.clone()]).unwrap();
        let b = GraphRevision::build(2, vec![output, source]).unwrap();
        assert_eq!(a.signature, b.signature);
        let cycle = vec![
            Node {
                id: NodeId(1),
                operation: Operation::Surface,
                inputs: vec![NodeId(2)],
            },
            Node {
                id: NodeId(2),
                operation: Operation::Surface,
                inputs: vec![NodeId(1)],
            },
        ];
        assert!(matches!(
            GraphRevision::build(3, cycle),
            Err(GraphError::Cycle(_))
        ));
        let source_with_input = vec![
            Node {
                id: NodeId(1),
                operation: Operation::Source { generation: 1 },
                inputs: vec![NodeId(2)],
            },
            Node {
                id: NodeId(2),
                operation: Operation::Surface,
                inputs: vec![NodeId(1)],
            },
        ];
        assert!(matches!(
            GraphRevision::build(4, source_with_input),
            Err(GraphError::InvalidInputCount { .. })
        ));
    }

    #[test]
    fn queue_is_bounded_and_results_obey_revision_and_cancel() {
        assert!(matches!(
            bounded_job_queue::<u8>(0),
            Err(SubmitError::InvalidCapacity)
        ));
        let (submit, receive) = bounded_job_queue(1).unwrap();
        submit.try_submit("first").unwrap();
        assert_eq!(submit.try_submit("second"), Err(SubmitError::Full));
        assert_eq!(receive.try_receive().unwrap(), "first");
        let token = CancellationToken::default();
        assert!(may_publish(5, 5, &token));
        assert!(!may_publish(4, 5, &token));
        token.cancel();
        assert!(!may_publish(5, 5, &token));
    }
}
