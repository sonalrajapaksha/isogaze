use isogaze_core::{
    Association, Dataset,
    formats::{Format, read_frd_bytes, read_mesh_bytes},
    shape::element,
};

const DECK: &[u8] = include_bytes!("../../../fixtures/frd/quadratic/curved-static.inp");
const STATIC: &[u8] = include_bytes!("../../../fixtures/frd/quadratic/curved-static.frd");
const BINARY: &[u8] = include_bytes!("../../../fixtures/frd/quadratic/curved-static-binary.frd");
const MODAL: &[u8] = include_bytes!("../../../fixtures/frd/quadratic/curved-modal.frd");
const LINES: [(&str, &str, &[u8], &[u8]); 3] = [
    (
        "T3D3",
        include_str!("../../../fixtures/frd/lines/t3d3.inp"),
        include_bytes!("../../../fixtures/frd/lines/t3d3.frd"),
        include_bytes!("../../../fixtures/frd/lines/t3d3-binary.frd"),
    ),
    (
        "B32",
        include_str!("../../../fixtures/frd/lines/b32.inp"),
        include_bytes!("../../../fixtures/frd/lines/b32.frd"),
        include_bytes!("../../../fixtures/frd/lines/b32-binary.frd"),
    ),
    (
        "B32R",
        include_str!("../../../fixtures/frd/lines/b32r.inp"),
        include_bytes!("../../../fixtures/frd/lines/b32r.frd"),
        include_bytes!("../../../fixtures/frd/lines/b32r-binary.frd"),
    ),
];
const SCALES: [f64; 3] = [1e-6, 1.0, 1e3];

fn determinant([a, b, c]: [[f64; 3]; 3]) -> f64 {
    a[0] * (b[1] * c[2] - b[2] * c[1])
        + a[1] * (b[2] * c[0] - b[0] * c[2])
        + a[2] * (b[0] * c[1] - b[1] * c[0])
}

fn curved_volume(kind: u8, points: &[[f64; 3]]) -> f64 {
    let rule = [
        (0.1127016653792583, 5.0 / 18.0),
        (0.5, 4.0 / 9.0),
        (0.8872983346207417, 5.0 / 18.0),
    ];
    let shape = element(kind).unwrap();
    let mut volume = 0.0;
    for (a, wa) in rule {
        for (b, wb) in rule {
            for (c, wc) in rule {
                let (coord, jacobian) = match kind {
                    24 => (
                        [a, (1.0 - a) * b, (1.0 - a) * (1.0 - b) * c],
                        (1.0 - a) * (1.0 - a) * (1.0 - b),
                    ),
                    26 => ([a, (1.0 - a) * b, c], 1.0 - a),
                    25 | 27 | 29 => ([a, b, c], 1.0),
                    _ => panic!("unexpected cell type {kind}"),
                };
                let det = determinant(shape.tangents(points, coord));
                assert!(det > 0.0, "{kind}: {coord:?} has determinant {det}");
                volume += jacobian * wa * wb * wc * det;
            }
        }
    }
    volume
}

fn coordinates(dataset: &Dataset, cell: usize, scale: f64) -> Vec<[f64; 3]> {
    let start = cell
        .checked_sub(1)
        .map_or(0, |previous| dataset.cells.offsets[previous]) as usize;
    let end = dataset.cells.offsets[cell] as usize;
    dataset.cells.connectivity[start..end]
        .iter()
        .map(|&id| dataset.points[id as usize].map(|value| value * scale))
        .collect()
}

fn check_fixture_geometry(dataset: &Dataset) {
    assert_eq!(dataset.cells.types.as_ref(), &[24, 26, 25]);
    for (cell, exact) in [1. / 6. + 0.14 / 24., 0.5 + 0.14 / 6., 1.0 + 0.14 / 2.]
        .into_iter()
        .enumerate()
    {
        let kind = dataset.cells.types[cell];
        for scale in SCALES {
            let observed = curved_volume(kind, &coordinates(dataset, cell, scale)) / scale.powi(3);
            assert!(
                (observed - exact).abs() < 1e-10,
                "{kind} at {scale:e}: expected {exact}, found {observed}"
            );
        }
        let nodes = coordinates(dataset, cell, 1.0);
        assert!(element(kind).unwrap().edges.iter().any(|edge| {
            let middle = nodes[edge.middle.unwrap()];
            let [a, b] = edge.ends.map(|id| nodes[id]);
            (middle[2] - (a[2] + b[2]) * 0.5).abs() > 1e-4
        }));
    }
}

#[test]
fn calculix_inp_and_static_frd_keep_the_curved_geometry_and_results() {
    let deck = read_mesh_bytes(DECK, Format::Inp, 1).unwrap();
    check_fixture_geometry(&deck);
    let ascii = read_frd_bytes(STATIC, 1).unwrap();
    let binary = read_frd_bytes(BINARY, 1).unwrap();
    assert_eq!(ascii.len(), 1);
    assert_eq!(binary.len(), 1);
    for frame in [&ascii[0], &binary[0]] {
        let dataset = &frame.dataset;
        check_fixture_geometry(dataset);
        assert_eq!(dataset.cells, deck.cells);
        for field in [
            "DISP",
            "DISP magnitude",
            "STRESS",
            "STRESS von Mises",
            "FORC",
        ] {
            assert!(
                dataset.field(Association::Point, field).is_some(),
                "{field}"
            );
        }
    }
    for field in ["DISP", "STRESS", "FORC"] {
        let ascii = &ascii[0]
            .dataset
            .field(Association::Point, field)
            .unwrap()
            .values;
        let binary = &binary[0]
            .dataset
            .field(Association::Point, field)
            .unwrap()
            .values;
        assert_eq!(ascii.len(), binary.len());
        for index in 0..ascii.len() {
            let a = ascii.value_f64(index).unwrap();
            let b = binary.value_f64(index).unwrap();
            assert!(
                (a - b).abs() <= a.abs().max(b.abs()) * 1e-5 + 1e-12,
                "{field}[{index}]: {a} vs {b}"
            );
        }
    }
}

#[test]
fn calculix_modal_results_keep_three_distinct_displacement_frames() {
    let frames = read_frd_bytes(MODAL, 1).unwrap();
    assert_eq!(frames.len(), 3);
    assert!(frames.windows(2).all(|pair| pair[0].time < pair[1].time));
    for frame in &frames {
        check_fixture_geometry(&frame.dataset);
        let displacement = frame.dataset.field(Association::Point, "DISP").unwrap();
        assert!(displacement.finite_range().max.unwrap() > 0.0);
    }
}

#[test]
fn truncated_continuation_rows_get_a_read_error() {
    let deck = std::str::from_utf8(DECK).unwrap();
    let broken = deck.replace("41,42,43,44,45\n", "41,42,43,44\n");
    assert!(read_mesh_bytes(broken.as_bytes(), Format::Inp, 1).is_err());
    let frd = std::str::from_utf8(STATIC).unwrap();
    let broken = frd.replacen(
        "        39        40        41\n",
        "        39        40\n",
        1,
    );
    assert!(read_frd_bytes(broken.as_bytes(), 1).is_err());
}

#[test]
fn inp_shells_and_bars_keep_curved_middle_nodes_including_reduced_aliases() {
    let types = [
        (21, &["T3D3"][..]),
        (22, &["S6", "S6R", "CPS6", "CPS6R", "CPE6", "CPE6R"][..]),
        (
            23,
            &["S8", "S8R", "S8R5", "CPS8", "CPS8R", "CPE8", "CPE8R"][..],
        ),
    ];
    let nodes = b"*NODE\n1,0,0,0\n2,1,0,0\n3,1,1,0\n4,0,1,0\n5,.5,0,.125\n6,1,.5,.25\n7,.5,1,.125\n8,0,.5,.25\n9,.5,.5,.375\n";
    let known = [
        (21, "1,5,2", 0.125),
        (22, "1,2,4,5,9,8", 0.125),
        (23, "1,2,3,4,5,6,7,8", 0.125),
    ];
    for ((kind, aliases), (_, connectivity, height)) in types.into_iter().zip(known) {
        for alias in aliases {
            let mut bytes = nodes.to_vec();
            bytes.extend_from_slice(
                format!("*ELEMENT, TYPE={alias}\n31,{connectivity}\n").as_bytes(),
            );
            let dataset = read_mesh_bytes(&bytes, Format::Inp, 1).unwrap();
            assert_eq!(dataset.cells.types.as_ref(), &[kind], "{alias}");
            for scale in SCALES {
                let shape = element(kind).unwrap();
                let points = coordinates(&dataset, 0, scale);
                assert_eq!(shape.position(&points, [0.5, 0.0, 0.0])[2] / scale, height);
            }
        }
    }
}

#[test]
fn gmsh_quadratic_elements_keep_midsides_and_face_nodes_in_vtk_order() {
    for bytes in [
        include_bytes!("../../../fixtures/quadratic/gmsh-2.2.msh").as_slice(),
        include_bytes!("../../../fixtures/quadratic/gmsh-4.1.msh").as_slice(),
    ] {
        let dataset = read_mesh_bytes(bytes, Format::Msh, 1).unwrap();
        assert_eq!(dataset.cells.types.len(), 18);
        for kind in 21..=29 {
            let shape = element(kind).unwrap();
            let cells = dataset
                .cells
                .types
                .iter()
                .enumerate()
                .filter(|(_, t)| **t == kind)
                .map(|(cell, _)| cell)
                .collect::<Vec<_>>();
            assert_eq!(cells.len(), 2, "{kind}");
            for (version, cell) in cells.into_iter().enumerate() {
                let points = coordinates(&dataset, cell, 1.0);
                let left = points
                    .iter()
                    .map(|point| point[0])
                    .fold(f64::INFINITY, f64::min);
                let curved = version == 1;
                let flatten = |[x, y, z]: [f64; 3]| {
                    let x = x - left;
                    [
                        x,
                        y,
                        if curved {
                            (z - 0.13 * x * x) / (1.0 + 0.14 * x)
                        } else {
                            z
                        },
                    ]
                };
                for edge in shape.edges {
                    let [a, b] = edge.ends.map(|id| flatten(points[id]));
                    let center = flatten(points[edge.middle.unwrap()]);
                    for (axis, value) in center.iter().enumerate() {
                        assert!(
                            (value - (a[axis] + b[axis]) * 0.5).abs() < 1e-10,
                            "VTK {kind}, edge {:?}, axis {axis}: {center:?}",
                            edge.ends
                        );
                    }
                }
                for face in shape.faces.iter().filter(|face| face.len() == 9) {
                    let center = flatten(points[face[8]]);
                    for (axis, value) in center.iter().enumerate() {
                        let expected = face[..4]
                            .iter()
                            .map(|&node| flatten(points[node])[axis])
                            .sum::<f64>()
                            / 4.0;
                        assert!(
                            (value - expected).abs() < 1e-10,
                            "VTK {kind}, face {face:?}, axis {axis}"
                        );
                    }
                }
                let (base, x_integral) = match kind {
                    24 => (1.0 / 6.0, 1.0 / 24.0),
                    25 | 29 => (1.0, 0.5),
                    26 => (0.5, 1.0 / 6.0),
                    27 => (1.0 / 3.0, 1.0 / 6.0),
                    _ => continue,
                };
                let exact = base + if curved { 0.14 * x_integral } else { 0.0 };
                for scale in SCALES {
                    let measured =
                        curved_volume(kind, &coordinates(&dataset, cell, scale)) / scale.powi(3);
                    assert!(
                        (measured - exact).abs() < 1e-10,
                        "VTK {kind} at {scale:e}: {measured} vs {exact}"
                    );
                }
            }
        }
    }
}

fn check_line(dataset: &Dataset, name: &str) {
    assert_eq!(dataset.cells.types.as_ref(), &[21], "{name}");
    let shape = element(21).unwrap();
    for scale in SCALES {
        let points = coordinates(dataset, 0, scale);
        for (at, height) in [(0.0, 0.0), (0.25, 2.5), (0.5, 5.0), (1.0, 10.0)] {
            let place = shape.position(&points, [at, 0.0, 0.0]);
            assert!(
                (place[2] / scale - height).abs() < 1e-12,
                "{name} at {at}: {place:?}"
            );
        }
    }
}

#[test]
fn a_calculix_truss_deck_has_its_middle_node_between_its_ends() {
    let (name, deck, ..) = LINES[0];
    check_line(
        &read_mesh_bytes(deck.as_bytes(), Format::Inp, 1).unwrap(),
        name,
    );
    for (name, deck, ..) in &LINES[1..] {
        assert!(
            read_mesh_bytes(deck.as_bytes(), Format::Inp, 1).is_err(),
            "{name}"
        );
    }
}

#[test]
fn calculix_line_results_have_the_middle_node_between_the_ends() {
    for (name, _, ascii, binary) in LINES {
        for bytes in [ascii, binary] {
            let frames = read_frd_bytes(bytes, 1).unwrap();
            let dataset = &frames[0].dataset;
            check_line(dataset, name);
            let moved = dataset.field(Association::Point, "DISP").unwrap();
            let along = |node: usize| {
                let id = dataset.cells.connectivity[node] as usize;
                moved.values.value_f64(3 * id + 2).unwrap()
            };
            assert!(along(0).abs() < 1e-12, "{name}");
            assert!((along(1) - 0.1).abs() < 5e-3, "{name}");
            assert!((along(2) / along(1) - 0.5).abs() < 1e-3, "{name}");
        }
    }
}
