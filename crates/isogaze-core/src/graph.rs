//! Small immutable graph revisions and bounded job admission primitives.

use std::collections::BTreeSet;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    Association,
    flow::{Seeds, TraceOptions},
    operators::{Calculator, Clip, Derivative, OperatorError, Warp},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

#[derive(Debug, Clone, PartialEq, JsonSchema, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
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
    Streamlines {
        field: String,
        association: Association,
        #[serde(default)]
        seeds: Seeds,
        #[serde(default)]
        options: TraceOptions,
    },
    Clip(Clip),
    Calculator(Calculator),
    Derivative(Derivative),
    Convert {
        to: Association,
    },
    Integrate,
    Warp(Warp),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: NodeId,
    pub operation: Operation,
    pub inputs: Vec<NodeId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageKind {
    Analysis,
    Geometry,
    Mesh,
    Case,
    Solve,
    Verify,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortType {
    Dataset,
    Surface,
    Slice,
    Contour,
    Threshold,
    Probe,
    Geometry,
    Mesh,
    Case,
    Solution,
    Report,
    Filtered,
}

impl PortType {
    pub fn satisfies(self, expected: Self) -> bool {
        self == expected
            || (expected == Self::Dataset
                && matches!(
                    self,
                    Self::Surface | Self::Slice | Self::Contour | Self::Threshold | Self::Filtered
                ))
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dataset => "dataset",
            Self::Surface => "surface",
            Self::Slice => "slice",
            Self::Contour => "contour",
            Self::Threshold => "threshold",
            Self::Probe => "probe",
            Self::Geometry => "geometry",
            Self::Mesh => "mesh",
            Self::Case => "case",
            Self::Solution => "solution",
            Self::Report => "report",
            Self::Filtered => "filtered dataset",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CostClass {
    Input,
    Compute,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutputPort {
    pub stage: NodeId,
    pub port: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StageInput {
    pub source: OutputPort,
    pub port_type: PortType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineStage {
    pub outputs: Vec<PortType>,
    pub cost: CostClass,
    pub content_signature: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StageOperation {
    Analysis(Operation),
    Geometry(PipelineStage),
    Mesh(PipelineStage),
    Case(PipelineStage),
    Solve(PipelineStage),
    Verify(PipelineStage),
}

impl StageOperation {
    pub fn kind(&self) -> StageKind {
        match self {
            Self::Analysis(_) => StageKind::Analysis,
            Self::Geometry(_) => StageKind::Geometry,
            Self::Mesh(_) => StageKind::Mesh,
            Self::Case(_) => StageKind::Case,
            Self::Solve(_) => StageKind::Solve,
            Self::Verify(_) => StageKind::Verify,
        }
    }

    pub fn outputs(&self) -> &[PortType] {
        match self {
            Self::Analysis(operation) => match operation {
                Operation::Source { .. } => &[PortType::Dataset],
                Operation::Surface => &[PortType::Surface],
                Operation::Slice { .. } => &[PortType::Slice],
                Operation::Contour { .. } => &[PortType::Contour],
                Operation::Threshold { .. } => &[PortType::Threshold],
                Operation::Probe { .. } => &[PortType::Probe],
                Operation::Streamlines { .. }
                | Operation::Clip(_)
                | Operation::Calculator(_)
                | Operation::Derivative(_)
                | Operation::Convert { .. }
                | Operation::Integrate
                | Operation::Warp(_) => &[PortType::Filtered],
            },
            Self::Geometry(stage)
            | Self::Mesh(stage)
            | Self::Case(stage)
            | Self::Solve(stage)
            | Self::Verify(stage) => &stage.outputs,
        }
    }

    pub fn cost(&self) -> CostClass {
        match self {
            Self::Analysis(Operation::Source { .. }) => CostClass::Input,
            Self::Analysis(_) => CostClass::Compute,
            Self::Geometry(stage)
            | Self::Mesh(stage)
            | Self::Case(stage)
            | Self::Solve(stage)
            | Self::Verify(stage) => stage.cost,
        }
    }

    pub fn content_signature(&self) -> u64 {
        match self {
            Self::Analysis(operation) => {
                let mut hash = Signature::new();
                hash.operation(operation);
                hash.0
            }
            Self::Geometry(stage)
            | Self::Mesh(stage)
            | Self::Case(stage)
            | Self::Solve(stage)
            | Self::Verify(stage) => stage.content_signature,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    pub id: NodeId,
    pub operation: StageOperation,
    pub inputs: Vec<StageInput>,
}

impl From<Node> for Stage {
    fn from(node: Node) -> Self {
        Self {
            id: node.id,
            operation: StageOperation::Analysis(node.operation),
            inputs: node
                .inputs
                .into_iter()
                .map(|stage| StageInput {
                    source: OutputPort { stage, port: 0 },
                    port_type: PortType::Dataset,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagePlan {
    pub rerun: Vec<NodeId>,
    pub reuse: Vec<OutputPort>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GraphRevision {
    pub revision: u64,
    pub signature: u64,
    nodes: Arc<[Node]>,
    stages: Arc<[Stage]>,
    order: Arc<[usize]>,
}

impl GraphRevision {
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    pub fn build(revision: u64, nodes: Vec<Node>) -> Result<Self, GraphError> {
        Self::build_inner(
            revision,
            nodes.into_iter().map(Stage::from).collect(),
            false,
        )
    }

    pub fn build_stages(revision: u64, stages: Vec<Stage>) -> Result<Self, GraphError> {
        Self::build_inner(revision, stages, true)
    }

    fn build_inner(
        revision: u64,
        mut stages: Vec<Stage>,
        validate_ports: bool,
    ) -> Result<Self, GraphError> {
        if revision == 0 {
            return Err(GraphError::ZeroRevision);
        }
        stages.sort_by_key(|stage| stage.id);
        for (index, stage) in stages.iter().enumerate() {
            if index > 0 && stages[index - 1].id == stage.id {
                return Err(GraphError::DuplicateNode(stage.id));
            }
            if let StageOperation::Analysis(operation) = &stage.operation {
                validate_analysis(stage, operation)?;
            }
        }
        let order = topological_order(&stages)?;
        let nodes: Vec<_> = stages
            .iter()
            .filter_map(|stage| {
                let StageOperation::Analysis(operation) = &stage.operation else {
                    return None;
                };
                Some(Node {
                    id: stage.id,
                    operation: operation.clone(),
                    inputs: stage
                        .inputs
                        .iter()
                        .map(|input| input.source.stage)
                        .collect(),
                })
            })
            .collect();
        let signature = if nodes.len() == stages.len() {
            signature(&nodes)
        } else {
            stage_signature(&stages)
        };
        let graph = Self {
            revision,
            signature,
            nodes: nodes.into(),
            stages: stages.into(),
            order: order.into(),
        };
        if validate_ports {
            graph.validate_ports()?;
        }
        Ok(graph)
    }

    pub fn plan(&self, previous: Option<&Self>) -> Result<StagePlan, GraphError> {
        self.validate_ports()?;
        if let Some(previous) = previous {
            previous.validate_ports()?;
        }
        let mut changed = BTreeSet::new();
        let mut plan = StagePlan {
            rerun: Vec::new(),
            reuse: Vec::new(),
        };
        for stage in self.ordered_stages() {
            let reusable = previous
                .and_then(|graph| graph.stage(stage.id))
                .is_some_and(|old| {
                    old == stage
                        && old.operation.content_signature() == stage.operation.content_signature()
                })
                && stage
                    .inputs
                    .iter()
                    .all(|input| !changed.contains(&input.source.stage));
            if reusable {
                plan.reuse
                    .extend((0..stage.operation.outputs().len()).map(|port| OutputPort {
                        stage: stage.id,
                        port,
                    }));
            } else {
                changed.insert(stage.id);
                plan.rerun.push(stage.id);
            }
        }
        Ok(plan)
    }

    pub(crate) fn ordered_stages(&self) -> impl Iterator<Item = &Stage> {
        self.order.iter().map(|&index| &self.stages[index])
    }

    fn stage(&self, id: NodeId) -> Option<&Stage> {
        self.stages
            .binary_search_by_key(&id, |stage| stage.id)
            .ok()
            .map(|index| &self.stages[index])
    }

    pub(crate) fn validate_ports(&self) -> Result<(), GraphError> {
        for stage in self.ordered_stages() {
            for input in &stage.inputs {
                let actual = self
                    .stage(input.source.stage)
                    .and_then(|upstream| upstream.operation.outputs().get(input.source.port))
                    .copied()
                    .ok_or(GraphError::MissingOutputPort {
                        node: stage.id,
                        source_port: input.source,
                    })?;
                if !actual.satisfies(input.port_type) {
                    return Err(GraphError::PortTypeMismatch {
                        node: stage.id,
                        source_port: input.source,
                        expected: input.port_type,
                        actual,
                    });
                }
            }
        }
        Ok(())
    }
}

fn validate_analysis(stage: &Stage, operation: &Operation) -> Result<(), GraphError> {
    let expected = usize::from(!matches!(operation, Operation::Source { .. }));
    if stage.inputs.len() != expected {
        return Err(GraphError::InvalidInputCount {
            node: stage.id,
            expected,
            actual: stage.inputs.len(),
        });
    }
    if let [input] = stage.inputs.as_slice()
        && input.port_type != PortType::Dataset
    {
        return Err(GraphError::PortTypeMismatch {
            node: stage.id,
            source_port: input.source,
            expected: PortType::Dataset,
            actual: input.port_type,
        });
    }
    if matches!(operation, Operation::Source { generation: 0 }) {
        return Err(GraphError::ZeroSourceGeneration(stage.id));
    }
    validate_parameters(stage.id, operation)
}

fn topological_order(stages: &[Stage]) -> Result<Vec<usize>, GraphError> {
    let mut in_degree = vec![0; stages.len()];
    let mut dependents = vec![Vec::new(); stages.len()];
    for (index, stage) in stages.iter().enumerate() {
        in_degree[index] = stage.inputs.len();
        for input in &stage.inputs {
            let upstream = stages
                .binary_search_by_key(&input.source.stage, |stage| stage.id)
                .map_err(|_| GraphError::MissingInput {
                    node: stage.id,
                    input: input.source.stage,
                })?;
            dependents[upstream].push(index);
        }
    }
    let mut ready: BTreeSet<_> = in_degree
        .iter()
        .enumerate()
        .filter_map(|(index, &degree)| (degree == 0).then_some(index))
        .collect();
    let mut order = Vec::with_capacity(stages.len());
    while let Some(index) = ready.pop_first() {
        order.push(index);
        for &dependent in &dependents[index] {
            in_degree[dependent] -= 1;
            if in_degree[dependent] == 0 {
                ready.insert(dependent);
            }
        }
    }
    if let Some(mut index) = in_degree.iter().position(|&degree| degree != 0) {
        let mut visited = BTreeSet::new();
        while visited.insert(index) {
            index = stages[index]
                .inputs
                .iter()
                .map(|input| {
                    stages
                        .binary_search_by_key(&input.source.stage, |stage| stage.id)
                        .expect("stage inputs were validated")
                })
                .find(|&upstream| in_degree[upstream] != 0)
                .expect("unresolved stage has an unresolved input");
        }
        return Err(GraphError::Cycle(stages[index].id));
    }
    Ok(order)
}

fn validate_parameters(id: NodeId, operation: &Operation) -> Result<(), GraphError> {
    match operation {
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
                return Err(GraphError::InvalidParameters(id));
            }
        }
        Operation::Contour { field, value } => {
            if field.trim().is_empty() || !value.is_finite() {
                return Err(GraphError::InvalidParameters(id));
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
                return Err(GraphError::InvalidParameters(id));
            }
        }
        Operation::Probe { point } if point.iter().any(|v| !v.is_finite()) => {
            return Err(GraphError::InvalidParameters(id));
        }
        Operation::Streamlines {
            field,
            seeds,
            options,
            ..
        } if field.trim().is_empty()
            || seeds.validate().is_err()
            || options.validate().is_err() =>
        {
            return Err(GraphError::InvalidParameters(id));
        }
        Operation::Clip(clip) => reject(id, clip.validate())?,
        Operation::Calculator(calculator) => reject(id, calculator.validate())?,
        Operation::Warp(warp) => reject(id, warp.validate())?,
        _ => {}
    }
    Ok(())
}

fn reject(node: NodeId, checked: Result<(), OperatorError>) -> Result<(), GraphError> {
    checked.map_err(|error| GraphError::RefusedParameters {
        node,
        reason: error.to_string(),
    })
}

struct Signature(u64);

impl Signature {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }

    fn add(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    }

    fn operation(&mut self, operation: &Operation) {
        match operation {
            Operation::Source { generation } => {
                self.add(b"source");
                self.add(&generation.to_le_bytes());
            }
            Operation::Surface => self.add(b"surface"),
            Operation::Slice {
                normal,
                offset,
                field,
            } => {
                self.add(b"slice");
                self.add(&(field.len() as u64).to_le_bytes());
                self.add(field.as_bytes());
                for v in normal {
                    self.add(&v.to_bits().to_le_bytes());
                }
                self.add(&offset.to_bits().to_le_bytes());
            }
            Operation::Contour { field, value } => {
                self.add(b"contour");
                self.add(field.as_bytes());
                self.add(&value.to_bits().to_le_bytes());
            }
            Operation::Threshold {
                field,
                minimum,
                maximum,
            } => {
                self.add(b"threshold");
                self.add(field.as_bytes());
                self.add(&minimum.to_bits().to_le_bytes());
                self.add(&maximum.to_bits().to_le_bytes());
            }
            Operation::Streamlines {
                field,
                association,
                seeds,
                options,
            } => {
                self.add(b"streamlines");
                self.add(
                    &serde_json::to_vec(&(field, association, seeds, options))
                        .expect("streamline parameters are serializable"),
                );
            }
            Operation::Clip(_)
            | Operation::Calculator(_)
            | Operation::Derivative(_)
            | Operation::Convert { .. }
            | Operation::Integrate
            | Operation::Warp(_) => {
                self.add(b"filter");
                self.add(
                    &serde_json::to_vec(operation).expect("filter parameters are serializable"),
                );
            }
            Operation::Probe { point } => {
                self.add(b"probe");
                for v in point {
                    self.add(&v.to_bits().to_le_bytes());
                }
            }
        }
    }
}

fn signature(nodes: &[Node]) -> u64 {
    let mut hash = Signature::new();
    for node in nodes {
        hash.add(&node.id.0.to_le_bytes());
        hash.operation(&node.operation);
        for input in &node.inputs {
            hash.add(&input.0.to_le_bytes());
        }
        hash.add(&[0xff]);
    }
    hash.0
}

fn stage_signature(stages: &[Stage]) -> u64 {
    let mut hash = Signature::new();
    hash.add(b"stages");
    for stage in stages {
        hash.add(&stage.id.0.to_le_bytes());
        hash.add(&[stage.operation.kind() as u8, stage.operation.cost() as u8]);
        hash.add(&stage.operation.content_signature().to_le_bytes());
        let outputs = stage.operation.outputs();
        hash.add(&(outputs.len() as u64).to_le_bytes());
        for output in outputs {
            hash.add(&[*output as u8]);
        }
        hash.add(&(stage.inputs.len() as u64).to_le_bytes());
        for input in &stage.inputs {
            hash.add(&input.source.stage.0.to_le_bytes());
            hash.add(&(input.source.port as u64).to_le_bytes());
            hash.add(&[input.port_type as u8]);
        }
    }
    hash.0
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GraphError {
    #[error("graph revision must be greater than zero")]
    ZeroRevision,
    #[error("node ID {0:?} is duplicated")]
    DuplicateNode(NodeId),
    #[error("node {node:?} references missing input {input:?}")]
    MissingInput { node: NodeId, input: NodeId },
    #[error("node {node:?} references missing output port {source_port:?}")]
    MissingOutputPort {
        node: NodeId,
        source_port: OutputPort,
    },
    #[error("node {node:?} expects {expected:?} at {source_port:?}, got {actual:?}")]
    PortTypeMismatch {
        node: NodeId,
        source_port: OutputPort,
        expected: PortType,
        actual: PortType,
    },
    #[error("graph contains a cycle at node {0:?}")]
    Cycle(NodeId),
    #[error("source node {0:?} has generation zero")]
    ZeroSourceGeneration(NodeId),
    #[error("the filters that the project saved cannot be read: {0}")]
    UnreadableFilters(String),
    #[error("filter #{} cannot run: {reason}", node.0)]
    RefusedParameters { node: NodeId, reason: String },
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
