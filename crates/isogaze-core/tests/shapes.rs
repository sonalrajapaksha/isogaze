use isogaze_core::shape::{Element, element, is_quadratic};
use std::collections::HashMap;

const QUADRATIC: [u8; 9] = [21, 22, 23, 24, 25, 26, 27, 28, 29];
const SOLID: [u8; 5] = [24, 25, 26, 27, 29];
const ALL: [u8; 16] = [3, 5, 9, 10, 12, 13, 14, 21, 22, 23, 24, 25, 26, 27, 28, 29];

struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn corners(element: &Element) -> &'static [[f64; 3]] {
    match (element.dimension, element.corners) {
        (1, _) => &[[0., 0., 0.], [1., 0., 0.]],
        (2, 3) => &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
        (2, _) => &[[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]],
        (_, 4) => &[[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
        (_, 5) => &[
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0.5, 0.5, 1.],
        ],
        (_, 6) => &[
            [0., 0., 0.],
            [1., 0., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [0., 1., 1.],
        ],
        _ => &[
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ],
    }
}

fn mean(points: &[[f64; 3]], of: &[usize]) -> [f64; 3] {
    std::array::from_fn(|axis| {
        of.iter().map(|&node| points[node][axis]).sum::<f64>() / of.len() as f64
    })
}

fn nodes(element: &Element) -> Vec<[f64; 3]> {
    let mut nodes = corners(element).to_vec();
    nodes.resize(element.nodes, [0.0; 3]);
    for edge in element.edges {
        if let Some(middle) = edge.middle {
            nodes[middle] = mean(&nodes, &edge.ends);
        }
    }
    match element.nodes {
        9 => nodes[8] = mean(&nodes, &[0, 1, 2, 3]),
        27 => {
            for face in element.faces {
                nodes[face[8]] = mean(&nodes, &face[..4]);
            }
            nodes[26] = [0.5; 3];
        }
        _ => {}
    }
    nodes
}

fn curved(element: &Element, random: &mut Random, size: f64, bend: f64) -> Vec<[f64; 3]> {
    nodes(element)
        .into_iter()
        .map(|node| node.map(|part| size * (part + bend * (random.next() - 0.5))))
        .collect()
}

fn places(element: &'static Element, random: &mut Random) -> Vec<[f64; 3]> {
    let mut places = Vec::new();
    while places.len() < 60 {
        let mut at = [random.next(), random.next(), random.next()];
        for part in &mut at[element.dimension..] {
            *part = 0.0;
        }
        if element.contains(at) {
            places.push(at);
        }
    }
    places
}

#[test]
fn the_functions_match_vtk() {
    let inside = [0.3, 0.2, 0.4];
    for (kind, expected) in [
        (21, &[0.28, -0.12, 0.84][..]),
        (22, &[0.0, -0.12, -0.12, 0.6, 0.24, 0.4]),
        (
            23,
            &[0.0, -0.192, -0.12, -0.168, 0.672, 0.192, 0.168, 0.448],
        ),
        (
            24,
            &[
                -0.08, -0.12, -0.12, -0.08, 0.12, 0.24, 0.08, 0.16, 0.48, 0.32,
            ],
        ),
        (
            25,
            &[
                -0.2688, -0.2304, -0.1008, -0.168, -0.2688, -0.192, -0.0768, -0.1344, 0.4032,
                0.1152, 0.1008, 0.2688, 0.2688, 0.0768, 0.0672, 0.1792, 0.5376, 0.2304, 0.0576,
                0.1344,
            ],
        ),
        (
            26,
            &[
                -0.24, -0.216, -0.168, -0.24, -0.192, -0.144, 0.36, 0.144, 0.24, 0.24, 0.096, 0.16,
                0.48, 0.288, 0.192,
            ],
        ),
        (
            27,
            &[
                -0.198912, -0.191232, -0.122112, -0.158592, -0.08, 0.306432, 0.133632, 0.124992,
                0.225792, 0.5376, 0.2304, 0.0576, 0.1344,
            ],
        ),
        (
            28,
            &[
                0.1344, -0.0576, 0.0144, -0.0336, 0.4032, -0.0768, -0.1008, 0.1792, 0.5376,
            ],
        ),
        (
            29,
            &[
                0.016128, -0.006912, 0.001728, -0.004032, -0.010752, 0.004608, -0.001152, 0.002688,
                0.048384, -0.009216, -0.012096, 0.021504, -0.032256, 0.006144, 0.008064, -0.014336,
                0.129024, -0.055296, 0.013824, -0.032256, 0.172032, -0.073728, 0.387072, -0.096768,
                0.064512, -0.043008, 0.516096,
            ],
        ),
    ] {
        let element = element(kind).unwrap();
        assert_eq!(element.nodes, expected.len());
        let found = element.functions(inside).weights;
        for (node, (found, expected)) in found.iter().zip(expected).enumerate() {
            assert!((found - expected).abs() < 1e-12, "{kind} {node}: {found}");
        }
    }
}

#[test]
fn functions_add_up_to_one_and_belong_to_their_node() {
    let mut random = Random(7);
    for kind in ALL {
        let element = element(kind).unwrap();
        assert_eq!(element.is_quadratic(), is_quadratic(kind));
        for at in places(element, &mut random) {
            let functions = element.functions(at);
            assert!((functions.weights.iter().sum::<f64>() - 1.0).abs() < 1e-14);
            assert!(functions.weights[element.nodes..].iter().all(|w| *w == 0.0));
            for axis in 0..3 {
                let sum: f64 = functions.slopes.iter().map(|slope| slope[axis]).sum();
                assert!(sum.abs() < 1e-13, "{kind}");
            }
        }
        for (node, mut at) in nodes(element).into_iter().enumerate() {
            if element.corners == 5 {
                let width = 1.0 - at[2];
                for part in &mut at[..2] {
                    *part = if width > 0.0 {
                        (*part - 0.5 * (1.0 - width)) / width
                    } else {
                        0.5
                    };
                }
            }
            for (other, weight) in element.functions(at).weights.iter().enumerate() {
                let expected = f64::from(u8::from(other == node));
                assert!((weight - expected).abs() < 1e-15, "{kind} {node} {other}");
            }
        }
    }
}

#[test]
fn slopes_agree_with_differences() {
    let mut random = Random(11);
    let step = 1e-5;
    for kind in ALL {
        let element = element(kind).unwrap();
        for at in places(element, &mut random) {
            let slopes = element.functions(at).slopes;
            for axis in 0..element.dimension {
                let shifted = |by: f64| {
                    let mut place = at;
                    place[axis] += by;
                    element.functions(place).weights
                };
                let (after, before) = (shifted(step), shifted(-step));
                for node in 0..element.nodes {
                    let expected = (after[node] - before[node]) / (2.0 * step);
                    assert!(
                        (slopes[node][axis] - expected).abs() < 1e-8,
                        "{kind} {node} {axis}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_field_of_second_degree_is_exact_in_straight_cells() {
    let field =
        |[x, y, z]: [f64; 3]| 1.0 + x - 2.0 * y + z + x * x - 3.0 * x * y + y * z + 2.0 * z * z;
    let mut random = Random(13);
    for kind in QUADRATIC {
        let element = element(kind).unwrap();
        let nodes = nodes(element);
        for mut at in places(element, &mut random) {
            if kind == 27 {
                at[1] = 0.0;
            }
            let functions = element.functions(at);
            let found: f64 = nodes
                .iter()
                .zip(functions.weights)
                .map(|(&node, weight)| weight * field(node))
                .sum();
            let expected = field(element.position(&nodes, at));
            assert!(
                (found - expected).abs() < 1e-13,
                "{kind} {found} {expected}"
            );
        }
    }
}

#[test]
fn a_quadratic_pyramid_is_exact_for_height_and_not_across_its_inside() {
    let element = element(27).unwrap();
    let nodes = nodes(element);
    let mut random = Random(5);
    let value = |at: [f64; 3], field: fn([f64; 3]) -> f64| -> f64 {
        let weights = element.functions(at).weights;
        nodes.iter().zip(weights).map(|(&n, w)| w * field(n)).sum()
    };
    for at in places(element, &mut random) {
        let [x, y, z] = element.position(&nodes, at);
        assert!((value(at, |[x, y, z]| x - y + z * z) - (x - y + z * z)).abs() < 1e-13);
    }
    let at = [0.5, 0.5, 0.5];
    assert!((value(at, |[x, _, _]| x * x) - 0.25).abs() > 1e-3);
}

#[test]
fn local_coordinates_are_found_again_in_curved_cells() {
    let mut random = Random(17);
    for kind in SOLID.into_iter().chain([10, 12, 13, 14]) {
        let element = element(kind).unwrap();
        for size in [1e-6, 1.0, 1e3] {
            for bend in [0.0, 0.12] {
                for _ in 0..5 {
                    let nodes = curved(element, &mut random, size, bend);
                    for expected in places(element, &mut random) {
                        let point = element.position(&nodes, expected);
                        let at = element
                            .locate(&nodes, point)
                            .unwrap_or_else(|| panic!("{kind} {size} {bend} {expected:?}"));
                        let found = element.position(&nodes, at);
                        for axis in 0..3 {
                            assert!((found[axis] - point[axis]).abs() < 1e-9 * size);
                        }
                    }
                    let far = nodes[0].map(|part| part - 3.0 * size);
                    assert_eq!(element.locate(&nodes, far), None);
                }
            }
        }
    }
}

#[test]
fn a_point_in_the_bulge_of_a_face_is_inside() {
    let element = element(24).unwrap();
    let mut nodes = nodes(element);
    nodes[5] = [0.6, 0.6, 0.0];
    let point = [0.58, 0.58, 0.01];
    let at = element.locate(&nodes, point).unwrap();
    let found = element.position(&nodes, at);
    assert!((0..3).all(|axis| (found[axis] - point[axis]).abs() < 1e-10));
    nodes[5] = [0.4, 0.4, 0.0];
    assert_eq!(element.locate(&nodes, [0.45, 0.45, 0.001]), None);
}

fn volume(points: &[[f64; 3]]) -> f64 {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let six = |a: usize, b: usize, c: usize, d: usize| {
        let [u, v, w] = [b, c, d].map(|node| sub(points[node], points[a]));
        (u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
            + u[2] * (v[0] * w[1] - v[1] * w[0]))
            / 6.0
    };
    match points.len() {
        4 => six(0, 1, 2, 3),
        5 => six(0, 1, 2, 4) + six(0, 2, 3, 4),
        6 => six(0, 2, 1, 3) + six(1, 3, 5, 4) + six(1, 2, 5, 3),
        _ => {
            six(0, 1, 3, 4) + six(1, 2, 3, 6) + six(1, 6, 3, 4) + six(1, 5, 6, 4) + six(3, 6, 7, 4)
        }
    }
}

fn under(points: &[[f64; 3]], face: &[usize]) -> f64 {
    let middle = mean(points, face);
    (0..face.len())
        .map(|index| {
            let [a, b] = [face[index], face[(index + 1) % face.len()]].map(|node| points[node]);
            volume(&[[0.0; 3], a, b, middle])
        })
        .sum()
}

#[test]
fn pieces_fill_the_cell_and_share_whole_faces() {
    for kind in ALL {
        let element = element(kind).unwrap();
        let nodes = nodes(element);
        for level in 0..=3 {
            let split = element.split(level);
            let points: Vec<_> = split
                .places
                .iter()
                .map(|place| element.position(&nodes, place.at))
                .collect();
            for place in &split.places {
                let sum: f64 = place.weights.iter().map(|(_, weight)| weight).sum();
                assert!((sum - 1.0).abs() < 1e-14);
                let whole = element.position(&nodes, place.at);
                for axis in 0..3 {
                    let part: f64 = place
                        .weights
                        .iter()
                        .map(|&(node, weight)| weight * nodes[node][axis])
                        .sum();
                    assert!((part - whole[axis]).abs() < 1e-14, "{kind}");
                }
            }
            if element.dimension != 3 {
                assert_eq!(split.pieces.len(), 1 << (element.dimension as u32 * level));
                continue;
            }
            let expected = match element.corners {
                4 => 1.0 / 6.0,
                5 => 1.0 / 3.0,
                6 => 0.5,
                _ => 1.0,
            };
            let mut total = 0.0;
            let mut faces: HashMap<Vec<usize>, usize> = HashMap::new();
            for piece in &split.pieces {
                let corners: Vec<_> = piece.places.iter().map(|&place| points[place]).collect();
                let size = if kind == 13 { -1.0 } else { 1.0 } * volume(&corners);
                assert!(size > 0.0, "{kind} {level} {piece:?} {size}");
                total += size;
                let shape = isogaze_core::shape::element(piece.cell_type).unwrap();
                for face in shape.faces {
                    let mut key: Vec<_> = face.iter().map(|&node| piece.places[node]).collect();
                    key.sort_unstable();
                    *faces.entry(key).or_default() += 1;
                }
            }
            assert!((total - expected).abs() < 1e-13, "{kind} {level}: {total}");
            assert!(faces.values().all(|&count| count <= 2));
            let outer = faces.values().filter(|&&count| count == 1).count();
            assert_eq!(outer, element.faces.len() << (2 * level), "{kind} {level}");
        }
    }
}

#[test]
fn neighbours_give_the_same_weights_on_a_shared_face() {
    type Key = Vec<(usize, u64)>;
    for kind in SOLID {
        let solid = element(kind).unwrap();
        for level in 1..=3 {
            for face in solid.faces {
                let flat = element(Element::face_type(face.len())).unwrap();
                let mut expected: Vec<Key> = flat
                    .split(level)
                    .places
                    .iter()
                    .map(|place| {
                        let mut key: Key = place
                            .weights
                            .iter()
                            .map(|&(node, weight)| (face[node], weight.to_bits()))
                            .collect();
                        key.sort_unstable();
                        key
                    })
                    .collect();
                let mut found: Vec<Key> = solid
                    .split(level)
                    .places
                    .iter()
                    .filter(|place| {
                        !place.inside && place.weights.iter().all(|(node, _)| face.contains(node))
                    })
                    .map(|place| {
                        let mut key: Key = place
                            .weights
                            .iter()
                            .map(|&(node, weight)| (node, weight.to_bits()))
                            .collect();
                        key.sort_unstable();
                        key
                    })
                    .collect();
                expected.sort();
                found.sort();
                assert_eq!(found, expected, "{kind} {level} {face:?}");
            }
        }
    }
}

#[test]
fn every_node_has_its_own_place() {
    for kind in ALL {
        let element = element(kind).unwrap();
        for node in 0..element.nodes {
            let weights = element.functions(element.node_place(node)).weights;
            for (other, weight) in weights.iter().enumerate() {
                assert_eq!(*weight, f64::from(u8::from(other == node)), "{kind} {node}");
            }
        }
    }
}

#[test]
fn a_cell_that_its_middle_nodes_turn_over_is_found() {
    let mut random = Random(29);
    for kind in QUADRATIC {
        let element = element(kind).unwrap();
        let edge = element.edges[0];
        let [a, b] = edge.ends;
        for size in [1e-6, 1.0, 1e3] {
            for _ in 0..20 {
                assert!(!element.is_turned(&curved(element, &mut random, size, 0.0)));
                assert!(
                    !element.is_turned(&curved(element, &mut random, size, 0.05)),
                    "{kind}"
                );
            }
            for (share, turned) in [(0.25, false), (0.3, false), (0.2, true), (0.85, true)] {
                let mut nodes = curved(element, &mut random, size, 0.0);
                nodes[edge.middle.unwrap()] =
                    std::array::from_fn(|x| nodes[a][x] + share * (nodes[b][x] - nodes[a][x]));
                assert_eq!(element.is_turned(&nodes), turned, "{kind} {share}");
            }
        }
    }
}

#[test]
fn the_reported_error_and_range_hold_for_every_middle_node() {
    let mut random = Random(23);
    for kind in QUADRATIC {
        let shape = element(kind).unwrap();
        let scale = |t: f64| if shape.corners == 5 { 1.0 - t } else { 1.0 };
        for trial in 0..shape.nodes + 30 {
            let values: Vec<f64> = (0..shape.nodes)
                .map(|node| {
                    if trial < shape.nodes {
                        f64::from(u8::from(node == trial))
                    } else if trial < shape.nodes + 10 && node >= shape.corners {
                        0.0
                    } else {
                        random.next() - 0.5
                    }
                })
                .collect();
            let [low, high] = shape.range(&values);
            for level in 0..=4 {
                let split = shape.split(level);
                let bound = shape.flat_error(&values, level);
                let step = split.pieces.len().div_ceil(80);
                for piece in split.pieces.iter().rev().step_by(step) {
                    for _ in 0..6 {
                        let mut shares: Vec<f64> =
                            piece.places.iter().map(|_| random.next().powi(4)).collect();
                        let sum: f64 = shares.iter().sum();
                        shares.iter_mut().for_each(|share| *share /= sum);
                        let mut inside = [0.0; 3];
                        let mut straight = 0.0;
                        for (&corner, share) in piece.places.iter().zip(shares) {
                            let corner = &split.places[corner];
                            let width = scale(corner.at[2]);
                            inside[0] += share * corner.at[0] * width;
                            inside[1] += share * corner.at[1] * width;
                            inside[2] += share * corner.at[2];
                            let value: f64 = corner
                                .weights
                                .iter()
                                .map(|&(node, w)| w * values[node])
                                .sum();
                            straight += share * value;
                        }
                        let width = scale(inside[2]);
                        if width > 0.0 {
                            inside[0] /= width;
                            inside[1] /= width;
                        }
                        let weights = shape.functions(inside).weights;
                        let exact: f64 = values.iter().zip(weights).map(|(v, w)| v * w).sum();
                        let miss = (exact - straight).abs();
                        assert!(
                            miss <= bound + 1e-12,
                            "{kind} {trial} {level}: {miss} > {bound}"
                        );
                        assert!(exact >= low - 1e-12 && exact <= high + 1e-12, "{kind}");
                    }
                }
            }
        }
    }
}

#[test]
fn the_pieces_of_a_curved_cell_converge_to_its_volume() {
    for kind in SOLID {
        let shape = element(kind).unwrap();
        let nodes: Vec<[f64; 3]> = nodes(shape)
            .into_iter()
            .map(|[x, y, z]| [x + 0.3 * y * z, y + 0.2 * x * x, z - 0.25 * x * y])
            .collect();
        let volumes: Vec<f64> = (1..=4)
            .map(|level| {
                let split = shape.split(level);
                split
                    .pieces
                    .iter()
                    .map(|piece| {
                        let corners: Vec<_> = piece
                            .places
                            .iter()
                            .map(|&place| shape.position(&nodes, split.places[place].at))
                            .collect();
                        let straight = element(piece.cell_type).unwrap();
                        let side = if piece.cell_type == 13 { -1.0 } else { 1.0 };
                        side * straight
                            .faces
                            .iter()
                            .map(|face| under(&corners, face))
                            .sum::<f64>()
                    })
                    .sum()
            })
            .collect();
        let steps: Vec<f64> = volumes.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let order = (steps[1] / steps[2]).log2();
        assert!((1.8..2.3).contains(&order), "{kind} {order} {volumes:?}");
    }
}

#[test]
fn a_very_small_turned_part_is_found_and_a_nearly_turned_cell_is_kept() {
    let element = element(25).unwrap();
    let nodes = |share: f64| {
        let mut nodes: Vec<[f64; 3]> = (0..20).map(|node| element.node_place(node)).collect();
        nodes[8][0] = share;
        nodes
    };
    for share in [0.5, 0.3, 0.25, 0.75] {
        assert!(!element.is_turned(&nodes(share)), "{share}");
    }
    for share in [0.248, 0.24, 0.1, 0.76] {
        assert!(element.is_turned(&nodes(share)), "{share}");
    }
}

#[test]
fn no_place_in_an_accepted_cell_is_turned() {
    let mut state = 7_u64;
    let mut random = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 11) as f64 / (1_u64 << 53) as f64
    };
    for kind in [24, 25, 26, 27, 29] {
        let element = element(kind).unwrap();
        let [mut kept, mut refused] = [0, 0];
        for _ in 0..200 {
            let amount = 0.5 * random();
            let nodes: Vec<[f64; 3]> = (0..element.nodes)
                .map(|node| {
                    element
                        .node_place(node)
                        .map(|part| part + amount * (random() - 0.5))
                })
                .collect();
            let sizes: Vec<f64> = element
                .split(3)
                .places
                .iter()
                .filter(|place| kind != 27 || place.at[2] < 1.0)
                .map(|place| {
                    let [a, b, c] = element.tangents(&nodes, place.at);
                    let across = if kind == 27 {
                        (1.0 - place.at[2]).powi(2)
                    } else {
                        1.0
                    };
                    (a[0] * (b[1] * c[2] - b[2] * c[1])
                        + a[1] * (b[2] * c[0] - b[0] * c[2])
                        + a[2] * (b[0] * c[1] - b[1] * c[0]))
                        / across
                })
                .collect();
            let largest = sizes
                .iter()
                .fold(0.0_f64, |most, size| most.max(size.abs()));
            let turn = sizes.iter().sum::<f64>().signum();
            let least = sizes
                .iter()
                .fold(f64::INFINITY, |least, size| least.min(turn * size));
            if element.is_turned(&nodes) {
                refused += 1;
                assert!(least < 0.1 * largest, "{kind} {least} {largest}");
            } else {
                kept += 1;
                assert!(least > -2e-3 * largest, "{kind} {least} {largest}");
            }
        }
        assert!(kept > 20 && refused > 20, "{kind} {kept} {refused}");
    }
}
