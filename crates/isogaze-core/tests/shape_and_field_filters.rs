mod support;

use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    execution::{ExecutionOutput, FilterResult, estimate_graph_peak_bytes, execute_graph},
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    operators::{
        Calculator, Clip, ClipShape, ClipSide, Derivative, DerivativeKind, OperatorError, Plane,
        Warp, WarpBy, convert, extract_surface, integrate, slice,
    },
};
use std::sync::Arc;
use support::*;

type Output = (FilterResult, Dataset);

fn number(result: &FilterResult, name: &str) -> f64 {
    values(result, name)[0]
}

fn values<'a>(result: &'a FilterResult, name: &str) -> &'a [f64] {
    &result
        .measures
        .iter()
        .find(|measure| measure.name == name)
        .unwrap_or_else(|| panic!("no '{name}' in {result:?}"))
        .values
}

fn go() -> CancellationToken {
    CancellationToken::default()
}

fn clip(dataset: &Dataset, shape: ClipShape, side: ClipSide, whole_cells: bool) -> Output {
    Clip {
        shape,
        side,
        whole_cells,
    }
    .apply(dataset, &go())
    .unwrap()
}

fn volume(dataset: &Dataset) -> f64 {
    number(&integrate(dataset, &go()).unwrap().0, "volume")
}

fn assert_closed(piece: &Dataset, size: f64, what: &str) {
    let (_, surface) = extract_surface(piece).unwrap();
    let (result, _) = integrate(&surface, &go()).unwrap();
    let enclosed = number(&result, "flow of point place") * size / 3.0;
    assert_close(enclosed, volume(piece), what);
}

fn every_mesh(mut check: impl FnMut(u8, f64, bool, Dataset)) {
    for kind in KINDS {
        for size in SIZES {
            check(kind, size, false, grid(kind, 3, size, straight));
            check(kind, size, true, grid(kind, 3, size, skewed));
        }
    }
}

const SKEWED_VOLUME: f64 = 1.0 * (1.0 - 0.3 * 0.0) - 0.4 * (0.0 + 0.3 * 0.1) + 0.2 * 0.1;

#[test]
fn a_plane_gives_two_closed_solids_that_make_the_whole() {
    every_mesh(|kind, size, is_skewed, mesh| {
        let whole = if is_skewed { SKEWED_VOLUME } else { 1.0 } * size.powi(3);
        assert_close(volume(&mesh), whole, "whole volume");
        for (normal, at) in [
            ([0.0, 0.0, 2.0], 0.41),
            ([1.0, 2.0, -0.5], 0.8),
            ([1.0, 0.0, 0.0], 1.0 / 3.0),
        ] {
            let shape = ClipShape::Plane {
                normal,
                offset: at * size,
            };
            let what = format!("kind {kind} size {size} skewed {is_skewed} normal {normal:?}");
            let mut sum = 0.0;
            for side in [ClipSide::Inside, ClipSide::Outside] {
                let (result, piece) = clip(&mesh, shape, side, false);
                let part = volume(&piece);
                assert_close(number(&result, "volume"), part, &what);
                assert!(part > 0.0, "{what}");
                assert_closed(&piece, size, &what);
                assert_linear_fields(&piece, size);
                sum += part;
            }
            assert_close(sum, whole, &what);
        }
        if !is_skewed {
            let shape = ClipShape::Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.41 * size,
            };
            let (_, piece) = clip(&mesh, shape, ClipSide::Inside, false);
            assert_close(volume(&piece), 0.41 * whole, "straight cut");
            let (surface, _) = extract_surface(&piece).unwrap();
            assert_close(
                surface.total_area,
                (2.0 + 4.0 * 0.41) * size * size,
                "no inner faces",
            );
        }
    });
}

#[test]
fn a_box_is_exact_on_both_sides_and_leaves_no_inner_faces() {
    every_mesh(|kind, size, is_skewed, mesh| {
        let shape = ClipShape::Box {
            low: [0.2, 0.25, 0.3].map(|part| part * size),
            high: [0.7, 0.6, 0.8].map(|part| part * size),
        };
        let what = format!("kind {kind} size {size} skewed {is_skewed}");
        let (_, inside) = clip(&mesh, shape, ClipSide::Inside, false);
        let (_, outside) = clip(&mesh, shape, ClipSide::Outside, false);
        assert_close(volume(&inside) + volume(&outside), volume(&mesh), &what);
        assert_closed(&inside, size, &what);
        assert_closed(&outside, size, &what);
        assert_linear_fields(&outside, size);
        if !is_skewed {
            let hole = 2.0 * (0.5 * 0.35 + 0.35 * 0.5 + 0.5 * 0.5) * size * size;
            assert_close(volume(&inside), 0.5 * 0.35 * 0.5 * size.powi(3), &what);
            assert_close(extract_surface(&inside).unwrap().0.total_area, hole, &what);
            assert_close(
                extract_surface(&outside).unwrap().0.total_area,
                hole + 6.0 * size * size,
                &what,
            );
        }
    });
}

#[test]
fn a_sphere_gets_closer_with_the_square_of_the_cell_size() {
    let exact = 4.0 / 3.0 * std::f64::consts::PI * 0.35_f64.powi(3);
    for kind in KINDS {
        for size in SIZES {
            let shape = ClipShape::Sphere {
                center: [0.5 * size; 3],
                radius: 0.35 * size,
            };
            let error = |across: usize| {
                let mesh = grid(kind, across, size, straight);
                let (_, ball) = clip(&mesh, shape, ClipSide::Inside, false);
                let (_, rest) = clip(&mesh, shape, ClipSide::Outside, false);
                assert_close(volume(&ball) + volume(&rest), size.powi(3), "ball and rest");
                assert_closed(&ball, size, "ball");
                1.0 - volume(&ball) / size.powi(3) / exact
            };
            let (coarse, fine) = (error(6), error(12));
            let order = (coarse / fine).log2();
            assert!(fine > 0.0 && fine < 0.03, "kind {kind}: {fine}");
            assert!(order > 1.6, "kind {kind} size {size}: order {order}");
        }
    }
}

#[test]
fn whole_cells_keep_their_type_and_cover_the_clipped_part() {
    for kind in KINDS {
        let mesh = grid(kind, 3, 1.0, skewed);
        let shape = ClipShape::Plane {
            normal: [1.0, 0.3, 0.0],
            offset: 0.6,
        };
        let (_, cut) = clip(&mesh, shape, ClipSide::Inside, false);
        let (_, whole) = clip(&mesh, shape, ClipSide::Inside, true);
        assert!(whole.cells.types.iter().all(|found| *found == kind));
        assert!(volume(&whole) > volume(&cut) && volume(&whole) < volume(&mesh));
        let number = whole.field(Association::Cell, "number").unwrap();
        assert!(matches!(number.values, NumericBuffer::I32(_)));
    }
}

#[test]
fn surfaces_and_lines_are_clipped_and_an_empty_result_is_valid() {
    for size in SIZES {
        let mesh = grid(13, 3, size, straight);
        let (_, surface) = extract_surface(&mesh).unwrap();
        let shape = ClipShape::Plane {
            normal: [1.0, 0.0, 0.0],
            offset: 0.45 * size,
        };
        let (result, half) = clip(&surface, shape, ClipSide::Inside, false);
        assert_close(
            number(&result, "area"),
            (1.0 + 4.0 * 0.45) * size * size,
            "area",
        );
        assert_linear_fields(&half, size);
        let (_, section) = slice(
            &mesh,
            Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.5 * size,
            },
            "speed",
        )
        .unwrap();
        let (_, line) = slice(
            &section,
            Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.5 * size,
            },
            "speed",
        )
        .unwrap();
        let (result, piece) = clip(&line, shape, ClipSide::Outside, false);
        assert_close(number(&result, "length"), 0.55 * size, "length");
        assert_close(length(&piece), 0.55 * size, "length");
        let far = ClipShape::Sphere {
            center: [9.0 * size; 3],
            radius: size,
        };
        let (_, nothing) = clip(&mesh, far, ClipSide::Inside, false);
        assert!(nothing.cells.types.is_empty());
        assert_eq!(nothing.fields.len(), mesh.fields.len());
    }
}

fn add_field(
    mesh: &Dataset,
    name: &str,
    association: Association,
    components: usize,
    values: Vec<f64>,
) -> Dataset {
    let mut fields = mesh.fields.to_vec();
    fields.push(Field {
        name: name.into(),
        association,
        components,
        values: NumericBuffer::F64(values.into()),
    });
    Dataset::new(1, mesh.points.to_vec(), mesh.cells.clone(), fields).unwrap()
}

const FLOW: [[f64; 3]; 3] = [[2.0, -1.0, 0.5], [3.0, 1.5, -2.0], [0.25, 4.0, -0.5]];

fn flow([x, y, z]: [f64; 3]) -> [f64; 3] {
    FLOW.map(|[a, b, c]| 1.0 + a * x + b * y + c * z)
}

fn formula(mesh: &Dataset, name: &str, association: Association, text: &str) -> Dataset {
    Calculator {
        name: name.into(),
        association,
        formula: text.into(),
    }
    .apply(mesh, &go())
    .unwrap()
    .1
}

fn flow_field(mesh: &Dataset, association: Association) -> Dataset {
    formula(
        mesh,
        "U",
        association,
        "vec(1+2*x-y+0.5*z, 1+3*x+1.5*y-2*z, 1+0.25*x+4*y-0.5*z)",
    )
}

#[test]
fn derivatives_of_linear_fields_are_exact_on_points_and_cells() {
    let trace = FLOW[0][0] + FLOW[1][1] + FLOW[2][2];
    let curl = [
        FLOW[2][1] - FLOW[1][2],
        FLOW[0][2] - FLOW[2][0],
        FLOW[1][0] - FLOW[0][1],
    ];
    let q = -0.5
        * (0..9)
            .map(|part| FLOW[part / 3][part % 3] * FLOW[part % 3][part / 3])
            .sum::<f64>();
    every_mesh(|kind, size, is_skewed, mesh| {
        for association in [Association::Point, Association::Cell] {
            let mesh = flow_field(&mesh, association);
            for (quantity, expected) in [
                (DerivativeKind::Gradient, FLOW.concat()),
                (DerivativeKind::Divergence, vec![trace]),
                (DerivativeKind::Vorticity, curl.to_vec()),
                (DerivativeKind::QCriterion, vec![q]),
            ] {
                let derivative = Derivative {
                    field: "U".into(),
                    association,
                    quantity,
                };
                let (result, output) = derivative.apply(&mesh, &go()).unwrap();
                assert_eq!(number(&result, "values without a derivative"), 0.0);
                let field = output
                    .field(association, &derivative.output_name())
                    .unwrap();
                assert_eq!(field.components, expected.len());
                let precision = 1e-9 * (1.0 + 1.0 / size);
                for index in 0..field.values.len() {
                    let found = field.values.value_f64(index).unwrap();
                    let expected = expected[index % expected.len()];
                    assert!(
                        (found - expected).abs() < precision,
                        "kind {kind} size {size} skewed {is_skewed} {association:?} {quantity:?}: {found} is not {expected}"
                    );
                }
            }
        }
    });
}

#[test]
fn a_flat_mesh_gives_the_derivative_in_its_own_plane() {
    let mesh = grid(12, 4, 1.0, straight);
    let (_, sheet) = slice(
        &mesh,
        Plane {
            normal: [0.0, 0.0, 1.0],
            offset: 0.5,
        },
        "speed",
    )
    .unwrap();
    for association in [Association::Point, Association::Cell] {
        let sheet = flow_field(&sheet, association);
        let (result, output) = Derivative {
            field: "U".into(),
            association,
            quantity: DerivativeKind::Gradient,
        }
        .apply(&sheet, &go())
        .unwrap();
        assert!(
            result
                .measures
                .iter()
                .all(|measure| measure.values == [0.0])
        );
        let field = output.field(association, "U_gradient").unwrap();
        for index in 0..field.values.len() {
            let expected = if index % 3 == 2 {
                0.0
            } else {
                FLOW[index % 9 / 3][index % 3]
            };
            assert!((field.values.value_f64(index).unwrap() - expected).abs() < 1e-9);
        }
    }
}

#[test]
fn a_layer_of_one_cell_says_which_direction_it_cannot_see() {
    let mesh = grid(12, 1, 1.0, straight);
    let mesh = flow_field(&mesh, Association::Cell);
    let (result, _) = Derivative {
        field: "U".into(),
        association: Association::Cell,
        quantity: DerivativeKind::Gradient,
    }
    .apply(&mesh, &go())
    .unwrap();
    assert_eq!(number(&result, "values without a derivative"), 1.0);
}

#[test]
fn integrals_averages_and_flow_match_the_divergence_theorem() {
    every_mesh(|kind, size, is_skewed, mesh| {
        let mesh = flow_field(&mesh, Association::Point);
        let what = format!("kind {kind} size {size} skewed {is_skewed}");
        let (solid, _) = integrate(&mesh, &go()).unwrap();
        let (_, surface) = extract_surface(&mesh).unwrap();
        let (outside, _) = integrate(&surface, &go()).unwrap();
        let divergence = FLOW[0][0] + FLOW[1][1] + FLOW[2][2];
        let expected = divergence * volume(&mesh);
        let precision = 1e-9 * size * size * (1.0 + size);
        let found = number(&outside, "flow of point U");
        assert!(
            (found - expected).abs() <= precision,
            "{what}: {found} is not {expected}"
        );
        if !is_skewed {
            let middle = flow([0.5 * size; 3]);
            for (found, expected) in values(&solid, "average of point U").iter().zip(middle) {
                assert_close(*found, expected, &what);
            }
            assert_close(
                values(&solid, "integral of point U")[0],
                middle[0] * size.powi(3),
                &what,
            );
            let plane = Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.37 * size,
            };
            let (_, section) = slice(&mesh, plane, "speed").unwrap();
            let (through, _) = integrate(&section, &go()).unwrap();
            let speed = flow([0.5 * size, 0.5 * size, 0.37 * size])[2];
            assert_close(number(&through, "area"), size * size, &what);
            assert_close(
                number(&through, "flow of point U"),
                speed * size * size,
                &what,
            );
        }
    });
}

#[test]
fn faces_that_turn_over_give_no_flow() {
    let points = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let mesh = dataset(points, &[(5, vec![0, 1, 2]), (5, vec![0, 3, 2])], 1.0);
    let (result, _) = integrate(&mesh, &go()).unwrap();
    assert_eq!(number(&result, "edges where the faces turn over"), 1.0);
    assert!(
        result
            .measures
            .iter()
            .all(|measure| !measure.name.starts_with("flow"))
    );
}

#[test]
fn conversion_is_exact_for_linear_fields_in_cells_and_keeps_constants_on_points() {
    every_mesh(|kind, size, _, mesh| {
        let mesh = formula(
            &mesh,
            "both",
            Association::Point,
            &format!("2 + 3*x/{size} - z/{size}"),
        );
        let (_, cells) = convert(&mesh, Association::Cell, &go()).unwrap();
        let checked = formula(
            &cells,
            "error",
            Association::Cell,
            &format!("abs(both - (2 + 3*x/{size} - z/{size}))"),
        );
        let error = checked.field(Association::Cell, "error").unwrap();
        for index in 0..error.values.len() {
            assert!(
                error.values.value_f64(index).unwrap() < 1e-9,
                "kind {kind} size {size}"
            );
        }
        let mesh = formula(&mesh, "same", Association::Cell, "7");
        let (_, points) = convert(&mesh, Association::Point, &go()).unwrap();
        let same = points.field(Association::Point, "same").unwrap();
        assert!((0..same.values.len()).all(|index| same.values.value_f64(index) == Some(7.0)));
    });
}

#[test]
fn a_warp_moves_the_points_and_an_automatic_scale_is_reported() {
    every_mesh(|kind, size, is_skewed, mesh| {
        let stretched = Warp {
            by: WarpBy::Vector {
                field: "place".into(),
            },
            scale: Some(0.5 * size),
        };
        let (_, output) = stretched.apply(&mesh).unwrap();
        assert_close(
            volume(&output),
            1.5_f64.powi(3) * volume(&mesh),
            &format!("kind {kind} {is_skewed}"),
        );
        let automatic = Warp {
            scale: None,
            ..stretched
        };
        let (result, output) = automatic.apply(&mesh).unwrap();
        let bounds = mesh.bounds().unwrap();
        let diagonal = norm(bounds.map(|[low, high]| high - low));
        let furthest = mesh
            .points
            .iter()
            .zip(output.points.iter())
            .map(|(from, to)| norm(sub(*to, *from)))
            .fold(0.0, f64::max);
        assert_close(furthest, 0.1 * diagonal, "largest shift");
        assert!(number(&result, "scale factor") > 0.0);
        let lifted = Warp {
            by: WarpBy::Scalar {
                field: "speed".into(),
                direction: [0.0, 0.0, 5.0],
            },
            scale: Some(size),
        };
        let (_, output) = lifted.apply(&mesh).unwrap();
        for (from, to) in mesh.points.iter().zip(output.points.iter()) {
            let rise = size * linear(from.map(|part| part / size));
            assert!((to[2] - from[2] - rise).abs() < 1e-9 * size);
        }
    });
}

#[test]
fn wrong_input_is_refused_in_plain_words() {
    let mesh = grid(12, 1, 1.0, straight);
    let calculator = |text: &str| {
        Calculator {
            name: "f".into(),
            association: Association::Point,
            formula: text.into(),
        }
        .apply(&mesh, &go())
        .unwrap_err()
        .to_string()
    };
    assert_eq!(
        calculator("speed + T"),
        "the formula is not valid: there is no field or function named 'T' at character 9"
    );
    let scalar = Derivative {
        field: "speed".into(),
        association: Association::Point,
        quantity: DerivativeKind::Vorticity,
    };
    assert!(matches!(
        scalar.apply(&mesh, &go()),
        Err(OperatorError::WrongComponents { components: 1, .. })
    ));
    let stop = go();
    stop.cancel();
    assert_eq!(
        integrate(&mesh, &stop).unwrap_err(),
        OperatorError::Cancelled
    );
    let node = |operation| {
        GraphRevision::build(
            1,
            vec![
                Node {
                    id: NodeId(1),
                    operation: Operation::Source { generation: 1 },
                    inputs: vec![],
                },
                Node {
                    id: NodeId(2),
                    operation,
                    inputs: vec![NodeId(1)],
                },
            ],
        )
    };
    let error = node(Operation::Clip(Clip {
        shape: ClipShape::Sphere {
            center: [0.0; 3],
            radius: -1.0,
        },
        side: ClipSide::Inside,
        whole_cells: false,
    }))
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "filter #2 cannot run: the sphere needs a radius above zero"
    );
}

fn bytes(dataset: &Dataset) -> u64 {
    let CellBlock {
        types,
        offsets,
        connectivity,
    } = &dataset.cells;
    let fields: usize = dataset
        .fields
        .iter()
        .map(|field| field.values.len() * 8)
        .sum();
    (dataset.points.len() * 24 + types.len() + (offsets.len() + connectivity.len()) * 8 + fields)
        as u64
}

#[test]
fn every_new_filter_runs_in_a_chain_survives_json_and_stays_within_its_estimate() {
    let operations = [
        Operation::Clip(Clip {
            shape: ClipShape::Box {
                low: [0.1; 3],
                high: [0.8; 3],
            },
            side: ClipSide::Outside,
            whole_cells: false,
        }),
        Operation::Calculator(Calculator {
            name: "U".into(),
            association: Association::Point,
            formula: "speed * coords".into(),
        }),
        Operation::Derivative(Derivative {
            field: "U".into(),
            association: Association::Point,
            quantity: DerivativeKind::Gradient,
        }),
        Operation::Convert {
            to: Association::Cell,
        },
        Operation::Warp(Warp {
            by: WarpBy::Vector { field: "U".into() },
            scale: None,
        }),
        Operation::Integrate,
    ];
    for kind in KINDS {
        let mesh = Arc::new(grid(kind, 4, 1.0, skewed));
        let mut nodes = vec![Node {
            id: NodeId(1),
            operation: Operation::Source { generation: 1 },
            inputs: vec![],
        }];
        for (index, operation) in operations.iter().enumerate() {
            let text = serde_json::to_string(operation).unwrap();
            let read: Operation = serde_json::from_str(&text).unwrap();
            assert_eq!(&read, operation, "{text}");
            nodes.push(Node {
                id: NodeId(index as u64 + 2),
                operation: read,
                inputs: vec![NodeId(index as u64 + 1)],
            });
        }
        let graph = GraphRevision::build(1, nodes).unwrap();
        let outputs = execute_graph(&graph, Arc::clone(&mesh), 1, &go()).unwrap();
        let Some(ExecutionOutput::Filtered(last)) = outputs.get(&NodeId(7)) else {
            panic!("the chain did not finish");
        };
        assert!(number(last, "volume") > 0.0);
        let held: u64 = outputs
            .values()
            .filter_map(ExecutionOutput::dataset)
            .map(|dataset| bytes(dataset))
            .sum();
        let estimate = estimate_graph_peak_bytes(&graph, &mesh);
        assert!(estimate >= held, "kind {kind}: {estimate} is below {held}");
    }
}
