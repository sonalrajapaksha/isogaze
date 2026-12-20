//! Bounded Phase 02 DAG executor for validated [`GraphRevision`] snapshots.
//!
//! # Execution Contract
//! - Executes a validated [`GraphRevision`] in deterministic topological order without assuming
//!   that [`NodeId`] ordering matches dependency order.
//! - Requires exactly one [`Operation::Source`] node whose `generation` matches the supplied
//!   [`Dataset::source_generation`].
//! - Requires every non-source operator to consume the source node directly; other port shapes
//!   (for example, chaining a non-source operator onto a `Surface` or `Slice` output) are rejected
//!   with [`ExecutionError::UnsupportedPortConnection`] rather than executing against fabricated
//!   data.
//! - Applies each [`Operation`] to the corresponding analytic operator in [`crate::operators`].
//! - Checks [`may_publish`] against `authoritative_revision` and `cancellation` both before
//!   execution starts and immediately before returning outputs, and checks cancellation before
//!   every node. Stale or cancelled executions return no outputs.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use thiserror::Error;

use crate::{
    Dataset,
    graph::{CancellationToken, GraphError, GraphRevision, Node, NodeId, Operation, may_publish},
    operators::{
        CellThreshold, ContourResult, OperatorError, Plane, ProbeResult, SliceResult,
        SurfaceResult, contour_hex, extract_hex_surface, probe_hex, slice_hex, threshold_cells,
    },
    resources::{Budget, Lease, ResourceError, Resources},
};

/// Typed output produced by one executed node in a [`GraphRevision`].
#[derive(Debug, Clone, PartialEq)]
pub enum ExecutionOutput {
    Source(Arc<Dataset>),
    Surface(SurfaceResult),
    Slice(SliceResult),
    Contour(ContourResult),
    Threshold(CellThreshold),
    Probe(ProbeResult),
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
        }
    }
}

/// Typed errors returned by [`execute_graph`].
#[derive(Debug, Error, PartialEq)]
pub enum ExecutionError {
    #[error(transparent)]
    Graph(#[from] GraphError),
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

/// Graph execution outputs paired with the resource budget lease held until dropped.
#[derive(Debug)]
pub struct AdmittedExecution {
    pub outputs: BTreeMap<NodeId, ExecutionOutput>,
    _lease: Lease,
}

/// Conservative peak memory estimate in bytes for executing `graph` against `source`.
pub fn estimate_graph_peak_bytes(graph: &GraphRevision, source: &Dataset) -> u64 {
    let points_bytes = (source.points.len() as u64).saturating_mul(24);
    let cells_bytes = (source.cells.types.len() as u64)
        .saturating_add((source.cells.offsets.len() as u64).saturating_mul(8))
        .saturating_add((source.cells.connectivity.len() as u64).saturating_mul(8));
    let fields_bytes: u64 = source
        .fields
        .iter()
        .map(|f| (f.values.len() as u64).saturating_mul(8))
        .fold(0u64, u64::saturating_add);
    let source_bytes = points_bytes
        .saturating_add(cells_bytes)
        .saturating_add(fields_bytes)
        .max(4096);
    let operator_nodes = graph
        .nodes()
        .iter()
        .filter(|n| !matches!(n.operation, Operation::Source { .. }))
        .count() as u64;
    source_bytes.saturating_add(operator_nodes.saturating_mul(source_bytes / 2 + 4096))
}

/// Executes a validated [`GraphRevision`] under cooperative [`Budget`] admission.
/// Refuses before running any node if `peak_memory` cannot be reserved, and releases the lease
/// automatically on cancellation, error, or when [`AdmittedExecution`] is dropped.
pub fn execute_graph_admitted(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    budget: &Budget,
    peak_memory: u64,
) -> Result<AdmittedExecution, ExecutionError> {
    ensure_publishable(graph.revision, authoritative_revision, cancellation)?;
    let lease = budget.try_reserve(Resources {
        memory: peak_memory,
        disk: 0,
        ..Resources::default()
    })?;
    let outputs = execute_graph(graph, source, authoritative_revision, cancellation)?;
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

fn execute_graph_with_observer<F>(
    graph: &GraphRevision,
    source: Arc<Dataset>,
    authoritative_revision: u64,
    cancellation: &CancellationToken,
    mut on_node_executed: F,
) -> Result<BTreeMap<NodeId, ExecutionOutput>, ExecutionError>
where
    F: FnMut(NodeId),
{
    ensure_publishable(graph.revision, authoritative_revision, cancellation)?;

    let nodes = graph.nodes();
    let (id_to_index, order) = topological_order(nodes)?;
    validate_plan(nodes, &id_to_index, &order, &source)?;

    let mut outputs = BTreeMap::new();
    for &index in &order {
        if cancellation.is_cancelled() {
            return Err(ExecutionError::Cancelled);
        }
        let node = &nodes[index];
        let output = execute_node(node, &source, &outputs)?;
        outputs.insert(node.id, output);
        on_node_executed(node.id);
    }

    ensure_publishable(graph.revision, authoritative_revision, cancellation)?;
    Ok(outputs)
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

fn topological_order(
    nodes: &[Node],
) -> Result<(BTreeMap<NodeId, usize>, Vec<usize>), ExecutionError> {
    let mut id_to_index = BTreeMap::new();
    for (index, node) in nodes.iter().enumerate() {
        if id_to_index.insert(node.id, index).is_some() {
            return Err(ExecutionError::Graph(GraphError::DuplicateNode(node.id)));
        }
    }

    let mut in_degree = vec![0_usize; nodes.len()];
    let mut dependents = vec![Vec::new(); nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        in_degree[index] = node.inputs.len();
        for &input_id in &node.inputs {
            let Some(&upstream_index) = id_to_index.get(&input_id) else {
                return Err(ExecutionError::Graph(GraphError::MissingInput {
                    node: node.id,
                    input: input_id,
                }));
            };
            dependents[upstream_index].push(index);
        }
    }

    let mut ready = BTreeSet::new();
    for (index, &degree) in in_degree.iter().enumerate() {
        if degree == 0 {
            ready.insert((nodes[index].id, index));
        }
    }

    let mut order = Vec::with_capacity(nodes.len());
    while let Some((_, index)) = ready.pop_first() {
        order.push(index);
        for &dependent in &dependents[index] {
            in_degree[dependent] -= 1;
            if in_degree[dependent] == 0 {
                ready.insert((nodes[dependent].id, dependent));
            }
        }
    }

    if order.len() != nodes.len() {
        let cycle_node = in_degree
            .iter()
            .enumerate()
            .find_map(|(index, &degree)| (degree > 0).then_some(nodes[index].id))
            .unwrap_or(NodeId(0));
        return Err(ExecutionError::Graph(GraphError::Cycle(cycle_node)));
    }

    Ok((id_to_index, order))
}

fn validate_plan(
    nodes: &[Node],
    id_to_index: &BTreeMap<NodeId, usize>,
    order: &[usize],
    source: &Dataset,
) -> Result<(), ExecutionError> {
    let mut source_node: Option<(&Node, u64)> = None;
    let mut source_count = 0_usize;

    for node in nodes {
        if let Operation::Source { generation } = node.operation {
            source_count += 1;
            source_node = Some((node, generation));
        }
    }

    let (source_node, expected_generation) = match source_node {
        Some(found) if source_count == 1 => found,
        _ => {
            return Err(ExecutionError::InvalidSourceCount {
                actual: source_count,
            });
        }
    };
    if !source_node.inputs.is_empty() {
        return Err(ExecutionError::Graph(GraphError::InvalidInputCount {
            node: source_node.id,
            expected: 0,
            actual: source_node.inputs.len(),
        }));
    }
    if expected_generation != source.source_generation {
        return Err(ExecutionError::SourceGenerationMismatch {
            node: source_node.id,
            expected_generation,
            dataset_generation: source.source_generation,
        });
    }

    for &index in order {
        let node = &nodes[index];
        if matches!(node.operation, Operation::Source { .. }) {
            continue;
        }
        if node.inputs.len() != 1 {
            return Err(ExecutionError::Graph(GraphError::InvalidInputCount {
                node: node.id,
                expected: 1,
                actual: node.inputs.len(),
            }));
        }
        let input_id = node.inputs[0];
        let upstream_index =
            *id_to_index
                .get(&input_id)
                .ok_or(ExecutionError::Graph(GraphError::MissingInput {
                    node: node.id,
                    input: input_id,
                }))?;
        let upstream = &nodes[upstream_index];
        if !matches!(upstream.operation, Operation::Source { .. }) {
            return Err(ExecutionError::UnsupportedPortConnection {
                node: node.id,
                input: input_id,
                expected: "source",
                actual: operation_kind(&upstream.operation),
            });
        }
    }

    Ok(())
}

fn execute_node(
    node: &Node,
    source: &Arc<Dataset>,
    outputs: &BTreeMap<NodeId, ExecutionOutput>,
) -> Result<ExecutionOutput, ExecutionError> {
    match &node.operation {
        Operation::Source { generation } => {
            if *generation != source.source_generation {
                return Err(ExecutionError::SourceGenerationMismatch {
                    node: node.id,
                    expected_generation: *generation,
                    dataset_generation: source.source_generation,
                });
            }
            Ok(ExecutionOutput::Source(Arc::clone(source)))
        }
        Operation::Surface => {
            let dataset = require_source_input(node, outputs)?;
            let result =
                extract_hex_surface(dataset).map_err(|source| ExecutionError::Operator {
                    node: node.id,
                    source,
                })?;
            Ok(ExecutionOutput::Surface(result))
        }
        Operation::Slice {
            normal,
            offset,
            field,
        } => {
            let dataset = require_source_input(node, outputs)?;
            let result = slice_hex(
                dataset,
                Plane {
                    normal: *normal,
                    offset: *offset,
                },
                field,
            )
            .map_err(|source| ExecutionError::Operator {
                node: node.id,
                source,
            })?;
            Ok(ExecutionOutput::Slice(result))
        }
        Operation::Contour { field, value } => {
            let dataset = require_source_input(node, outputs)?;
            let result =
                contour_hex(dataset, field, *value).map_err(|source| ExecutionError::Operator {
                    node: node.id,
                    source,
                })?;
            Ok(ExecutionOutput::Contour(result))
        }
        Operation::Threshold {
            field,
            minimum,
            maximum,
        } => {
            let dataset = require_source_input(node, outputs)?;
            let result = threshold_cells(dataset, field, *minimum, *maximum).map_err(|source| {
                ExecutionError::Operator {
                    node: node.id,
                    source,
                }
            })?;
            Ok(ExecutionOutput::Threshold(result))
        }
        Operation::Probe { point } => {
            let dataset = require_source_input(node, outputs)?;
            let result = probe_hex(dataset, *point).map_err(|source| ExecutionError::Operator {
                node: node.id,
                source,
            })?;
            Ok(ExecutionOutput::Probe(result))
        }
    }
}

fn require_source_input<'a>(
    node: &Node,
    outputs: &'a BTreeMap<NodeId, ExecutionOutput>,
) -> Result<&'a Dataset, ExecutionError> {
    if node.inputs.len() != 1 {
        return Err(ExecutionError::Graph(GraphError::InvalidInputCount {
            node: node.id,
            expected: 1,
            actual: node.inputs.len(),
        }));
    }
    let input_id = node.inputs[0];
    let upstream =
        outputs
            .get(&input_id)
            .ok_or(ExecutionError::Graph(GraphError::MissingInput {
                node: node.id,
                input: input_id,
            }))?;
    match upstream {
        ExecutionOutput::Source(dataset) => Ok(dataset.as_ref()),
        other => Err(ExecutionError::UnsupportedPortConnection {
            node: node.id,
            input: input_id,
            expected: "source",
            actual: other.kind(),
        }),
    }
}

fn operation_kind(operation: &Operation) -> &'static str {
    match operation {
        Operation::Source { .. } => "source",
        Operation::Surface => "surface",
        Operation::Slice { .. } => "slice",
        Operation::Contour { .. } => "contour",
        Operation::Threshold { .. } => "threshold",
        Operation::Probe { .. } => "probe",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Association;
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

        // Deliberately reverse NodeIds on a 3-node chain: Source(30) -> Surface(20) -> Probe(10).
        let chained_graph = GraphRevision::build(
            7,
            vec![
                Node {
                    id: NodeId(10),
                    operation: Operation::Probe {
                        point: [0.5, 0.5, 0.5],
                    },
                    inputs: vec![NodeId(20)],
                },
                Node {
                    id: NodeId(20),
                    operation: Operation::Surface,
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
                expected: "source",
                actual: "surface",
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
