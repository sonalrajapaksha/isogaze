use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    execution::{ExecutionOutput, FilterResult, estimate_graph_peak_bytes, execute_graph},
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    operators::{
        Clip, ClipShape, ClipSide, Derivative, DerivativeKind, OperatorError, Plane, Warp, WarpBy,
        contour_with_dataset, convert, extract_surface, integrate, model_outline, probe, slice,
        threshold_with_dataset,
    },
    partition::surface_integral,
    shape::{Element, element},
};
use std::{collections::HashMap, f64::consts::PI, sync::Arc};

type Point = [f64; 3];

const SOLID: [u8; 5] = [24, 25, 26, 27, 29];
const SIZES: [f64; 3] = [1e-6, 1.0, 1e3];
const BEND: [f64; 2] = [0.2, 0.15];
const CUBE: [Point; 8] = [
    [0., 0., 0.],
    [1., 0., 0.],
    [1., 1., 0.],
    [0., 1., 0.],
    [0., 0., 1.],
    [1., 0., 1.],
    [1., 1., 1.],
    [0., 1., 1.],
];

fn pieces(kind: u8) -> &'static [&'static [usize]] {
    match kind {
        24 => &[
            &[0, 1, 2, 6],
            &[0, 2, 3, 6],
            &[0, 3, 7, 6],
            &[0, 7, 4, 6],
            &[0, 4, 5, 6],
            &[0, 5, 1, 6],
        ],
        26 => &[&[0, 1, 2, 4, 5, 6], &[0, 2, 3, 4, 6, 7]],
        27 => &[
            &[0, 1, 2, 3, 8],
            &[4, 7, 6, 5, 8],
            &[0, 4, 5, 1, 8],
            &[1, 5, 6, 2, 8],
            &[2, 6, 7, 3, 8],
            &[3, 7, 4, 0, 8],
        ],
        _ => &[&[0, 1, 2, 3, 4, 5, 6, 7]],
    }
}

fn mean(points: &[Point], of: &[usize]) -> Point {
    std::array::from_fn(|axis| {
        of.iter().map(|&node| points[node][axis]).sum::<f64>() / of.len() as f64
    })
}

fn all_nodes(element: &Element, corners: Vec<Point>) -> Vec<Point> {
    let mut nodes = corners;
    nodes.resize(element.nodes, [0.0; 3]);
    for edge in element.edges {
        nodes[edge.middle.unwrap()] = mean(&nodes, &edge.ends);
    }
    if element.nodes == 27 {
        for face in element.faces {
            nodes[face[8]] = mean(&nodes, &face[..4]);
        }
        nodes[26] = mean(&nodes, &[0, 1, 2, 3, 4, 5, 6, 7]);
    }
    nodes
}

fn grid(kind: u8, n: usize, place: impl Fn(Point) -> Point) -> Dataset {
    let shape = element(kind).unwrap();
    let mut known = HashMap::new();
    let mut points = Vec::new();
    let mut connectivity = Vec::new();
    let mut offsets = Vec::new();
    for cube in 0..n * n * n {
        let origin = [cube % n, cube / n % n, cube / n / n];
        for piece in pieces(kind) {
            let corners = piece
                .iter()
                .map(|&corner| {
                    let local = CUBE.get(corner).copied().unwrap_or([0.5; 3]);
                    std::array::from_fn(|axis| (origin[axis] as f64 + local[axis]) / n as f64)
                })
                .collect();
            for node in all_nodes(shape, corners) {
                let key = node.map(|part| (part * 4.0 * n as f64).round() as i64);
                let id = *known.entry(key).or_insert_with(|| {
                    points.push(place(node));
                    points.len() as u64 - 1
                });
                connectivity.push(id);
            }
            offsets.push(connectivity.len() as u64);
        }
    }
    Dataset::new(
        1,
        points,
        CellBlock {
            types: vec![kind; offsets.len()].into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        },
        Vec::new(),
    )
    .unwrap()
}

fn with_values(mesh: Dataset, name: &str, values: Vec<f64>, components: usize) -> Dataset {
    let mut fields = mesh.fields.to_vec();
    fields.push(Field {
        name: name.into(),
        association: Association::Point,
        components,
        values: NumericBuffer::F64(values.into()),
    });
    Dataset::new(1, mesh.points.to_vec(), mesh.cells.clone(), fields).unwrap()
}

fn with_field(mesh: Dataset, name: &str, value: impl Fn(Point) -> f64) -> Dataset {
    let values = mesh.points.iter().map(|&point| value(point)).collect();
    with_values(mesh, name, values, 1)
}

fn sheared(size: f64) -> impl Fn(Point) -> Point {
    move |[x, y, z]| {
        [
            size * (x + 0.18 * y + 0.07 * z),
            size * (y + 0.12 * z),
            size * z,
        ]
    }
}

fn bent(size: f64) -> impl Fn(Point) -> Point {
    let [a, b] = BEND;
    move |[x, y, z]| [size * (x + a * y * y), size * (y + b * z * z), size * z]
}

fn second_degree(size: f64) -> impl Fn(Point) -> f64 {
    move |point| {
        let [x, y, z] = point.map(|part| part / size);
        1.0 + x - 2.0 * y + z + x * x - 3.0 * x * y + y * z + 2.0 * z * z
    }
}

fn slope(size: f64, point: Point) -> Point {
    let [x, y, z] = point.map(|part| part / size);
    [
        1.0 + 2.0 * x - 3.0 * y,
        -2.0 - 3.0 * x + z,
        1.0 + y + 4.0 * z,
    ]
    .map(|part| part / size)
}

fn stop() -> CancellationToken {
    CancellationToken::default()
}

fn found(result: &FilterResult, name: &str) -> f64 {
    result
        .measures
        .iter()
        .find(|measure| measure.name == name)
        .unwrap_or_else(|| panic!("{name} in {result:?}"))
        .values[0]
}

fn near(actual: f64, expected: f64, tolerance: f64) {
    assert!(
        (actual - expected).abs() <= tolerance * expected.abs().max(1e-300),
        "{actual} instead of {expected}"
    );
}

#[test]
fn second_degree_fields_are_exact_in_straight_cells() {
    for kind in SOLID.into_iter().filter(|&kind| kind != 27) {
        for size in SIZES {
            let field = second_degree(size);
            let mesh = with_field(grid(kind, 2, sheared(size)), "f", &field);
            for local in [[0.21, 0.34, 0.55], [0.5, 0.5, 0.5], [0.93, 0.02, 0.71]] {
                let point = sheared(size)(local);
                let probed = probe(&mesh, point).unwrap();
                near(probed.fields[0].values[0], field(point), 1e-9);
            }
            let derivative = Derivative {
                field: "f".into(),
                association: Association::Point,
                quantity: DerivativeKind::Gradient,
            };
            let (_, output) = derivative.apply(&mesh, &stop()).unwrap();
            let gradient = output.field(Association::Point, "f_gradient").unwrap();
            for (index, &point) in mesh.points.iter().enumerate() {
                for (axis, expected) in slope(size, point).into_iter().enumerate() {
                    let actual = gradient.values.value_f64(3 * index + axis).unwrap();
                    assert!((actual - expected).abs() < 1e-9 / size, "{kind} {size}");
                }
            }
            let (result, _) = integrate(&mesh, &stop()).unwrap();
            near(found(&result, "volume"), size.powi(3), 1e-12);
            let n = 40;
            let at = |index: usize| (index as f64 + 0.5) / n as f64;
            let sums: f64 = (0..n * n * n)
                .map(|i| field(sheared(size)([at(i % n), at(i / n % n), at(i / n / n)])))
                .sum();
            let rough = sums / (n * n * n) as f64;
            near(found(&result, "average of point f"), rough, 1e-3);
        }
    }
}

#[test]
fn integrals_of_second_degree_fields_have_the_exact_value() {
    for kind in SOLID.into_iter().filter(|&kind| kind != 27) {
        for size in SIZES {
            let mesh = with_field(
                grid(kind, 1, |point| point.map(|part| part * size)),
                "f",
                second_degree(size),
            );
            let exact = 1.0 + 0.5 - 1.0 + 0.5 + 1.0 / 3.0 - 0.75 + 0.25 + 2.0 / 3.0;
            let (result, _) = integrate(&mesh, &stop()).unwrap();
            near(found(&result, "average of point f"), exact, 1e-13);
            let (_, cells) = convert(&mesh, Association::Cell, &stop()).unwrap();
            let (result, _) = integrate(&cells, &stop()).unwrap();
            near(found(&result, "average of cell f"), exact, 1e-12);
        }
    }
}

#[test]
fn curved_cells_have_their_known_volume_and_linear_fields_stay_exact() {
    let plane = |size: f64| move |[x, y, z]: Point| 3.0 + (2.0 * x - y + 0.5 * z) / size;
    for kind in SOLID {
        for size in SIZES {
            let mesh = with_field(grid(kind, 2, bent(size)), "f", plane(size));
            let (result, _) = integrate(&mesh, &stop()).unwrap();
            let exact = if kind == 27 { 1e-3 } else { 1e-12 };
            near(found(&result, "volume"), size.powi(3), exact);
            for local in [[0.21, 0.34, 0.55], [0.77, 0.12, 0.09], [0.4, 0.93, 0.71]] {
                let point = bent(size)(local);
                let probed = probe(&mesh, point).unwrap();
                near(probed.fields[0].values[0], plane(size)(point), 1e-9);
            }
            let derivative = Derivative {
                field: "f".into(),
                association: Association::Point,
                quantity: DerivativeKind::Gradient,
            };
            let (_, output) = derivative.apply(&mesh, &stop()).unwrap();
            let gradient = output.field(Association::Point, "f_gradient").unwrap();
            for tuple in 0..mesh.points.len() {
                for (axis, expected) in [2.0, -1.0, 0.5].into_iter().enumerate() {
                    let actual = gradient.values.value_f64(3 * tuple + axis).unwrap() * size;
                    assert!((actual - expected).abs() < 1e-8, "{kind} {size} {actual}");
                }
            }
        }
    }
}

#[test]
fn the_surface_keeps_curved_faces_that_point_outward() {
    for kind in SOLID {
        for size in SIZES {
            for side in [1.0, -1.0] {
                let mirrored = |[x, y, z]: Point| [side * size * x, size * y, size * z];
                let (result, output) = extract_surface(&grid(kind, 2, mirrored)).unwrap();
                near(result.total_area, 6.0 * size * size, 1e-12);
                let middle = mirrored([0.5; 3]);
                for face in &result.faces {
                    let outward: f64 = (0..3)
                        .map(|axis| {
                            face.outward_normal[axis] * (face.vertices[0][axis] - middle[axis])
                        })
                        .sum();
                    assert!(outward > 0.0, "{kind} {side}");
                }
                let expected: &[u8] = match kind {
                    24 => &[22],
                    26 => &[22, 23],
                    29 => &[28],
                    _ => &[23],
                };
                assert!(
                    output
                        .cells
                        .types
                        .iter()
                        .all(|face| expected.contains(face))
                );
                let (integral, _) = integrate(&output, &stop()).unwrap();
                near(found(&integral, "area"), 6.0 * size * size, 1e-12);
                assert!(
                    integral
                        .measures
                        .iter()
                        .all(|m| !m.name.contains("turn over")),
                    "{kind} {side}"
                );
            }
        }
        let [a, b] = BEND;
        let arc = |k: f64| {
            let root = (1.0 + 4.0 * k * k).sqrt();
            0.5 * root + (2.0 * k + root).ln() / (4.0 * k)
        };
        let (result, _) = extract_surface(&grid(kind, 4, bent(1.0))).unwrap();
        let n = 2000;
        let bent_sides: f64 = (0..n)
            .map(|step| (step as f64 + 0.5) / n as f64)
            .flat_map(|y| (0..40).map(move |k| (y, (k as f64 + 0.5) / 40.0)))
            .map(|(y, z)| {
                let along = [2.0 * a * y, 1.0, 0.0];
                let up = [0.0, 2.0 * b * z, 1.0];
                let normal = [
                    along[1] * up[2] - along[2] * up[1],
                    along[2] * up[0] - along[0] * up[2],
                    along[0] * up[1] - along[1] * up[0],
                ];
                normal.iter().map(|part| part * part).sum::<f64>().sqrt()
            })
            .sum::<f64>()
            / f64::from(40 * n);
        let exact = 2.0 + 2.0 * arc(b) + 2.0 * bent_sides;
        near(result.total_area, exact, 1e-4);
    }
}

#[test]
fn slices_and_clips_of_curved_cells_stay_inside_the_reported_error() {
    let [a, _] = BEND;
    for kind in SOLID {
        for size in SIZES {
            let field = |[x, y, z]: Point| (x + 2.0 * y - z) / size;
            let mesh = with_field(grid(kind, 2, bent(size)), "f", field);
            for (normal, offset) in [([0.0, 0.0, 1.0], 0.4), ([2.0, 0.0, 0.0], 1.0)] {
                let plane = Plane {
                    normal,
                    offset: offset * size,
                };
                let (result, output) = slice(&mesh, plane, "f").unwrap();
                near(result.area, size * size, 3e-3);
                let limit = result.approximation.unwrap();
                assert!(limit.parts_per_edge > 1);
                assert!(limit.largest_place_error < 0.03 * size, "{limit:?}");
                for (point, value) in result.points.iter().zip(&result.values) {
                    let reach = 6_f64.sqrt() * limit.largest_place_error / size;
                    let miss = (value - field(*point)).abs();
                    assert!(miss <= limit.largest_value_error.unwrap() + reach + 1e-9);
                }
                assert!(
                    result
                        .polygons
                        .iter()
                        .all(|p| p.cell_index < mesh.cells.types.len())
                );
                assert!(!output.cells.types.is_empty());
            }
            for (side, exact) in [
                (ClipSide::Inside, 0.5 - a / 3.0),
                (ClipSide::Outside, 0.5 + a / 3.0),
            ] {
                let clip = Clip {
                    shape: ClipShape::Plane {
                        normal: [1.0, 0.0, 0.0],
                        offset: 0.5 * size,
                    },
                    side,
                    whole_cells: false,
                };
                let (result, _) = clip.apply(&mesh, &stop()).unwrap();
                near(found(&result, "volume"), exact * size.powi(3), 5e-3);
                assert!(found(&result, "largest distance from the true shape") > 0.0);
                assert!(found(&result, "straight parts along each curved edge") > 1.0);
            }
        }
    }
}

#[test]
fn a_clip_with_a_ball_and_a_box_finds_their_volume() {
    for kind in SOLID {
        for size in SIZES {
            let mesh = grid(kind, 2, sheared(size));
            let middle = sheared(size)([0.5; 3]);
            let ball = Clip {
                shape: ClipShape::Sphere {
                    center: middle,
                    radius: 0.35 * size,
                },
                side: ClipSide::Inside,
                whole_cells: false,
            };
            let whole = 4.0 / 3.0 * PI * 0.35_f64.powi(3);
            let (inside, _) = ball.apply(&mesh, &stop()).unwrap();
            near(found(&inside, "volume"), whole * size.powi(3), 0.03);
            let outside = Clip {
                side: ClipSide::Outside,
                ..ball
            };
            let (outside, _) = outside.apply(&mesh, &stop()).unwrap();
            let sum = found(&inside, "volume") + found(&outside, "volume");
            near(sum, size.powi(3), 1e-9);
            let cube = Clip {
                shape: ClipShape::Box {
                    low: middle.map(|part| part - 0.2 * size),
                    high: middle.map(|part| part + 0.2 * size),
                },
                side: ClipSide::Inside,
                whole_cells: false,
            };
            let (inside, _) = cube.apply(&mesh, &stop()).unwrap();
            near(found(&inside, "volume"), (0.4 * size).powi(3), 1e-9);
        }
    }
}

#[test]
fn a_contour_of_a_second_degree_field_converges_to_the_sphere() {
    let exact = 4.0 * PI * 0.36 / 8.0;
    for kind in SOLID {
        for size in SIZES {
            let radius = |[x, y, z]: Point| (x * x + y * y + z * z) / (size * size);
            let mut errors = Vec::new();
            for n in [1, 2] {
                let mesh = with_field(grid(kind, n, |p| p.map(|x| x * size)), "f", radius);
                let (result, output) = contour_with_dataset(&mesh, "f", 0.36).unwrap();
                let limit = result.approximation.unwrap();
                let value = limit.largest_value_error.unwrap();
                errors.push((result.area / (size * size) - exact).abs() / exact);
                assert!(limit.largest_place_error < 1e-9 * size);
                if kind != 27 {
                    for &point in output.points.iter() {
                        assert!((radius(point) - 0.36).abs() <= value + 1e-9, "{kind}");
                    }
                }
            }
            assert!(
                errors[1] < if kind == 27 { 0.03 } else { 6e-3 },
                "{kind} {errors:?}"
            );
        }
    }
}

#[test]
fn a_peak_between_the_nodes_is_not_missed() {
    let mesh = grid(25, 1, |point| point);
    let values = (0..20).map(|node| f64::from(u8::from(node >= 8))).collect();
    let mesh = with_values(mesh, "f", values, 1);
    let middle = probe(&mesh, [0.5; 3]).unwrap().fields[0].values[0];
    assert!(middle > 1.5, "{middle}");
    let (result, _) = contour_with_dataset(&mesh, "f", 1.5).unwrap();
    assert!(result.area > 0.1);
}

#[test]
fn a_cell_that_is_turned_inside_out_is_refused() {
    for kind in SOLID {
        let mesh = with_field(grid(kind, 1, |point| point), "f", |[x, ..]| x);
        let shape = element(kind).unwrap();
        let edge = shape.edges[0];
        let [a, b, middle] = [edge.ends[0], edge.ends[1], edge.middle.unwrap()]
            .map(|node| mesh.cells.connectivity[node] as usize);
        let mut points = mesh.points.to_vec();
        points[middle] = std::array::from_fn(|axis| {
            points[a][axis] + 0.95 * (points[b][axis] - points[a][axis])
        });
        let broken = Dataset::new(1, points, mesh.cells.clone(), mesh.fields.to_vec()).unwrap();
        let refused = |error: OperatorError| {
            assert!(matches!(error, OperatorError::TurnedCell { .. }), "{error}");
            assert!(error.to_string().contains("inside out"));
        };
        let plane = Plane {
            normal: [1.0, 1.0, 1.0],
            offset: 0.9,
        };
        refused(integrate(&broken, &stop()).unwrap_err());
        refused(convert(&broken, Association::Cell, &stop()).unwrap_err());
        refused(extract_surface(&broken).unwrap_err());
        refused(slice(&broken, plane, "f").unwrap_err());
        refused(contour_with_dataset(&broken, "f", 0.45).unwrap_err());
        let clip = Clip {
            shape: ClipShape::Plane {
                normal: [1.0, 0.0, 0.0],
                offset: 0.5,
            },
            side: ClipSide::Inside,
            whole_cells: false,
        };
        refused(clip.apply(&broken, &stop()).unwrap_err());
        let derivative = Derivative {
            field: "f".into(),
            association: Association::Point,
            quantity: DerivativeKind::Gradient,
        };
        refused(derivative.apply(&broken, &stop()).unwrap_err());
    }
}

#[test]
fn filters_that_do_not_cut_keep_the_true_cells() {
    for kind in SOLID {
        let mesh = with_field(grid(kind, 2, bent(1.0)), "f", |[x, ..]| x);
        let (_, by_cell) = convert(&mesh, Association::Cell, &stop()).unwrap();
        let (_, kept) = threshold_with_dataset(&by_cell, "f", 0.0, 0.5).unwrap();
        assert!(!kept.cells.types.is_empty());
        assert!(kept.cells.types.iter().all(|&found| found == kind));
        for (shape, whole_cells) in [
            (
                ClipShape::Plane {
                    normal: [1.0, 0.0, 0.0],
                    offset: 0.5,
                },
                true,
            ),
            (
                ClipShape::Sphere {
                    center: [0.0; 3],
                    radius: 0.5,
                },
                true,
            ),
            (
                ClipShape::Sphere {
                    center: [0.0; 3],
                    radius: 9.0,
                },
                false,
            ),
        ] {
            let clip = Clip {
                shape,
                side: ClipSide::Inside,
                whole_cells,
            };
            let (_, kept) = clip.apply(&mesh, &stop()).unwrap();
            assert!(!kept.cells.types.is_empty());
            assert!(
                kept.cells.types.iter().all(|&found| found == kind),
                "{kind}"
            );
        }
    }
}

#[test]
fn warp_moves_the_middle_nodes() {
    let [a, b] = BEND;
    for kind in SOLID {
        let mesh = grid(kind, 2, |point| point);
        let shifts = mesh
            .points
            .iter()
            .flat_map(|&[_, y, z]| [a * y * y, b * z * z, 0.0])
            .collect();
        let mesh = with_values(mesh, "u", shifts, 3);
        let warp = Warp {
            by: WarpBy::Vector { field: "u".into() },
            scale: Some(1.0),
        };
        let (_, moved) = warp.apply(&mesh).unwrap();
        for (moved, &point) in moved.points.iter().zip(mesh.points.iter()) {
            assert_eq!(*moved, bent(1.0)(point));
        }
        let (result, _) = integrate(&moved, &stop()).unwrap();
        near(found(&result, "volume"), 1.0, 1e-3);
    }
}

#[test]
fn a_cell_that_only_touches_a_slice_with_its_bulge_is_cut() {
    let shape = element(24).unwrap();
    let corners = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
    let mut points = all_nodes(shape, corners);
    points[4][2] = -0.2;
    points[5][2] = -0.2;
    points[6][2] = -0.2;
    let cells = CellBlock {
        types: vec![24].into(),
        offsets: vec![10].into(),
        connectivity: (0..10).collect(),
    };
    let mesh = Dataset::new(1, points, cells, Vec::new()).unwrap();
    let plane = Plane {
        normal: [0.0, 0.0, 1.0],
        offset: -0.22,
    };
    let (result, _) = slice(&mesh, plane, "").unwrap();
    assert!(result.area > 0.01, "{}", result.area);
}

#[test]
fn curved_faces_and_edges_can_be_cut_too() {
    let mesh = with_field(grid(25, 2, bent(1.0)), "f", |[x, ..]| x);
    let (_, faces) = extract_surface(&mesh).unwrap();
    let plane = Plane {
        normal: [0.0, 0.0, 1.0],
        offset: 0.4,
    };
    let (result, lines) = slice(&faces, plane, "f").unwrap();
    assert!(result.approximation.is_some());
    let (length, _) = integrate(&lines, &stop()).unwrap();
    let k = BEND[0];
    let root = (1.0 + 4.0 * k * k).sqrt();
    let arc = 0.5 * root + (2.0 * k + root).ln() / (4.0 * k);
    near(found(&length, "length"), 2.0 + 2.0 * arc, 1e-3);
    assert!(matches!(
        slice(&lines, plane, "f"),
        Err(OperatorError::LiesInPlane)
    ));
    assert_eq!(model_outline(&grid(25, 1, |point| point), 30.0).len(), 24);
}

#[test]
fn the_surface_integral_of_a_part_counts_curved_faces() {
    for kind in SOLID {
        let mesh = with_field(grid(kind, 2, |point| point), "f", |[x, ..]| x * x);
        let (_, faces) = extract_surface(&mesh).unwrap();
        let found = surface_integral(&faces, Association::Point, "f").unwrap();
        near(found, 1.0 + 4.0 / 3.0, 1e-12);
    }
}

#[test]
fn a_graph_runs_on_curved_cells_within_its_memory_estimate() {
    for kind in SOLID {
        let mesh = with_field(grid(kind, 3, bent(1.0)), "f", |[x, y, _]| x * x + y);
        let source = NodeId(1);
        let filter = |id: u64, operation: Operation, input: NodeId| Node {
            id: NodeId(id),
            operation,
            inputs: vec![input],
        };
        let clip = Clip {
            shape: ClipShape::Plane {
                normal: [1.0, 0.0, 0.0],
                offset: 0.55,
            },
            side: ClipSide::Inside,
            whole_cells: false,
        };
        let slice = Operation::Slice {
            normal: [0.0, 1.0, 0.0],
            offset: 0.45,
            field: "f".into(),
        };
        let graph = GraphRevision::build(
            1,
            vec![
                Node {
                    id: source,
                    operation: Operation::Source { generation: 1 },
                    inputs: Vec::new(),
                },
                filter(2, Operation::Clip(clip), source),
                filter(3, slice, NodeId(2)),
                filter(4, Operation::Surface, NodeId(2)),
                filter(5, Operation::Integrate, NodeId(2)),
            ],
        )
        .unwrap();
        let estimate = estimate_graph_peak_bytes(&graph, &mesh);
        let outputs = execute_graph(&graph, Arc::new(mesh), 1, &stop()).unwrap();
        let used: usize = outputs
            .values()
            .filter_map(ExecutionOutput::dataset)
            .map(|dataset| {
                let values: usize = dataset.fields.iter().map(|field| field.values.len()).sum();
                24 * dataset.points.len() + 8 * (values + dataset.cells.connectivity.len())
            })
            .sum();
        println!("{kind} {} {used}", estimate / used as u64);
        assert!(estimate > used as u64, "{kind} {estimate} {used}");
        assert!(estimate < 400 * used as u64, "{kind} {estimate} {used}");
    }
}

#[test]
fn a_steep_field_or_a_large_mesh_gets_fewer_parts_instead_of_a_refusal() {
    let steep = |[x, y, z]: Point| (40.0 * x).sin() * (30.0 * y).cos() + z;
    let clip = |mesh: &Dataset| {
        let clip = Operation::Clip(Clip {
            shape: ClipShape::Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.45,
            },
            side: ClipSide::Inside,
            whole_cells: false,
        });
        let nodes = [Operation::Source { generation: 1 }, clip];
        let nodes = nodes.into_iter().zip(1..).map(|(operation, id)| Node {
            id: NodeId(id),
            operation,
            inputs: (1..id).map(NodeId).collect(),
        });
        estimate_graph_peak_bytes(&GraphRevision::build(1, nodes.collect()).unwrap(), mesh)
    };
    let mut mesh = with_field(grid(24, 6, bent(1.0)), "f", steep);
    for name in ["a", "b", "c", "d", "e", "g", "h", "i", "j", "k", "l", "m"] {
        mesh = with_field(mesh, name, steep);
    }
    let small = clip(&mesh);
    assert!(small < 700 << 20, "{small}");
    let large = with_field(grid(24, 24, bent(1.0)), "f", steep);
    let estimate = clip(&large);
    println!("{} cells {estimate}", large.cells.types.len());
    assert!(estimate < 1500 << 20, "{estimate}");
}

#[test]
fn a_cut_also_follows_the_fields_that_it_only_carries() {
    for size in SIZES {
        for kind in [24, 25, 26, 29] {
            let straight = |point: Point| point.map(|part| part * size);
            let height = |[_, _, z]: Point| z / size;
            let square = |[x, y, _]: Point| (x * x + y * y) / (size * size);
            let mesh = with_field(grid(kind, 2, straight), "height", height);
            let mesh = with_field(mesh, "square", square);
            let plane = Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.3 * size,
            };
            let cuts = [
                slice(&mesh, plane, "").unwrap().1,
                slice(&mesh, plane, "height").unwrap().1,
                contour_with_dataset(&mesh, "height", 0.3).unwrap().1,
            ];
            for cut in cuts {
                let found = cut.field(Association::Point, "square").unwrap();
                assert!(!cut.points.is_empty());
                for (index, &point) in cut.points.iter().enumerate() {
                    let error = found.values.value_f64(index).unwrap() - square(point);
                    assert!(error.abs() < 4e-3, "{kind} {size} {error}");
                }
            }
        }
    }
}

#[test]
fn a_clip_that_keeps_whole_cells_judges_the_true_shape_and_not_its_outer_limit() {
    const DIP: f64 = 0.05;
    for kind in SOLID {
        let shape = element(kind).unwrap();
        for size in SIZES {
            let mut points: Vec<Point> = (0..shape.nodes)
                .map(|node| shape.node_place(node))
                .collect();
            for edge in shape.edges {
                let [a, b] = edge.ends.map(|end| points[end][2]);
                if a == 0.0 && b == 0.0 {
                    points[edge.middle.unwrap()][2] -= DIP;
                }
            }
            for face in shape.faces.iter().filter(|face| face.len() == 9) {
                if face[..4].iter().all(|&node| points[node][2] == 0.0) {
                    points[face[8]][2] -= 2.0 * DIP;
                }
            }
            let heights: Vec<f64> = points.iter().map(|point| point[2]).collect();
            let limit = shape.range(&heights)[0];
            let lowest_node = heights.iter().copied().fold(f64::INFINITY, f64::min);
            let steps = (0..=40).map(|step| f64::from(step) / 40.0);
            let lowest = steps
                .clone()
                .flat_map(|x| steps.clone().map(move |y| [x, y, 0.0]))
                .filter(|[x, y, _]| ![24, 26].contains(&kind) || x + y <= 1.0)
                .map(|at| shape.position(&points, at)[2])
                .fold(f64::INFINITY, f64::min);
            assert!(limit < lowest - 1e-3, "{kind} {limit} {lowest}");
            let nodes = shape.nodes as u64;
            let mesh = Dataset::new(
                1,
                points
                    .iter()
                    .map(|point| point.map(|part| part * size))
                    .collect::<Vec<_>>(),
                CellBlock {
                    types: vec![kind].into(),
                    offsets: vec![nodes].into(),
                    connectivity: (0..nodes).collect(),
                },
                Vec::new(),
            )
            .unwrap();
            let kept = |sign: f64, height: f64, side: ClipSide| {
                let clip = Clip {
                    shape: ClipShape::Plane {
                        normal: [0.0, 0.0, 3.0 * sign],
                        offset: 3.0 * sign * height * size,
                    },
                    side,
                    whole_cells: true,
                };
                clip.apply(&mesh, &stop()).unwrap().1.cells.types.len()
            };
            let beyond = (limit + lowest) / 2.0;
            assert_eq!(kept(1.0, beyond, ClipSide::Inside), 0, "{kind} {size}");
            assert_eq!(kept(1.0, beyond, ClipSide::Outside), 1, "{kind} {size}");
            assert_eq!(kept(-1.0, beyond, ClipSide::Outside), 0, "{kind} {size}");
            assert_eq!(kept(-1.0, beyond, ClipSide::Inside), 1, "{kind} {size}");
            let dipped = if lowest < lowest_node - 1e-3 {
                (lowest + lowest_node) / 2.0
            } else {
                lowest_node + 1e-3
            };
            assert_eq!(kept(1.0, dipped, ClipSide::Inside), 1, "{kind} {size}");
            assert_eq!(kept(-1.0, dipped, ClipSide::Outside), 1, "{kind} {size}");
        }
    }
}
