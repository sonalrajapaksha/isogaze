use std::sync::Arc;

use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    chart::{ChartField, ChartKind, build_chart},
    execution::{ExecutionOutput, execute_graph},
    flow::{
        FlowError, FlowFrame, Seeds, SteadyParticleTrack, TemporalFlow, TraceDirection,
        TraceOptions, inlet_point_mask, streamlines,
    },
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    operators::probe,
    shape::element,
};

fn fixture(kind: u8, size: f64, bend: f64, velocity_factor: f64) -> Dataset {
    let element = element(kind).unwrap();
    let places: Vec<_> = (0..element.nodes)
        .map(|node| element.node_place(node))
        .collect();
    let points = places
        .iter()
        .map(|&[x, y, z]| {
            let [x, y] = if kind == 27 {
                [x * (1.0 - z) + 0.5 * z, y * (1.0 - z) + 0.5 * z]
            } else {
                [x, y]
            };
            [size * x, size * y, size * (z + bend * z * z)]
        })
        .collect();
    let field = |name: &str, association, components, values: Vec<f64>| Field {
        name: name.into(),
        association,
        components,
        values: NumericBuffer::F64(values.into()),
    };
    let values = places.iter().map(|at| at[2].powi(2)).collect();
    let velocity = places
        .iter()
        .flat_map(|at| [size * velocity_factor * (1.0 + at[2].powi(2)), 0.0, 0.0])
        .collect();
    Dataset::new(
        1,
        points,
        CellBlock {
            connectivity: (0..element.nodes as u64).collect::<Vec<_>>().into(),
            offsets: vec![element.nodes as u64].into(),
            types: vec![kind].into(),
        },
        vec![
            field("quadratic", Association::Point, 1, values),
            field("velocity_m_s", Association::Point, 3, velocity),
            field("cell_value", Association::Cell, 1, vec![7.0]),
        ],
    )
    .unwrap()
}

fn close(got: f64, expected: f64, scale: f64) {
    assert!(
        (got - expected).abs() <= scale * 2e-8,
        "{got:e} differs from {expected:e} at scale {scale:e}"
    );
}

#[test]
fn profiles_and_probes_interpolate_all_nodes_of_quadratic_solids() {
    for kind in [24, 25, 26, 27, 29] {
        for size in [1e-6, 1.0, 1e3] {
            for bend in [0.0, 0.4] {
                let mesh = fixture(kind, size, bend, 1.0);
                let z = 0.25_f64;
                let point = [0.23, 0.26, z + bend * z * z].map(|x| x * size);
                let result = probe(&mesh, point).unwrap();
                close(result.parametric_coords[2], z, 1.0);
                for (name, expected) in [("quadratic", z * z), ("cell_value", 7.0)] {
                    close(
                        result
                            .fields
                            .iter()
                            .find(|f| f.name == name)
                            .unwrap()
                            .values[0],
                        expected,
                        1.0,
                    );
                }
                let chart = build_chart(
                    ChartKind::Line {
                        start: point,
                        end: [point[0], point[1], size * (0.4 + bend * 0.4 * 0.4)],
                        count: 7,
                    },
                    &mesh,
                    None,
                    None,
                    &[ChartField {
                        association: Association::Point,
                        name: "quadratic".into(),
                    }],
                    || false,
                )
                .unwrap();
                for sample in &chart.series[0].samples {
                    let height = sample.position.unwrap()[2] / size;
                    let local = 2.0 * height / (1.0 + (1.0 + 4.0 * bend * height).sqrt());
                    close(sample.y, local.powi(2), 1.0);
                }
            }
        }
    }
}

#[test]
fn streamlines_and_particles_match_exact_flow_in_quadratic_solids() {
    for kind in [24, 25, 26, 27, 29] {
        for size in [1e-6, 1.0, 1e3] {
            for bend in [0.0, 0.4] {
                let mesh = fixture(kind, size, bend, 1.0);
                let faster = fixture(kind, size, bend, 3.0);
                let z = 0.25_f64;
                let point = [0.23, 0.26, z + bend * z * z].map(|x| x * size);
                let velocity = size * (1.0 + z * z);
                let duration = 0.10;
                let options = TraceOptions {
                    direction: TraceDirection::Forward,
                    max_time: duration,
                    max_step: 0.02,
                    ..TraceOptions::default()
                };
                let seeds = Seeds::Point(point);
                let (geometry, traces) = streamlines(
                    &mesh,
                    Association::Point,
                    "velocity_m_s",
                    seeds,
                    options,
                    || false,
                )
                .unwrap();
                let track = SteadyParticleTrack::new(&geometry).unwrap();
                for (found, time, factor) in [
                    (traces[0].points.last().unwrap().position, duration, 1.0),
                    (track.positions(0.05)[0], 0.05, 1.0),
                    (
                        TemporalFlow::new(
                            &[
                                FlowFrame {
                                    time: 0.0,
                                    dataset: &mesh,
                                },
                                FlowFrame {
                                    time: duration,
                                    dataset: &faster,
                                },
                            ],
                            Association::Point,
                            "velocity_m_s",
                            || false,
                        )
                        .unwrap()
                        .positions_at(seeds, 0.0, duration, options, || false)
                        .unwrap()[0]
                            .unwrap(),
                        duration,
                        2.0,
                    ),
                ] {
                    close(found[0], point[0] + velocity * time * factor, size);
                    close(found[1], point[1], size);
                    close(found[2], point[2], size);
                }
            }
        }
    }
}

#[test]
fn graph_probes_and_traces_from_a_named_quadratic_inlet() {
    let mut mesh = fixture(25, 1.0, 0.4, 1.0);
    let element = element(25).unwrap();
    let inlet = (0..element.nodes)
        .filter(|&node| element.node_place(node)[0] == 0.0)
        .collect::<Vec<_>>();
    let mut fields = mesh.fields.to_vec();
    fields.push(inlet_point_mask("inflow", mesh.points.len(), &inlet).unwrap());
    mesh.fields = fields.into();
    let source = NodeId(1);
    let probe = NodeId(2);
    let flow = NodeId(3);
    let graph = GraphRevision::build(
        1,
        vec![
            Node {
                id: source,
                operation: Operation::Source {
                    generation: mesh.source_generation,
                },
                inputs: vec![],
            },
            Node {
                id: probe,
                operation: Operation::Probe {
                    point: [0.25, 0.25, 0.275],
                },
                inputs: vec![source],
            },
            Node {
                id: flow,
                operation: Operation::Streamlines {
                    field: "velocity_m_s".into(),
                    association: Association::Point,
                    seeds: Seeds::Inlet { samples: [1, 1] },
                    options: TraceOptions {
                        direction: TraceDirection::Forward,
                        max_time: 0.1,
                        max_step: 0.02,
                        ..TraceOptions::default()
                    },
                },
                inputs: vec![source],
            },
        ],
    )
    .unwrap();
    let outputs = execute_graph(&graph, Arc::new(mesh), 1, &CancellationToken::default()).unwrap();
    let ExecutionOutput::Probe(probed) = &outputs[&probe] else {
        panic!("expected the graph to return a probe");
    };
    close(
        probed
            .fields
            .iter()
            .find(|p| p.name == "quadratic")
            .unwrap()
            .values[0],
        0.0625,
        1.0,
    );
    let traced = outputs[&flow].dataset().unwrap();
    assert_eq!(traced.cells.types.as_ref(), [4]);
    close(traced.points[0][0], 0.0005, 1.0);
    let velocity = traced
        .field(Association::Point, "velocity_m_s")
        .unwrap()
        .values
        .value_f64(0)
        .unwrap();
    close(
        traced.points.last().unwrap()[0],
        traced.points[0][0] + 0.1 * velocity,
        1.0,
    );
}

#[test]
fn flow_and_profiles_refuse_a_turned_quadratic_solid() {
    let mut mesh = fixture(24, 1.0, 0.0, 1.0);
    let mut nodes = mesh.points.to_vec();
    let middle = element(24).unwrap().edges[0].middle.unwrap();
    nodes[middle][0] = 0.85;
    mesh.points = nodes.into();
    let seed = [0.23, 0.26, 0.25];
    let error = streamlines(
        &mesh,
        Association::Point,
        "velocity_m_s",
        Seeds::Point(seed),
        TraceOptions::default(),
        || false,
    )
    .unwrap_err();
    assert_eq!(
        error,
        isogaze_core::flow::FlowError::TurnedCell {
            cell_index: 0,
            cell_type: 24
        }
    );
    let error = build_chart(
        ChartKind::Line {
            start: seed,
            end: [0.3, 0.26, 0.25],
            count: 4,
        },
        &mesh,
        None,
        None,
        &[ChartField {
            association: Association::Point,
            name: "quadratic".into(),
        }],
        || false,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        isogaze_core::chart::ChartError::Flow(isogaze_core::flow::FlowError::TurnedCell {
            cell_index: 0,
            cell_type: 24
        })
    ));
}

#[test]
fn a_face_between_a_curved_and_a_straight_cell_is_not_an_inlet() {
    let shape = element(24).unwrap();
    for size in [1e-6, 1.0, 1e3] {
        let mut points: Vec<[f64; 3]> = (0..shape.nodes)
            .map(|node| shape.node_place(node))
            .collect();
        points.push([0.3, 0.3, -1.0]);
        let shared = shape
            .faces
            .iter()
            .find(|face| face.iter().all(|&node| points[node][2] == 0.0))
            .unwrap();
        let mut connectivity: Vec<u64> = (0..10).collect();
        connectivity.extend(shared[..3].iter().map(|&node| node as u64));
        connectivity.push(10);
        for masked in [&shared[..], &shared[..3]] {
            let velocity = Field {
                name: "velocity_m_s".into(),
                association: Association::Point,
                components: 3,
                values: NumericBuffer::F64([0.0, 0.0, size].repeat(points.len()).into()),
            };
            let mesh = Dataset::new(
                1,
                points
                    .iter()
                    .map(|point| point.map(|part| part * size))
                    .collect::<Vec<_>>(),
                CellBlock {
                    types: vec![24, 10].into(),
                    offsets: vec![10, 14].into(),
                    connectivity: connectivity.clone().into(),
                },
                vec![
                    velocity,
                    inlet_point_mask("in", points.len(), masked).unwrap(),
                ],
            )
            .unwrap();
            let traced = streamlines(
                &mesh,
                Association::Point,
                "velocity_m_s",
                Seeds::Inlet { samples: [2, 4] },
                TraceOptions::default(),
                || false,
            );
            assert!(
                matches!(traced, Err(FlowError::InvalidInletPatch(_))),
                "{size} {}",
                masked.len()
            );
        }
    }
}
