use std::sync::Arc;

use isogaze_core::{
    execution::{ExecutionError, execute_graph},
    graph::{
        CancellationToken, CostClass, GraphError, GraphRevision, Node, NodeId, Operation,
        OutputPort, PipelineStage, PortType, Stage, StageInput, StageKind, StageOperation,
    },
    publication::{PublicationError, PublicationSink, execute_and_publish},
    synthetic::unit_cube_pressure,
};

fn output(stage: u64, port: usize) -> OutputPort {
    OutputPort {
        stage: NodeId(stage),
        port,
    }
}

fn input(stage: u64, port: usize, port_type: PortType) -> StageInput {
    StageInput {
        source: output(stage, port),
        port_type,
    }
}

fn pipeline(
    id: u64,
    kind: StageKind,
    inputs: Vec<StageInput>,
    outputs: Vec<PortType>,
    content_signature: u64,
) -> Stage {
    let declaration = PipelineStage {
        outputs,
        cost: CostClass::External,
        content_signature,
    };
    let operation = match kind {
        StageKind::Geometry => StageOperation::Geometry(declaration),
        StageKind::Mesh => StageOperation::Mesh(declaration),
        StageKind::Case => StageOperation::Case(declaration),
        StageKind::Solve => StageOperation::Solve(declaration),
        StageKind::Verify => StageOperation::Verify(declaration),
        StageKind::Analysis => unreachable!(),
    };
    Stage {
        id: NodeId(id),
        inputs,
        operation,
    }
}

fn stages(mesh_signature: u64) -> Vec<Stage> {
    use PortType::{Case, Dataset, Geometry, Mesh, Report, Solution};
    vec![
        pipeline(5, StageKind::Geometry, vec![], vec![Geometry, Dataset], 1),
        pipeline(
            4,
            StageKind::Mesh,
            vec![input(5, 0, Geometry)],
            vec![Mesh],
            mesh_signature,
        ),
        pipeline(3, StageKind::Case, vec![input(4, 0, Mesh)], vec![Case], 1),
        pipeline(
            2,
            StageKind::Solve,
            vec![input(3, 0, Case)],
            vec![Solution],
            1,
        ),
        pipeline(
            1,
            StageKind::Verify,
            vec![input(2, 0, Solution)],
            vec![Report],
            1,
        ),
        Stage {
            id: NodeId(6),
            inputs: vec![input(5, 1, Dataset)],
            operation: StageOperation::Analysis(Operation::Surface),
        },
    ]
}

#[test]
fn changing_mesh_parameters_reruns_mesh_and_descendants_only() {
    let previous = GraphRevision::build_stages(1, stages(1)).unwrap();
    let current = GraphRevision::build_stages(2, stages(2)).unwrap();
    let plan = current.plan(Some(&previous)).unwrap();

    assert_ne!(current.signature, previous.signature);
    assert_eq!(plan.rerun, [NodeId(4), NodeId(3), NodeId(2), NodeId(1)]);
    assert_eq!(plan.reuse, [output(5, 0), output(5, 1), output(6, 0)]);
}

#[test]
fn unchanged_content_reuses_every_output_across_revisions() {
    let previous = GraphRevision::build_stages(1, stages(1)).unwrap();
    let mut reordered = stages(1);
    reordered.reverse();
    let current = GraphRevision::build_stages(2, reordered).unwrap();
    let plan = current.plan(Some(&previous)).unwrap();

    assert_eq!(current.signature, previous.signature);
    assert!(plan.rerun.is_empty());
    assert_eq!(
        plan.reuse,
        [
            output(5, 0),
            output(5, 1),
            output(4, 0),
            output(3, 0),
            output(2, 0),
            output(1, 0),
            output(6, 0),
        ]
    );
    let initial = current.plan(None).unwrap();
    assert_eq!(initial.rerun, [5, 4, 3, 2, 1, 6].map(NodeId));
    assert!(initial.reuse.is_empty());
}

#[test]
fn cycles_and_incompatible_or_missing_output_ports_are_rejected_before_planning() {
    let mut cyclic = stages(1);
    cyclic[0].inputs.push(input(1, 0, PortType::Report));
    assert!(matches!(
        GraphRevision::build_stages(1, cyclic),
        Err(GraphError::Cycle(_))
    ));

    let mut mismatched = stages(1);
    mismatched[1].inputs[0].source.port = 1;
    assert!(matches!(
        GraphRevision::build_stages(1, mismatched),
        Err(GraphError::PortTypeMismatch {
            expected: PortType::Geometry,
            actual: PortType::Dataset,
            ..
        })
    ));

    let mut missing = stages(1);
    missing[1].inputs[0].source.port = 2;
    assert!(matches!(
        GraphRevision::build_stages(1, missing),
        Err(GraphError::MissingOutputPort { source_port, .. }) if source_port == output(5, 2)
    ));
}

#[test]
fn pipeline_kinds_are_plannable_but_return_typed_unsupported_errors() {
    let dataset = Arc::new(unit_cube_pressure(1).unwrap());
    for kind in [
        StageKind::Geometry,
        StageKind::Mesh,
        StageKind::Case,
        StageKind::Solve,
        StageKind::Verify,
    ] {
        let graph = GraphRevision::build_stages(
            1,
            vec![pipeline(1, kind, vec![], vec![PortType::Dataset], 1)],
        )
        .unwrap();
        assert_eq!(graph.plan(None).unwrap().rerun, [NodeId(1)]);
        assert_eq!(
            execute_graph(
                &graph,
                Arc::clone(&dataset),
                1,
                &CancellationToken::default()
            ),
            Err(ExecutionError::Unsupported {
                node: NodeId(1),
                kind
            })
        );
    }
}

#[test]
fn same_signature_reuse_plan_cannot_publish_under_a_superseded_ticket() {
    let dataset = Arc::new(unit_cube_pressure(1).unwrap());
    let nodes = vec![Node {
        id: NodeId(1),
        operation: Operation::Source { generation: 1 },
        inputs: vec![],
    }];
    let previous = GraphRevision::build(1, nodes.clone()).unwrap();
    let stale = GraphRevision::build(2, nodes.clone()).unwrap();
    let current = GraphRevision::build(3, nodes).unwrap();
    assert_eq!(stale.signature, current.signature);
    assert_eq!(stale.plan(Some(&previous)).unwrap().reuse, [output(1, 0)]);

    let sink = PublicationSink::new();
    let published = execute_and_publish(&sink, &previous, dataset).unwrap();
    let stale_ticket = sink.begin_graph_revision(&stale).unwrap();
    let current_ticket = sink.begin_graph_revision(&current).unwrap();
    assert_eq!(
        sink.publish_ticket(&stale_ticket, (*published.output).clone()),
        Err(PublicationError::StaleRevision {
            job_revision: 2,
            authoritative_revision: 3
        })
    );
    let current_outputs = sink
        .publish_ticket(&current_ticket, (*published.output).clone())
        .unwrap();
    assert_eq!(sink.snapshot().unwrap(), Some(current_outputs));
}

#[test]
fn planner_checks_legacy_edges_and_source_generation() {
    let source = |generation| Node {
        id: NodeId(1),
        operation: Operation::Source { generation },
        inputs: vec![],
    };
    let surface = Node {
        id: NodeId(2),
        operation: Operation::Surface,
        inputs: vec![NodeId(1)],
    };
    let probe = Node {
        id: NodeId(3),
        operation: Operation::Probe { point: [0.5; 3] },
        inputs: vec![NodeId(2)],
    };
    let after_probe = Node {
        id: NodeId(4),
        operation: Operation::Surface,
        inputs: vec![NodeId(3)],
    };
    let previous = GraphRevision::build(1, vec![source(1), surface.clone()]).unwrap();
    let current = GraphRevision::build(2, vec![source(2), surface.clone()]).unwrap();
    let invalid = GraphRevision::build(3, vec![source(2), surface, probe, after_probe]).unwrap();

    assert_eq!(
        current.plan(Some(&previous)).unwrap().rerun,
        [NodeId(1), NodeId(2)]
    );
    assert!(matches!(
        invalid.plan(Some(&current)),
        Err(GraphError::PortTypeMismatch {
            expected: PortType::Dataset,
            actual: PortType::Probe,
            ..
        })
    ));
}

#[test]
fn typed_analysis_stages_execute_with_the_legacy_signature_and_outputs() {
    let nodes = vec![
        Node {
            id: NodeId(4),
            operation: Operation::Source { generation: 1 },
            inputs: vec![],
        },
        Node {
            id: NodeId(2),
            operation: Operation::Surface,
            inputs: vec![NodeId(4)],
        },
    ];
    let legacy = GraphRevision::build(1, nodes.clone()).unwrap();
    let typed =
        GraphRevision::build_stages(1, nodes.into_iter().map(Stage::from).collect()).unwrap();
    assert_eq!(typed.signature, legacy.signature);
    assert_eq!(typed.nodes(), legacy.nodes());

    let dataset = Arc::new(unit_cube_pressure(1).unwrap());
    let outputs = execute_graph(&typed, dataset, 1, &CancellationToken::default()).unwrap();
    assert!(matches!(
        outputs.get(&NodeId(2)),
        Some(isogaze_core::execution::ExecutionOutput::Surface(surface)) if surface.total_area == 6.0
    ));
}

#[test]
fn cycle_error_names_a_cycle_member() {
    let stages = vec![
        Stage {
            id: NodeId(1),
            inputs: vec![],
            operation: StageOperation::Analysis(Operation::Source { generation: 1 }),
        },
        pipeline(
            2,
            StageKind::Mesh,
            vec![input(3, 0, PortType::Mesh)],
            vec![PortType::Mesh],
            1,
        ),
        pipeline(
            3,
            StageKind::Mesh,
            vec![input(4, 0, PortType::Mesh)],
            vec![PortType::Mesh],
            1,
        ),
        pipeline(
            4,
            StageKind::Mesh,
            vec![input(3, 0, PortType::Mesh)],
            vec![PortType::Mesh],
            1,
        ),
    ];
    let error = GraphRevision::build_stages(1, stages).unwrap_err();
    assert!(
        matches!(error, GraphError::Cycle(NodeId(3 | 4))),
        "{error:?}"
    );
}
