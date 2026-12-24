use super::*;
use crate::{
    Camera, ColorMap, EdgeKind, Framebuffer, OutlineCache, RenderQuality, RenderSnapshot,
    RepresentationMode, Style, ViewStyle, VolumeGrid, VolumeRequest, cross3, dot3, render_view,
};
use isogaze_core::{Association, NumericBuffer};
use std::sync::Arc;

const SCALES: [f64; 3] = [1e-6, 1.0, 1e3];
const SOLIDS: [u8; 5] = [24, 25, 26, 27, 29];

fn bent([x, y, z]: [f64; 3]) -> [f64; 3] {
    [
        x + 0.15 * y * (1.0 - y),
        y - 0.1 * z * z,
        z + 0.2 * x * (1.0 - x),
    ]
}

fn unmoved(point: [f64; 3]) -> [f64; 3] {
    point
}

fn second_degree([x, y, z]: [f64; 3]) -> f64 {
    3.0 + x * x - 2.0 * y * z + 0.5 * z
}

fn one_cell(kind: u8, scale: f64, shape_of: fn([f64; 3]) -> [f64; 3]) -> Arc<Dataset> {
    let element = shape::element(kind).unwrap();
    let places: Vec<_> = (0..element.nodes)
        .map(|node| shape_of(element.node_place(node)))
        .collect();
    let values: Vec<f64> = places.iter().map(|&place| second_degree(place)).collect();
    Arc::new(
        Dataset::new(
            1,
            places
                .into_iter()
                .map(|place| place.map(|part| part * scale))
                .collect::<Vec<_>>(),
            CellBlock {
                types: vec![kind].into(),
                offsets: vec![element.nodes as u64].into(),
                connectivity: (0..element.nodes as u64).collect(),
            },
            vec![Field {
                name: "f".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(values.into()),
            }],
        )
        .unwrap(),
    )
}

fn shown(dataset: &Arc<Dataset>) -> Arc<RenderSnapshot> {
    RenderSnapshot::build(
        Arc::clone(dataset),
        None,
        1,
        RenderQuality::Exact,
        Some((Association::Point, "f".into())),
        VectorDisplay::Magnitude,
        ColorMap::Viridis,
        false,
    )
}

fn enclosed(snapshot: &RenderSnapshot) -> f64 {
    snapshot
        .triangles
        .iter()
        .map(|triangle| {
            let [a, b, c] = triangle
                .vertices
                .map(|vertex| snapshot.vertices[vertex as usize]);
            f64::from(dot3(a, cross3(b, c))) / 6.0
        })
        .sum::<f64>()
        .abs()
}

fn volume_of_parts(dataset: &Dataset, kind: u8, level: u32) -> f64 {
    let element = shape::element(kind).unwrap();
    let split = element.split(level);
    split
        .pieces
        .iter()
        .map(|piece| {
            let linear = shape::element(piece.cell_type).unwrap();
            let corners: Vec<_> = piece
                .places
                .iter()
                .map(|&at| element.position(&dataset.points, split.places[at].at))
                .collect();
            linear
                .faces
                .iter()
                .flat_map(|face| (2..face.len()).map(|last| [face[0], face[last - 1], face[last]]))
                .map(|ends| {
                    let [a, b, c] = ends.map(|at| corners[at]);
                    let normal = [
                        b[1] * c[2] - b[2] * c[1],
                        b[2] * c[0] - b[0] * c[2],
                        b[0] * c[1] - b[1] * c[0],
                    ];
                    (0..3).map(|axis| a[axis] * normal[axis]).sum::<f64>() / 6.0
                })
                .sum::<f64>()
        })
        .sum::<f64>()
        .abs()
}

#[test]
fn a_curved_cell_is_a_closed_surface_with_its_true_volume_at_every_size() {
    for kind in SOLIDS {
        for scale in SCALES {
            let dataset = one_cell(kind, scale, bent);
            let snapshot = shown(&dataset);
            let mut sides: HashMap<[u32; 2], usize> = HashMap::new();
            for triangle in &snapshot.triangles {
                for corner in 0..3 {
                    let (a, b) = (
                        triangle.vertices[corner],
                        triangle.vertices[(corner + 1) % 3],
                    );
                    *sides.entry([a.min(b), a.max(b)]).or_default() += 1;
                }
            }
            assert!(sides.values().all(|&uses| uses == 2), "{kind} {scale}");
            let [coarse, drawn, fine] =
                [2, 3, 4].map(|level| volume_of_parts(&dataset, kind, level));
            let share = enclosed(&snapshot) / drawn;
            assert!((share - 1.0).abs() < 1e-5, "{kind} {scale} {share}");
            let gain = (drawn - coarse) / (fine - drawn);
            let is_exact = (fine - drawn).abs() < 1e-9 * drawn;
            assert!(
                is_exact || (3.5..4.5).contains(&gain),
                "{kind} {scale} {gain}"
            );
        }
    }
}

#[test]
fn only_the_edges_and_nodes_of_the_cell_are_shown() {
    for kind in SOLIDS {
        let dataset = one_cell(kind, 1.0, bent);
        let element = shape::element(kind).unwrap();
        let snapshot = shown(&dataset);
        assert_eq!(snapshot.edges.len(), element.edges.len() * 8, "{kind}");
        assert!(
            snapshot
                .edges
                .iter()
                .all(|edge| edge.kind == EdgeKind::Skin)
        );
        let on_the_skin = element.nodes - usize::from(kind == 29);
        assert_eq!(snapshot.points.len(), on_the_skin, "{kind}");
        for point in &snapshot.points {
            let vertex = snapshot.vertices[point.vertex as usize];
            assert!(dataset.points.iter().any(|node| (0..3).all(|axis| {
                ((node[axis] - snapshot.origin_f64[axis]) as f32 - vertex[axis]).abs() < 1e-6
            })));
        }
    }
}

#[test]
fn a_second_degree_field_has_its_exact_value_between_the_nodes() {
    for kind in [22, 23, 28] {
        for scale in SCALES {
            let dataset = one_cell(kind, scale, unmoved);
            let nodes: Vec<u64> = (0..dataset.points.len() as u64).collect();
            for part in &Pattern::of_face(kind, 3).unwrap().triangles {
                let at = place(&dataset, &nodes, &part.middle).map(|part| part / scale);
                let value = scalar(
                    &dataset.fields[0],
                    &nodes,
                    &part.middle,
                    VectorDisplay::Magnitude,
                );
                assert!((value - second_degree(at)).abs() < 1e-12, "{kind} {scale}");
            }
        }
    }
}

#[test]
fn a_pick_gives_the_cell_and_its_value_in_the_middle() {
    let dataset = one_cell(25, 1.0, unmoved);
    let snapshot = shown(&dataset);
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    let mut picture = Framebuffer::new(120, 90);
    render_view(&snapshot, &camera, &ViewStyle::default(), &mut picture);
    let pick = picture.pick(&snapshot, 60, 45).unwrap();
    assert_eq!((pick.cell_id, pick.cell_type), (0, 25));
    assert!((pick.field_value_f64.unwrap() - second_degree([0.5; 3])).abs() < 1e-12);
    let size = [120, 90];
    let to_pixel = crate::world_projection(&camera, &snapshot, [120.0, 90.0]);
    let edge = shape::element(25).unwrap().edges.iter().find(|edge| {
        let [a, b] = edge.ends;
        [a, b].contains(&6)
    });
    let middle = edge.unwrap().middle.unwrap();
    let [x, y] = to_pixel(dataset.points[middle]).unwrap();
    let node = pick
        .clone()
        .with_nearest_node(&snapshot, &camera, [x / 120.0, y / 90.0], size)
        .node
        .unwrap();
    assert_eq!((node.id, node.is_middle), (middle as u64, true));
    for part in pick.world_centroid_f64 {
        assert!((part - 0.5).abs() < 1e-12);
    }
}

#[test]
fn a_curved_line_and_its_tube_follow_the_curve() {
    let line = one_cell(21, 1.0, |[x, _, _]| [x, x * x, 0.0]);
    let snapshot = shown(&line);
    assert_eq!((snapshot.edges.len(), snapshot.points.len()), (8, 3));
    assert!(
        snapshot
            .edges
            .iter()
            .all(|edge| edge.kind == EdgeKind::Line)
    );
    for edge in &snapshot.edges {
        for vertex in edge.vertices {
            let [x, y, _] = snapshot.vertices[vertex as usize];
            let [x, y] = [
                f64::from(x) + snapshot.origin_f64[0],
                f64::from(y) + snapshot.origin_f64[1],
            ];
            assert!((y - x * x).abs() < 1e-6);
        }
    }
    let tube = Style {
        lines: crate::LineLook::Tubes { radius: 0.01 },
        ..Style::solid([1, 2, 3])
    };
    let with_tube = Arc::clone(&snapshot).with_layer(line, tube).unwrap();
    assert_eq!(with_tube.triangles.len(), 8 * 20 + 2 * 8);
}

#[test]
fn neighbours_hide_the_curved_face_between_them() {
    let element = shape::element(25).unwrap();
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut connectivity = Vec::new();
    for shift in [0.0, 1.0] {
        for node in 0..element.nodes {
            let [x, y, z] = element.node_place(node);
            let place = bent([x + shift, y, z]);
            let known = points
                .iter()
                .position(|point| (0..3).all(|axis| (point[axis] - place[axis]).abs() < 1e-12));
            connectivity.push(known.unwrap_or_else(|| {
                points.push(place);
                points.len() - 1
            }) as u64);
        }
    }
    let dataset = Dataset::new(
        1,
        points,
        CellBlock {
            types: vec![25, 25].into(),
            offsets: vec![20, 40].into(),
            connectivity: connectivity.into(),
        },
        Vec::new(),
    )
    .unwrap();
    let snapshot = shown(&Arc::new(dataset));
    assert_eq!(snapshot.triangles.len(), 10 * 128);
    assert_eq!(snapshot.edges.len(), 20 * 8);
    let outlined = snapshot.with_model_outline(&mut OutlineCache::default());
    assert!(outlined.overlay_edges.len() >= 12 * 8);
}

#[test]
fn a_sampled_volume_fills_a_curved_cell_with_the_exact_field() {
    for scale in SCALES {
        let dataset = one_cell(25, scale, unmoved);
        let request = VolumeRequest {
            association: Association::Point,
            name: "f".into(),
            display: VectorDisplay::Magnitude,
            samples: 12,
        };
        let grid = VolumeGrid::resample(&dataset, &request, &Default::default()).unwrap();
        for at in [[0, 0, 0], [3, 7, 2], [11, 11, 11]] {
            let point = grid.point(at).map(|part| part / scale);
            let value = f64::from(grid.value(at).unwrap());
            assert!((value - second_degree(point)).abs() < 1e-5, "{scale}");
        }
    }
}

#[test]
fn a_very_large_curved_model_gets_fewer_parts_for_each_face() {
    assert_eq!(
        [1, 20_000, 60_000, 400_000, 5_000_000].map(level_for),
        [3, 2, 2, 1, 0]
    );
    assert!((1..200).all(|step| most_triangles(step * 25_000) <= 10_000_000));
}

#[test]
fn a_curved_surface_is_drawn_in_every_representation() {
    let snapshot = shown(&one_cell(23, 1.0, bent));
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    for representation in [
        RepresentationMode::Surface,
        RepresentationMode::SurfaceWithEdges,
        RepresentationMode::Wireframe,
        RepresentationMode::Points,
    ] {
        let mut picture = Framebuffer::new(120, 90);
        let style = ViewStyle {
            representation,
            ..ViewStyle::default()
        };
        render_view(&snapshot, &camera, &style, &mut picture);
        assert!(picture.rgb.chunks(3).any(|pixel| pixel != [18, 22, 28]));
    }
}

fn two_curved_cubes(kind: u8) -> Arc<Dataset> {
    let element = shape::element(kind).unwrap();
    let mut points: Vec<[f64; 3]> = Vec::new();
    let mut connectivity = Vec::new();
    for shift in [0.0, 1.0] {
        for node in 0..element.nodes {
            let [x, y, z] = element.node_place(node);
            let place = bent([x + shift, y, z]);
            let known = points
                .iter()
                .position(|point| (0..3).all(|axis| (point[axis] - place[axis]).abs() < 1e-12));
            connectivity.push(known.unwrap_or_else(|| {
                points.push(place);
                points.len() - 1
            }) as u64);
        }
    }
    let values: Vec<f64> = points.iter().map(|&place| second_degree(place)).collect();
    let nodes = element.nodes as u64;
    Arc::new(
        Dataset::new(
            1,
            points,
            CellBlock {
                types: vec![kind; 2].into(),
                offsets: vec![nodes, 2 * nodes].into(),
                connectivity: connectivity.into(),
            },
            vec![Field {
                name: "f".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(values.into()),
            }],
        )
        .unwrap(),
    )
}

fn length(snapshot: &RenderSnapshot, edges: &[crate::RenderEdge]) -> f64 {
    edges
        .iter()
        .map(|edge| {
            let [a, b] = edge
                .vertices
                .map(|vertex| snapshot.vertices[vertex as usize].map(f64::from));
            (0..3)
                .map(|axis| (a[axis] - b[axis]).powi(2))
                .sum::<f64>()
                .sqrt()
        })
        .sum()
}

#[test]
fn a_clipped_curved_cell_shows_no_lines_between_its_straight_pieces() {
    for (kind, height) in [(25, 0.5), (29, 0.5), (25, 0.47), (29, 0.47)] {
        let whole = shown(&two_curved_cubes(kind));
        let clip = isogaze_core::operators::Clip {
            shape: isogaze_core::operators::ClipShape::Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 5.0,
            },
            side: isogaze_core::operators::ClipSide::Inside,
            whole_cells: false,
        };
        let above = isogaze_core::operators::Clip {
            shape: isogaze_core::operators::ClipShape::Plane {
                normal: [0.0, 0.0, 1.0],
                offset: height,
            },
            ..clip
        };
        let (_, same) = clip.apply(&whole.dataset, &Default::default()).unwrap();
        assert_eq!(same.pieces_of, None);
        let (_, cut) = above.apply(&whole.dataset, &Default::default()).unwrap();
        let parents = cut.pieces_of.clone().unwrap();
        assert!(parents.contains(&0) && parents.contains(&1));
        let cut = shown(&Arc::new(cut));
        let floor = 2.0 * 2.09 + 3.0 * 1.015;
        let uprights = 4.0 * height + 2.0 * (height + 0.4);
        let cut_face = 2.0 * 2.0 + 3.0 * 1.015;
        let expected = floor + uprights + cut_face;
        let seen = length(&cut, &cut.edges);
        assert!(
            (seen / expected - 1.0).abs() < 0.02,
            "{kind} {height} {seen} {expected}"
        );
        let mut uses: HashMap<[u32; 2], usize> = HashMap::new();
        for [a, b, c] in cut.triangles.iter().map(|triangle| triangle.vertices) {
            for [from, to] in [[a, b], [b, c], [c, a]] {
                *uses.entry([from.min(to), from.max(to)]).or_default() += 1;
            }
        }
        assert!(uses.values().all(|&count| count <= 2), "{kind} {height}");
        let mut camera = Camera::default();
        camera.reset_to_bounds(cut.radius);
        let mut picture = Framebuffer::new(120, 90);
        render_view(&cut, &camera, &ViewStyle::default(), &mut picture);
        let pick = picture.pick(&cut, 60, 45).unwrap();
        assert_eq!(
            pick.piece_of,
            Some(u64::from(parents[pick.cell_id as usize]))
        );
    }
}

#[test]
fn a_slice_through_curved_cells_shows_their_true_sides_only() {
    use isogaze_core::{execution::Filtered, graph::NodeId, operators::Plane};
    let dataset = two_curved_cubes(25);
    let plane = Plane {
        normal: [0.0, 0.0, 1.0],
        offset: 0.55,
    };
    let slice = isogaze_core::operators::slice(&dataset, plane, "f").unwrap();
    assert!(slice.0.approximation.is_some() && slice.0.polygons.len() > 8);
    let outputs = [(
        NodeId(3),
        isogaze_core::execution::ExecutionOutput::Slice(Filtered::new(slice)),
    )]
    .into_iter()
    .collect();
    let whole = shown(&dataset);
    let open = Arc::clone(&whole).cut_open(&outputs);
    let on_the_plane: Vec<_> = open
        .edges
        .iter()
        .copied()
        .filter(|edge| {
            edge.vertices.iter().all(|&vertex| {
                let height = f64::from(open.vertices[vertex as usize][2]) + open.origin_f64[2];
                (height - 0.55).abs() < 1e-5
            })
        })
        .collect();
    let seen = length(&open, &on_the_plane);
    assert!((6.5..7.8).contains(&seen), "{seen}");
    let cells: std::collections::BTreeSet<u64> = open.triangles[..]
        .iter()
        .map(|triangle| triangle.source_cell_id)
        .collect();
    assert_eq!(cells, [0, 1].into());
}

#[test]
fn a_peak_between_the_nodes_has_the_end_color_unless_the_user_chose_the_range() {
    let cell = one_cell(25, 1.0, unmoved);
    let element = shape::element(25).unwrap();
    let values: Vec<f64> = (0..element.nodes)
        .map(|node| if node < element.corners { 1.0 } else { 2.0 })
        .collect();
    let mut dataset = Arc::unwrap_or_clone(cell);
    dataset.fields = vec![Field {
        values: NumericBuffer::F64(values.into()),
        ..dataset.fields[0].clone()
    }]
    .into();
    let dataset = Arc::new(dataset);
    let colored = |range_mode: crate::RangeMode| {
        let colors = crate::ColorTransfer {
            range_mode,
            custom_range: [1.0, 2.0],
            ..Default::default()
        };
        let snapshot = RenderSnapshot::build(
            Arc::clone(&dataset),
            None,
            1,
            RenderQuality::Exact,
            Some((Association::Point, "f".into())),
            VectorDisplay::Magnitude,
            colors.clone(),
            false,
        );
        let outside = snapshot
            .triangles
            .iter()
            .filter(|triangle| [colors.above, colors.below].contains(&triangle.color))
            .count();
        assert_eq!(snapshot.color_domain.range, [1.0, 2.0]);
        outside
    };
    assert_eq!(colored(crate::RangeMode::Data), 0);
    assert_eq!(colored(crate::RangeMode::Visible), 0);
    assert!(colored(crate::RangeMode::Custom) > 0);
}
