//! Bounded Phase 02 DAG executor for validated [`GraphRevision`] snapshots.
//!
//! # Execution Contract
//! - Executes a validated [`GraphRevision`] in deterministic topological order without assuming
//!   that [`NodeId`] ordering matches dependency order.
//! - Requires exactly one [`Operation::Source`] node whose `generation` matches the supplied
//!   [`Dataset::source_generation`].
//! - Applies each [`Operation`] to the corresponding analytic operator in [`crate::operators`].
//! - Checks [`may_publish`] against `authoritative_revision` and `cancellation` both before
//!   execution starts and immediately before returning outputs, and checks cancellation before
//!   every node. Stale or cancelled executions return no outputs.

use std::collections::BTreeMap;
use std::sync::Arc;

use thiserror::Error;

pub use crate::graph_memory::estimate_graph_peak_bytes;

use crate::{
    Association, Dataset,
    flow::{FlowError, execute_streamlines},
    graph::{
        CancellationToken, GraphError, GraphRevision, NodeId, Operation, StageKind, StageOperation,
        may_publish,
    },
    operators::{
        CellThreshold, ContourResult, OperatorError, Plane, ProbeResult, SliceResult,
        SurfaceResult, contour_with_dataset, convert, extract_surface, integrate, probe, slice,
        threshold_with_dataset,
    },
    resources::{Budget, Lease, ResourceError, Resources},
    shape::is_quadratic,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Filtered<T> {
    pub result: T,
    pub dataset: Arc<Dataset>,
}

impl<T> Filtered<T> {
    pub fn new((result, dataset): (T, Dataset)) -> Self {
        Self {
            result,
            dataset: Arc::new(dataset),
        }
    }
}

impl<T> std::ops::Deref for Filtered<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.result
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Measure {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FilterResult {
    pub filter: &'static str,
    pub measures: Vec<Measure>,
}

/// Typed output produced by one executed node in a [`GraphRevision`].
#[derive(Debug, Clone, PartialEq)]
pub enum ExecutionOutput {
    Source(Arc<Dataset>),
    Surface(Filtered<SurfaceResult>),
    Slice(Filtered<SliceResult>),
    Contour(Filtered<ContourResult>),
    Threshold(Filtered<CellThreshold>),
    Probe(ProbeResult),
    Filtered(Filtered<FilterResult>),
    Failed(NodeFailure),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NodeFailure {
    pub filter: &'static str,
    pub reason: String,
    pub upstream: Option<NodeId>,
    pub cause: Option<Arc<ExecutionError>>,
}

pub fn first_failure(
    outputs: &BTreeMap<NodeId, ExecutionOutput>,
) -> Option<(NodeId, &NodeFailure)> {
    outputs.iter().find_map(|(&id, output)| {
        output
            .failure()
            .filter(|failure| failure.upstream.is_none())
            .map(|failure| (id, failure))
    })
}

impl ExecutionOutput {
    /// Returns a stable port kind label for this output variant.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Source(_) => "source",
            Self::Surface(_) => "surface",
            Self::Slice(_) => "slice",
            Self::Contour(_) => "contour",
            Self::Threshold(_) => "threshold",
            Self::Probe(_) => "probe",
            Self::Filtered(output) => output.filter,
            Self::Failed(failure) => failure.filter,
        }
    }

    pub fn failure(&self) -> Option<&NodeFailure> {
        match self {
            Self::Failed(failure) => Some(failure),
            _ => None,
        }
    }

    pub fn dataset(&self) -> Option<&Arc<Dataset>> {
        match self {
            Self::Source(dataset) => Some(dataset),
            Self::Surface(output) => Some(&output.dataset),
            Self::Slice(output) => Some(&output.dataset),
            Self::Contour(output) => Some(&output.dataset),
            Self::Threshold(output) => Some(&output.dataset),
            Self::Filtered(output) => Some(&output.dataset),
            Self::Probe(_) | Self::Failed(_) => None,
        }
    }
}

/// Typed errors returned by [`execute_graph`].
#[derive(Debug, Error, PartialEq)]
pub enum ExecutionError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error("stage {node:?} of kind {kind:?} is unsupported")]
    Unsupported { node: NodeId, kind: StageKind },
    #[error("graph must contain exactly one source node; found {actual}")]
    InvalidSourceCount { actual: usize },
    #[error(
        "source node {node:?} requires dataset generation {expected_generation}, got {dataset_generation}"
    )]
    SourceGenerationMismatch {
        node: NodeId,
        expected_generation: u64,
        dataset_generation: u64,
    },
    #[error(
        "node {node:?} cannot consume {actual} output from input node {input:?}; expected {expected}"
    )]
    UnsupportedPortConnection {
        node: NodeId,
        input: NodeId,
        expected: &'static str,
        actual: &'static str,
    },
    #[error("slice node {node:?} requires a 1-component scalar Point field on the source dataset")]
    MissingSliceScalarField { node: NodeId },
    #[error("operator failed at node {node:?}: {source}")]
    Operator {
        node: NodeId,
        #[source]
        source: OperatorError,
    },
    #[error("flow tracing failed at node {node:?}: {source}")]
    Flow {
        node: NodeId,
        #[source]
        source: FlowError,
    },
    #[error("graph execution cancelled")]
    Cancelled,
    #[error(
        "graph revision {graph_revision} is stale for authoritative revision {authoritative_revision}"
    )]
    StaleRevision {
        graph_revision: u64,
        authoritative_revision: u64,
    },
    #[error(transparent)]
    Resource(#[from] ResourceError),
}

#[derive(Debug)]
pub struct AdmittedExecution {
    pub outputs: BTreeMap<NodeId, ExecutionOutput>,
    _lease: Lease,
}

pub fn execute_graph_admitted(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    budget: &Budget,
    peak_memory: u64,
) -> Result<AdmittedExecution, ExecutionError> {
    admit_execution(
        graph,
        source,
        authoritative_revision,
        cancellation,
        budget,
        peak_memory,
        execute_graph,
    )
}

type ExecuteGraph = fn(
    &GraphRevision,
    Arc<Dataset>,
    u64,
    &CancellationToken,
) -> Result<BTreeMap<NodeId, ExecutionOutput>, ExecutionError>;

fn admit_execution(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    budget: &Budget,
    peak_memory: u64,
    execute: ExecuteGraph,
) -> Result<AdmittedExecution, ExecutionError> {
    ensure_publishable(graph.revision, authoritative_revision, cancellation)?;
    reject_unsupported(graph)?;
    let lease = budget.try_reserve(Resources {
        memory: peak_memory,
        disk: 0,
        ..Resources::default()
    })?;
    let outputs = execute(graph, source, authoritative_revision, cancellation)?;
    Ok(AdmittedExecution {
        outputs,
        _lease: lease,
    })
}

/// Executes a validated [`GraphRevision`] against `source` in topological order.
///
/// Publication eligibility is checked via [`may_publish`] before execution begins and again
/// immediately before returning outputs. Cancellation is also checked before every node so that
/// cancelled or stale runs stop promptly and never return partial results.
pub fn execute_graph(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
) -> Result<BTreeMap<NodeId, ExecutionOutput>, ExecutionError> {
    execute_graph_with_observer(graph, source, authoritative_revision, cancellation, |_| {})
}

pub fn execute_graph_partial(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
) -> Result<BTreeMap<NodeId, ExecutionOutput>, ExecutionError> {
    execute_nodes(
        graph,
        source,
        authoritative_revision,
        cancellation,
        true,
        |_| {},
    )
}

fn execute_graph_with_observer<F>(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    on_node_executed: F,
) -> Result<BTreeMap<NodeId, ExecutionOutput>, ExecutionError>
where
    F: FnMut(NodeId),
{
    execute_nodes(
        graph,
        source,
        authoritative_revision,
        cancellation,
        false,
        on_node_executed,
    )
}

fn execute_nodes(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    partial: bool,
    mut on_node_executed: impl FnMut(NodeId),
) -> Result<BTreeMap<NodeId, ExecutionOutput>, ExecutionError> {
    ensure_publishable(graph.revision, authoritative_revision, cancellation)?;

    reject_unsupported(graph)?;
    validate_source(graph, &source)?;
    graph.validate_ports().map_err(|error| match error {
        GraphError::PortTypeMismatch {
            node,
            source_port,
            expected,
            actual,
        } => ExecutionError::UnsupportedPortConnection {
            node,
            input: source_port.stage,
            expected: expected.label(),
            actual: actual.label(),
        },
        other => ExecutionError::Graph(other),
    })?;

    let mut outputs: BTreeMap<NodeId, ExecutionOutput> = BTreeMap::new();
    for stage in graph.ordered_stages() {
        if cancellation.is_cancelled() {
            return Err(ExecutionError::Cancelled);
        }
        let StageOperation::Analysis(operation) = &stage.operation else {
            return Err(ExecutionError::Unsupported {
                node: stage.id,
                kind: stage.operation.kind(),
            });
        };
        let parent = stage.inputs.first().map(|input| input.source.stage);
        let parent_output = parent.and_then(|id| outputs.get(&id));
        let output = if let Some(id) =
            parent.filter(|_| parent_output.and_then(ExecutionOutput::failure).is_some())
        {
            ExecutionOutput::Failed(NodeFailure {
                filter: operation_label(operation),
                reason: format!("Input node {} did not produce a result", id.0),
                upstream: Some(id),
                cause: None,
            })
        } else {
            let input = parent_output
                .and_then(ExecutionOutput::dataset)
                .unwrap_or(&source);
            match execute_analysis(stage.id, operation, input, cancellation) {
                Err(error) if partial && !matches!(error, ExecutionError::Cancelled) => {
                    ExecutionOutput::Failed(NodeFailure {
                        filter: operation_label(operation),
                        reason: match &error {
                            ExecutionError::Operator { source, .. } => source.to_string(),
                            ExecutionError::Flow { source, .. } => source.to_string(),
                            other => other.to_string(),
                        },
                        upstream: None,
                        cause: Some(Arc::new(error)),
                    })
                }
                result => result?,
            }
        };
        outputs.insert(stage.id, output);
        on_node_executed(stage.id);
    }

    ensure_publishable(graph.revision, authoritative_revision, cancellation)?;
    Ok(outputs)
}

fn operation_label(operation: &Operation) -> &'static str {
    match operation {
        Operation::Source { .. } => "source",
        Operation::Surface => "surface",
        Operation::Slice { .. } => "slice",
        Operation::Contour { .. } => "contour",
        Operation::Threshold { .. } => "threshold",
        Operation::Probe { .. } => "probe",
        Operation::Streamlines { .. } => "streamlines",
        Operation::Clip(_) => "clip",
        Operation::Calculator(_) => "calculator",
        Operation::Derivative(derivative) => derivative.quantity.name(),
        Operation::Convert {
            to: Association::Cell,
        } => "point_to_cell",
        Operation::Convert {
            to: Association::Point,
        } => "cell_to_point",
        Operation::Integrate => "integrate",
        Operation::Warp(_) => "warp",
    }
}

pub fn execute_graph_partial_admitted(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    budget: &Budget,
    peak_memory: u64,
) -> Result<AdmittedExecution, ExecutionError> {
    admit_execution(
        graph,
        source,
        authoritative_revision,
        cancellation,
        budget,
        peak_memory,
        execute_graph_partial,
    )
}

fn ensure_publishable(
    graph_revision: u64,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
) -> Result<(), ExecutionError> {
    if may_publish(graph_revision, authoritative_revision, cancellation) {
        return Ok(());
    }
    if cancellation.is_cancelled() {
        return Err(ExecutionError::Cancelled);
    }
    Err(ExecutionError::StaleRevision {
        graph_revision,
        authoritative_revision,
    })
}

fn reject_unsupported(graph: &GraphRevision) -> Result<(), ExecutionError> {
    if let Some(stage) = graph
        .ordered_stages()
        .find(|stage| stage.operation.kind() != StageKind::Analysis)
    {
        return Err(ExecutionError::Unsupported {
            node: stage.id,
            kind: stage.operation.kind(),
        });
    }
    Ok(())
}

fn validate_source(graph: &GraphRevision, source: &Dataset) -> Result<(), ExecutionError> {
    let mut sources = graph.stages().iter().filter_map(|stage| {
        if let StageOperation::Analysis(Operation::Source { generation }) = stage.operation {
            Some((stage.id, generation))
        } else {
            None
        }
    });
    let Some((node, expected_generation)) = sources.next() else {
        return Err(ExecutionError::InvalidSourceCount { actual: 0 });
    };
    let remaining = sources.count();
    if remaining > 0 {
        return Err(ExecutionError::InvalidSourceCount {
            actual: remaining + 1,
        });
    }
    if expected_generation != source.source_generation {
        return Err(ExecutionError::SourceGenerationMismatch {
            node,
            expected_generation,
            dataset_generation: source.source_generation,
        });
    }
    Ok(())
}

fn filtered(
    output: Result<(FilterResult, Dataset), OperatorError>,
) -> Result<ExecutionOutput, OperatorError> {
    output.map(|output| ExecutionOutput::Filtered(Filtered::new(output)))
}

fn needs_straight_cells(operation: &Operation) -> bool {
    !matches!(
        operation,
        Operation::Source { .. }
            | Operation::Calculator(_)
            | Operation::Warp(_)
            | Operation::Probe { .. }
            | Operation::Streamlines { .. }
    )
}

fn execute_analysis(
    node: NodeId,
    operation: &Operation,
    dataset: &Arc<Dataset>,
    cancellation: &CancellationToken,
) -> Result<ExecutionOutput, ExecutionError> {
    if needs_straight_cells(operation)
        && let Some(cell_index) = dataset
            .cells
            .types
            .iter()
            .position(|&kind| is_quadratic(kind))
    {
        return Err(ExecutionError::Operator {
            node,
            source: OperatorError::CurvedCell {
                cell_index,
                cell_type: dataset.cells.types[cell_index],
            },
        });
    }
    let output = match operation {
        Operation::Source { .. } => Ok(ExecutionOutput::Source(Arc::clone(dataset))),
        Operation::Surface => {
            extract_surface(dataset).map(|output| ExecutionOutput::Surface(Filtered::new(output)))
        }
        Operation::Slice {
            normal,
            offset,
            field,
        } => slice(
            dataset,
            Plane {
                normal: *normal,
                offset: *offset,
            },
            field,
        )
        .map(|output| ExecutionOutput::Slice(Filtered::new(output))),
        Operation::Contour { field, value } => contour_with_dataset(dataset, field, *value)
            .map(|output| ExecutionOutput::Contour(Filtered::new(output))),
        Operation::Threshold {
            field,
            minimum,
            maximum,
        } => threshold_with_dataset(dataset, field, *minimum, *maximum)
            .map(|output| ExecutionOutput::Threshold(Filtered::new(output))),
        Operation::Probe { point } => probe(dataset, *point).map(ExecutionOutput::Probe),
        Operation::Streamlines {
            field,
            association,
            seeds,
            options,
        } => {
            return execute_streamlines(
                node,
                dataset,
                *association,
                field,
                *seeds,
                *options,
                cancellation,
            );
        }
        Operation::Clip(clip) => filtered(clip.apply(dataset, cancellation)),
        Operation::Calculator(calculator) => filtered(calculator.apply(dataset, cancellation)),
        Operation::Derivative(derivative) => filtered(derivative.apply(dataset, cancellation)),
        Operation::Convert { to } => filtered(convert(dataset, *to, cancellation)),
        Operation::Integrate => filtered(integrate(dataset, cancellation)),
        Operation::Warp(warp) => filtered(warp.apply(dataset)),
    };
    output.map_err(|source| match source {
        OperatorError::Cancelled => ExecutionError::Cancelled,
        source => ExecutionError::Operator { node, source },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Association;
    use crate::graph::Node;
    use crate::{VtkDtype, vtk_xml::parse_vtu_ascii};

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    fn f_cube(generation: u64) -> Arc<Dataset> {
        Arc::new(parse_vtu_ascii(F_CUBE, generation).expect("F-CUBE fixture should parse"))
    }

    fn non_topological_f_cube_graph(revision: u64, generation: u64) -> GraphRevision {
        // Deliberately assign the Source node the largest NodeId so GraphRevision::nodes()
        // (which is sorted by NodeId ascending) is NOT in topological order.
        let source_id = NodeId(99);
        GraphRevision::build(
            revision,
            vec![
                Node {
                    id: NodeId(5),
                    operation: Operation::Probe {
                        point: [0.5, 0.5, 0.5],
                    },
                    inputs: vec![source_id],
                },
                Node {
                    id: NodeId(42),
                    operation: Operation::Surface,
                    inputs: vec![source_id],
                },
                Node {
                    id: NodeId(12),
                    operation: Operation::Slice {
                        field: "pressure".into(),
                        normal: [0.0, 0.0, 1.0],
                        offset: 0.5,
                    },
                    inputs: vec![source_id],
                },
                Node {
                    id: NodeId(3),
                    operation: Operation::Contour {
                        field: "pressure".into(),
                        value: 135.0,
                    },
                    inputs: vec![source_id],
                },
                Node {
                    id: NodeId(19),
                    operation: Operation::Threshold {
                        field: "pressure".into(),
                        minimum: 135.0,
                        maximum: 135.0,
                    },
                    inputs: vec![source_id],
                },
                Node {
                    id: source_id,
                    operation: Operation::Source { generation },
                    inputs: vec![],
                },
            ],
        )
        .expect("graph revision should build")
    }

    #[test]
    fn executes_non_topological_node_ids_and_matches_f_cube_exact_values() {
        let dataset = f_cube(4);
        let graph = non_topological_f_cube_graph(3, 4);

        // Confirm GraphRevision::nodes() puts the Source node last, not first.
        assert_eq!(graph.nodes().first().unwrap().id, NodeId(3));
        assert_eq!(graph.nodes().last().unwrap().id, NodeId(99));

        let mut execution_order = Vec::new();
        let outputs = execute_graph_with_observer(
            &graph,
            Arc::clone(&dataset),
            3,
            &CancellationToken::default(),
            |node_id| execution_order.push(node_id),
        )
        .expect("non-topological graph should execute");

        assert_eq!(
            execution_order,
            vec![
                NodeId(99),
                NodeId(3),
                NodeId(5),
                NodeId(12),
                NodeId(19),
                NodeId(42),
            ]
        );
        assert_eq!(outputs.len(), 6);

        // Also exercise the public entrypoint directly.
        let public_outputs = execute_graph(
            &graph,
            Arc::clone(&dataset),
            3,
            &CancellationToken::default(),
        )
        .expect("public execute_graph should succeed");
        assert_eq!(public_outputs, outputs);

        // Source output shares the input Arc<Dataset> without copying.
        match outputs.get(&NodeId(99)).unwrap() {
            ExecutionOutput::Source(out_ds) => {
                assert!(Arc::ptr_eq(out_ds, &dataset));
                assert_eq!(out_ds.source_generation, 4);
            }
            other => panic!("expected Source output, got {other:?}"),
        }

        // Surface output: 6 unit faces, total area 6.0.
        match outputs.get(&NodeId(42)).unwrap() {
            ExecutionOutput::Surface(surface) => {
                assert_eq!(surface.source_cell_index, 0);
                assert_eq!(surface.faces.len(), 6);
                assert!((surface.total_area - 6.0).abs() <= 1e-12);
                assert!(
                    surface
                        .faces
                        .iter()
                        .all(|face| (face.area - 1.0).abs() <= 1e-12)
                );
            }
            other => panic!("expected Surface output, got {other:?}"),
        }

        // Slice output at z = 0.5: 4 vertices, area 1.0, pressure range [120, 150], mean 135.
        match outputs.get(&NodeId(12)).unwrap() {
            ExecutionOutput::Slice(slice) => {
                assert_eq!(slice.field_name, "pressure");
                assert_eq!(slice.source_association, Association::Point);
                assert_eq!(slice.source_dtype, VtkDtype::Float64);
                assert_eq!(slice.points.len(), 4);
                assert!((slice.area - 1.0).abs() <= 1e-12);
                assert_eq!(slice.value_range(), Some((120.0, 150.0)));
                assert_eq!(slice.area_weighted_mean(), Some(135.0));
            }
            other => panic!("expected Slice output, got {other:?}"),
        }

        // Contour output at p = 135.0: 4 vertices, area sqrt(21)/4, centroid (0.5, 0.5, 0.5).
        match outputs.get(&NodeId(3)).unwrap() {
            ExecutionOutput::Contour(contour) => {
                assert_eq!(contour.field_name, "pressure");
                assert_eq!(contour.source_association, Association::Point);
                assert_eq!(contour.source_dtype, VtkDtype::Float64);
                assert_eq!(contour.points.len(), 4);
                assert!((contour.area - 21.0_f64.sqrt() / 4.0).abs() <= 1e-12);
                assert_eq!(contour.gradient, [10.0, 20.0, 40.0]);
                let centroid = contour.centroid().expect("contour should have centroid");
                assert!(
                    centroid
                        .iter()
                        .all(|coordinate| (*coordinate - 0.5).abs() <= 1e-12)
                );
            }
            other => panic!("expected Contour output, got {other:?}"),
        }

        // Threshold output on cell pressure [135.0, 135.0]: selects cell 0 with value 135.0.
        match outputs.get(&NodeId(19)).unwrap() {
            ExecutionOutput::Threshold(threshold) => {
                assert_eq!(threshold.field_name, "pressure");
                assert_eq!(threshold.association, Association::Cell);
                assert_eq!(threshold.source_dtype, VtkDtype::Float64);
                assert_eq!(threshold.selected_cell_indices, vec![0]);
                assert_eq!(threshold.selected_values, vec![135.0]);
                assert_eq!(threshold.skipped_non_finite, 0);
            }
            other => panic!("expected Threshold output, got {other:?}"),
        }

        // Probe output at (0.5, 0.5, 0.5): point pressure 135.0 and cell pressure 135.0.
        match outputs.get(&NodeId(5)).unwrap() {
            ExecutionOutput::Probe(probe) => {
                assert_eq!(probe.cell_index, 0);
                assert_eq!(probe.parametric_coords, [0.5, 0.5, 0.5]);
                assert_eq!(probe.interpolated_point_scalar("pressure"), Some(135.0));
                assert_eq!(probe.cell_scalar("pressure"), Some(135.0));
            }
            other => panic!("expected Probe output, got {other:?}"),
        }
    }

    #[test]
    fn rejects_source_generation_mismatch_and_invalid_source_counts() {
        let dataset = f_cube(4);
        let graph = non_topological_f_cube_graph(2, 5);

        assert_eq!(
            execute_graph(
                &graph,
                Arc::clone(&dataset),
                2,
                &CancellationToken::default()
            ),
            Err(ExecutionError::SourceGenerationMismatch {
                node: NodeId(99),
                expected_generation: 5,
                dataset_generation: 4,
            })
        );

        let empty_graph = GraphRevision::build(2, vec![]).unwrap();
        assert_eq!(
            execute_graph(
                &empty_graph,
                Arc::clone(&dataset),
                2,
                &CancellationToken::default()
            ),
            Err(ExecutionError::InvalidSourceCount { actual: 0 })
        );

        let two_sources = GraphRevision::build(
            2,
            vec![
                Node {
                    id: NodeId(1),
                    operation: Operation::Source { generation: 4 },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(2),
                    operation: Operation::Source { generation: 4 },
                    inputs: vec![],
                },
            ],
        )
        .unwrap();
        assert_eq!(
            execute_graph(&two_sources, dataset, 2, &CancellationToken::default()),
            Err(ExecutionError::InvalidSourceCount { actual: 2 })
        );
    }

    #[test]
    fn cancellation_stops_before_next_node_and_before_return_with_no_outputs() {
        let dataset = f_cube(4);

        // Pre-cancelled execution stops before running even a failing operator.
        let failing_graph = GraphRevision::build(
            1,
            vec![
                Node {
                    id: NodeId(10),
                    operation: Operation::Source { generation: 4 },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(1),
                    operation: Operation::Probe {
                        point: [9.0, 9.0, 9.0],
                    },
                    inputs: vec![NodeId(10)],
                },
            ],
        )
        .unwrap();
        let pre_cancelled = CancellationToken::default();
        pre_cancelled.cancel();
        assert_eq!(
            execute_graph(&failing_graph, Arc::clone(&dataset), 1, &pre_cancelled),
            Err(ExecutionError::Cancelled)
        );

        // Mid-execution cancellation stops before the next node runs.
        let graph = non_topological_f_cube_graph(3, 4);
        let mid_token = CancellationToken::default();
        let mut executed = Vec::new();
        let mid_result =
            execute_graph_with_observer(&graph, Arc::clone(&dataset), 3, &mid_token, |node_id| {
                executed.push(node_id);
                if executed.len() == 2 {
                    mid_token.cancel();
                }
            });
        assert_eq!(mid_result, Err(ExecutionError::Cancelled));
        assert_eq!(executed, vec![NodeId(99), NodeId(3)]);

        // Post-last-node cancellation is caught by the final may_publish check before returning.
        let late_token = CancellationToken::default();
        let mut late_executed = Vec::new();
        let late_result = execute_graph_with_observer(&graph, dataset, 3, &late_token, |node_id| {
            late_executed.push(node_id);
            if late_executed.len() == 6 {
                late_token.cancel();
            }
        });
        assert_eq!(late_executed.len(), 6);
        assert_eq!(late_result, Err(ExecutionError::Cancelled));
    }

    #[test]
    fn rejects_stale_revision_before_executing_any_node() {
        let dataset = f_cube(4);
        let graph = non_topological_f_cube_graph(3, 4);
        let mut executed = Vec::new();

        let result = execute_graph_with_observer(
            &graph,
            dataset,
            4,
            &CancellationToken::default(),
            |node_id| executed.push(node_id),
        );

        assert_eq!(
            result,
            Err(ExecutionError::StaleRevision {
                graph_revision: 3,
                authoritative_revision: 4,
            })
        );
        assert!(executed.is_empty());
    }

    #[test]
    fn rejects_invalid_operator_input_edge_with_typed_error() {
        let dataset = f_cube(4);

        let chained_graph = GraphRevision::build(
            7,
            vec![
                Node {
                    id: NodeId(10),
                    operation: Operation::Surface,
                    inputs: vec![NodeId(20)],
                },
                Node {
                    id: NodeId(20),
                    operation: Operation::Probe {
                        point: [0.5, 0.5, 0.5],
                    },
                    inputs: vec![NodeId(30)],
                },
                Node {
                    id: NodeId(30),
                    operation: Operation::Source { generation: 4 },
                    inputs: vec![],
                },
            ],
        )
        .unwrap();

        let mut executed = Vec::new();
        let result = execute_graph_with_observer(
            &chained_graph,
            dataset,
            7,
            &CancellationToken::default(),
            |node_id| executed.push(node_id),
        );

        assert_eq!(
            result,
            Err(ExecutionError::UnsupportedPortConnection {
                node: NodeId(10),
                input: NodeId(20),
                expected: "dataset",
                actual: "probe",
            })
        );
        assert!(executed.is_empty());
    }

    #[test]
    fn propagates_operator_errors_with_failing_node_id() {
        let dataset = f_cube(4);
        let graph = GraphRevision::build(
            1,
            vec![
                Node {
                    id: NodeId(50),
                    operation: Operation::Source { generation: 4 },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(7),
                    operation: Operation::Probe {
                        point: [1.5, 0.5, 0.5],
                    },
                    inputs: vec![NodeId(50)],
                },
            ],
        )
        .unwrap();

        let err = execute_graph(&graph, dataset, 1, &CancellationToken::default()).unwrap_err();
        assert!(matches!(
            err,
            ExecutionError::Operator {
                node: NodeId(7),
                source: OperatorError::PointOutsideDomain { .. },
            }
        ));
    }

    #[test]
    fn rejects_slice_when_dataset_has_no_scalar_point_field() {
        let base = f_cube(4);
        let no_point_scalars =
            Arc::new(Dataset::new(4, base.points.to_vec(), base.cells.clone(), vec![]).unwrap());
        let graph = GraphRevision::build(
            1,
            vec![
                Node {
                    id: NodeId(20),
                    operation: Operation::Source { generation: 4 },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(10),
                    operation: Operation::Slice {
                        field: "pressure".into(),
                        normal: [0.0, 0.0, 1.0],
                        offset: 0.5,
                    },
                    inputs: vec![NodeId(20)],
                },
            ],
        )
        .unwrap();

        assert!(matches!(
            execute_graph(&graph, no_point_scalars, 1, &CancellationToken::default()),
            Err(ExecutionError::Operator {
                node: NodeId(10),
                source: OperatorError::MissingField { .. }
            })
        ));
    }
}
