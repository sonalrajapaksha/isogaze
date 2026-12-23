use isogaze_core::flow::{
    CellLocator, FlowFrame, Seeds, StopReason, TemporalFlow, TraceDirection, TraceOptions,
    streamlines,
};
use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};

const HEX: [[f64; 3]; 8] = [
    [0., 0., 0.],
    [1., 0., 0.],
    [1., 1., 0.],
    [0., 1., 0.],
    [0., 0., 1.],
    [1., 0., 1.],
    [1., 1., 1.],
    [0., 1., 1.],
];

fn velocity(association: Association, values: impl IntoIterator<Item = [f64; 3]>) -> Field {
    Field {
        name: "velocity_m_s".into(),
        association,
        components: 3,
        values: NumericBuffer::F64(values.into_iter().flatten().collect()),
    }
}

fn one_cell(points: Vec<[f64; 3]>, kind: u8, fields: Vec<Field>) -> Dataset {
    Dataset::new(
        1,
        points.clone(),
        CellBlock {
            types: vec![kind].into(),
            offsets: vec![points.len() as u64].into(),
            connectivity: (0..points.len() as u64).collect(),
        },
        fields,
    )
    .unwrap()
}

fn skew([x, y, z]: [f64; 3], size: f64) -> [f64; 3] {
    [
        size * (3.0 + 1.2 * x + 0.5 * y - 0.2 * z),
        size * (-1.0 + 0.2 * x + 0.9 * y + 0.35 * z),
        size * (2.0 + 0.3 * x - 0.2 * y + 0.6 * z),
    ]
}

#[test]
fn recovers_linear_point_fields_and_constant_cell_fields_in_skewed_cells() {
    let cases = [
        (10, vec![HEX[0], HEX[1], HEX[3], HEX[4]], [0.2, 0.3, 0.1]),
        (12, HEX.to_vec(), [0.2, 0.3, 0.4]),
        (
            13,
            vec![HEX[0], HEX[1], HEX[3], HEX[4], HEX[5], HEX[7]],
            [0.2, 0.3, 0.4],
        ),
        (
            14,
            vec![HEX[0], HEX[1], HEX[2], HEX[3], [0.5, 0.5, 1.0]],
            [0.2, 0.3, 0.1],
        ),
    ];
    for (kind, corners, point) in cases {
        for size in [1e-6, 1e3] {
            let points: Vec<_> = corners.iter().map(|&p| skew(p, size)).collect();
            let mesh = one_cell(
                points.clone(),
                kind,
                vec![
                    velocity(Association::Point, points),
                    velocity(Association::Cell, [[1., 2., 3.]]),
                ],
            );
            let locator = CellLocator::new(&mesh).unwrap();
            let expected = skew(point, size);
            let sample = locator.locate(expected).unwrap();
            for (axis, value) in expected.into_iter().enumerate() {
                assert!(
                    (sample.component(&mesh.fields[0], axis).unwrap() - value).abs() < 1e-10 * size
                );
                assert_eq!(
                    sample.component(&mesh.fields[1], axis),
                    Some(axis as f64 + 1.0)
                );
            }
            assert!(
                locator.locate(skew([1.1, 0.3, 0.1], size)).is_none(),
                "cell {kind}, size {size}"
            );
            if kind == 14 {
                let apex = skew([0.5, 0.5, 1.0], size);
                assert!(locator.locate(apex).is_some());
            }
        }
    }
}

#[test]
fn uniform_cell_velocity_traces_both_directions_to_exits() {
    let mesh = one_cell(
        HEX.to_vec(),
        12,
        vec![
            velocity(Association::Cell, [[1., 0., 0.]]),
            Field {
                name: "element_id".into(),
                association: Association::Cell,
                components: 1,
                values: NumericBuffer::U64(vec![u64::MAX].into()),
            },
        ],
    );
    let (output, report) = streamlines(
        &mesh,
        Association::Cell,
        "velocity_m_s",
        Seeds::Point([0.5, 0.3, 0.7]),
        TraceOptions::default(),
        || false,
    )
    .unwrap();
    let trace = &report[0];
    assert_eq!(trace.forward_stop, Some(StopReason::LeftMesh));
    assert_eq!(trace.backward_stop, Some(StopReason::LeftMesh));
    assert_eq!(&*output.cells.types, &[4]);
    assert_eq!(
        output
            .field(Association::Cell, "element_id")
            .unwrap()
            .values,
        NumericBuffer::U64(vec![u64::MAX].into()),
    );
    assert_eq!(
        output
            .field(Association::Cell, "velocity_m_s")
            .unwrap()
            .values
            .value_f64(0),
        Some(1.0)
    );
    assert!(trace.points.first().unwrap().position[0].abs() < 1e-9);
    assert!((trace.points.last().unwrap().position[0] - 1.).abs() < 1e-9);
    for point in &trace.points {
        assert!((point.position[0] - 0.5 - point.time).abs() < 1e-12);
        assert_eq!(&point.position[1..], &[0.3, 0.7]);
        assert_eq!(point.speed, 1.0);
    }
}

fn rotation_error(steps: usize) -> f64 {
    let points = HEX.map(|p| p.map(|x| 4.0 * x - 2.0));
    let mesh = one_cell(
        points.to_vec(),
        12,
        vec![velocity(
            Association::Point,
            points.map(|[x, y, _]| [-y, x, 0.]),
        )],
    );
    let time = std::f64::consts::TAU;
    let (_, traces) = streamlines(
        &mesh,
        Association::Point,
        "velocity_m_s",
        Seeds::Point([0.5, 0., 0.]),
        TraceOptions {
            direction: TraceDirection::Forward,
            max_time: time,
            max_step: time / steps as f64,
            tolerance: 1e-3,
            ..TraceOptions::default()
        },
        || false,
    )
    .unwrap();
    let last = traces[0].points.last().unwrap();
    assert_eq!(last.time, time);
    (last.position[0] - 0.5).hypot(last.position[1])
}

#[test]
fn rotation_closes_with_fifth_order_convergence() {
    let errors = [32, 64, 128].map(rotation_error);
    for pair in errors.windows(2) {
        let order = (pair[0] / pair[1]).log2();
        eprintln!("Rotation observed order {order:.3}, errors {pair:?}");
        assert!(
            (4.7..5.3).contains(&order),
            "order {order}, errors {errors:?}"
        );
    }
    assert!(errors[2] < 1e-8);
}

fn poiseuille_error(cells: usize) -> f64 {
    let points: Vec<_> = (0..cells)
        .flat_map(|i| HEX.map(|[x, y, z]| [x, (i as f64 + y) / cells as f64, z]))
        .collect();
    let mesh = Dataset::new(
        1,
        points.clone(),
        CellBlock {
            types: vec![12; cells].into(),
            offsets: (1..=cells as u64).map(|i| i * 8).collect(),
            connectivity: (0..points.len() as u64).collect(),
        },
        vec![velocity(
            Association::Point,
            points
                .iter()
                .map(|&[_, y, _]| [4.0 * y * (1.0 - y), 0., 0.]),
        )],
    )
    .unwrap();
    let y = 1. / 3.;
    let (_, traces) = streamlines(
        &mesh,
        Association::Point,
        "velocity_m_s",
        Seeds::Point([0.1, y, 0.5]),
        TraceOptions {
            direction: TraceDirection::Forward,
            max_time: 0.5,
            ..TraceOptions::default()
        },
        || false,
    )
    .unwrap();
    let last = traces[0].points.last().unwrap();
    assert_eq!(&last.position[1..], &[y, 0.5]);
    (last.position[0] - (0.1 + 0.5 * 4.0 * y * (1.0 - y))).abs()
}

#[test]
fn poiseuille_has_second_order_spatial_convergence() {
    let errors = [4, 8, 16].map(poiseuille_error);
    for pair in errors.windows(2) {
        let order = (pair[0] / pair[1]).log2();
        eprintln!("Poiseuille observed order {order:.3}, errors {pair:?}");
        assert!((order - 2.0).abs() < 1e-9, "{errors:?}");
    }
}

#[test]
fn transient_paths_and_streaks_use_physical_time() {
    let datasets = [0., 0.1, 0.4].map(|x| {
        one_cell(
            HEX.to_vec(),
            12,
            vec![velocity(Association::Cell, [[x, 0., 0.]])],
        )
    });
    let frames = [0., 0.5, 2.]
        .into_iter()
        .zip(&datasets)
        .map(|(time, dataset)| FlowFrame { time, dataset })
        .collect::<Vec<_>>();
    let flow = TemporalFlow::new(&frames, Association::Cell, "velocity_m_s", || false).unwrap();
    let seeds = Seeds::Point([0.2, 0.4, 0.3]);
    let lines = flow
        .streaklines(seeds, &[0., 0.5, 1.], 2., TraceOptions::default(), || false)
        .unwrap();
    for (point, time) in lines[0].iter().zip([0_f64, 0.5, 1.]) {
        let expected = 0.2 + 0.1 * (4.0 - time * time);
        assert!((point.unwrap()[0] - expected).abs() < 1e-10);
    }
    let backward = flow
        .positions_at(seeds, 2., 1.5, TraceOptions::default(), || false)
        .unwrap();
    assert!((backward[0].unwrap()[0] - 0.025).abs() < 1e-10);
}

#[test]
fn enforces_speed_length_and_step_limits() {
    for (speed, steps, length, expected) in [
        (0.0, 1024, 1.0, StopReason::TooSlow),
        (1.0, 1, 1.0, StopReason::TooManySteps),
        (1.0, 1024, 0.1, StopReason::TooLong),
    ] {
        let mesh = one_cell(
            HEX.to_vec(),
            12,
            vec![velocity(Association::Cell, [[speed, 0., 0.]])],
        );
        let (_, traces) = streamlines(
            &mesh,
            Association::Cell,
            "velocity_m_s",
            Seeds::Point([0.5, 0.4, 0.3]),
            TraceOptions {
                direction: TraceDirection::Forward,
                max_length: length,
                max_steps: steps,
                ..TraceOptions::default()
            },
            || false,
        )
        .unwrap();
        assert_eq!(traces[0].forward_stop, Some(expected));
        if expected == StopReason::TooLong {
            assert!((traces[0].points.last().unwrap().position[0] - 0.6).abs() < 1e-10);
        }
    }
}

#[test]
fn posts_demo_inlet_defaults() {
    let Some(path) = std::env::var_os("ISOGAZE_FLOW_DEMO") else {
        return;
    };
    let mesh = isogaze_core::vtk_xml::read_vtu_ascii(path, 1).unwrap();
    let (output, traces) = streamlines(
        &mesh,
        Association::Point,
        "velocity_m_s",
        Seeds::default(),
        TraceOptions::default(),
        || false,
    )
    .unwrap();
    eprintln!(
        "{} seeds, {} lines, {} points",
        traces.len(),
        output.cells.types.len(),
        output.points.len()
    );
    assert!(output.cells.types.len() >= 16 && output.points.len() >= 1000);
}

#[test]
fn graph_chains_streamlines_and_preserves_cell_fields() {
    use isogaze_core::{
        execution::{estimate_graph_peak_bytes, execute_graph_admitted},
        graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
        resources::{Budget, Resources},
    };
    use std::sync::Arc;
    let mesh = Arc::new(one_cell(
        HEX.to_vec(),
        12,
        vec![
            velocity(Association::Cell, [[1., 0., 0.]]),
            Field {
                name: "region".into(),
                association: Association::Cell,
                components: 1,
                values: NumericBuffer::U8(vec![7].into()),
            },
        ],
    ));
    let threshold = || Operation::Threshold {
        field: "region".into(),
        minimum: 7.0,
        maximum: 7.0,
    };
    let graph = GraphRevision::build(
        1,
        vec![
            Node {
                id: NodeId(1),
                operation: Operation::Source { generation: 1 },
                inputs: vec![],
            },
            Node {
                id: NodeId(2),
                operation: threshold(),
                inputs: vec![NodeId(1)],
            },
            Node {
                id: NodeId(3),
                operation: Operation::Streamlines {
                    field: "velocity_m_s".into(),
                    association: Association::Cell,
                    seeds: Seeds::Point([0.5; 3]),
                    options: TraceOptions::default(),
                },
                inputs: vec![NodeId(2)],
            },
            Node {
                id: NodeId(4),
                operation: threshold(),
                inputs: vec![NodeId(3)],
            },
        ],
    )
    .unwrap();
    let estimate = estimate_graph_peak_bytes(&graph, &mesh);
    let budget = Budget::new(Resources {
        memory: estimate,
        ..Default::default()
    });
    let output = execute_graph_admitted(
        &graph,
        mesh,
        1,
        &CancellationToken::default(),
        &budget,
        estimate,
    )
    .unwrap();
    assert_eq!(output.outputs[&NodeId(3)].kind(), "streamlines");
    let result = output.outputs[&NodeId(4)].dataset().unwrap();
    assert_eq!(&*result.cells.types, &[4]);
    assert_eq!(
        result
            .field(Association::Cell, "region")
            .unwrap()
            .values
            .value_f64(0),
        Some(7.0)
    );
    assert!(budget.used().memory > 0);
}

#[test]
fn temporal_geometry_returns_points_and_lines_at_requested_time() {
    use isogaze_core::flow::{Trace, TraceDisplay, TracePoint, trace_geometry_at};
    let trace = |start: f64, end: f64| Trace {
        seed: [0.0; 3],
        points: [start, end]
            .into_iter()
            .map(|time| TracePoint {
                position: [time - start, 0.0, 0.0],
                time,
                speed: 1.0,
            })
            .collect(),
        backward_stop: None,
        forward_stop: Some(StopReason::LeftMesh),
    };
    let releases = vec![
        vec![trace(0.0, 2.0)],
        vec![trace(0.5, 1.25)],
        vec![trace(1.0, 2.5)],
    ];
    let particles = trace_geometry_at(1, &releases, 1.5, TraceDisplay::Particles).unwrap();
    assert_eq!(&*particles.cells.types, &[1]);
    assert_eq!(&*particles.points, &[[1.5, 0.0, 0.0]]);
    let path = trace_geometry_at(1, &releases, 1.5, TraceDisplay::Pathlines).unwrap();
    assert_eq!(&*path.cells.types, &[4, 1]);
    assert_eq!(
        &*path.points,
        &[[0.0, 0.0, 0.0], [1.5, 0.0, 0.0], [1.5, 0.0, 0.0]]
    );
    let streak = trace_geometry_at(1, &releases, 1.5, TraceDisplay::Streaklines).unwrap();
    assert_eq!(&*streak.cells.types, &[1, 1]);
    assert_eq!(&*streak.points, &[[1.5, 0.0, 0.0], [0.5, 0.0, 0.0]]);
    let exited = trace_geometry_at(1, &releases, 2.25, TraceDisplay::Particles).unwrap();
    assert!(exited.points.is_empty());
}

#[test]
fn steady_particles_sample_signed_streamline_time() {
    use isogaze_core::flow::SteadyParticleTrack;
    let mesh = one_cell(
        HEX.to_vec(),
        12,
        vec![velocity(Association::Cell, [[1., 0., 0.]])],
    );
    let (lines, _) = streamlines(
        &mesh,
        Association::Cell,
        "velocity_m_s",
        Seeds::Point([0.5; 3]),
        TraceOptions::default(),
        || false,
    )
    .unwrap();
    let playback = SteadyParticleTrack::new(&lines).unwrap();
    let [first, last] = playback.interval();
    assert!(first < -0.49 && last > 0.49);
    for time in [-0.31, -0.11, 0.0, 0.15, 0.41] {
        let frame = playback.geometry_at(time).unwrap();
        assert_eq!(&*frame.cells.types, &[1]);
        assert!((frame.points[0][0] - (0.5 + time)).abs() < 1e-12);
    }
    assert!(playback.positions(last + 0.01).is_empty());
    assert!(playback.positions(f64::NAN).is_empty());
}

#[test]
fn inlet_seeds_use_labelled_faces_instead_of_velocity_axis() {
    use isogaze_core::flow::{inlet_label, inlet_point_mask};
    for side in [1e-6, 1e3] {
        let mesh = one_cell(
            HEX.map(|point| point.map(|v| v * side)).to_vec(),
            12,
            vec![
                velocity(Association::Cell, [[0.01, 1.0, 0.0]]),
                inlet_point_mask("feed_A", 8, &[0, 3, 4, 7]).unwrap(),
            ],
        );
        assert_eq!(inlet_label(&mesh), Some("feed_A"));
        let (_, traces) = streamlines(
            &mesh,
            Association::Cell,
            "velocity_m_s",
            Seeds::default(),
            TraceOptions::default(),
            || false,
        )
        .unwrap();
        assert_eq!(traces.len(), 1);
        let seed = traces[0].seed.map(|x| x / side);
        assert!((seed[0] - 0.0005).abs() < 1e-12);
        assert_eq!(&seed[1..], &[0.5, 0.5]);
    }
}
