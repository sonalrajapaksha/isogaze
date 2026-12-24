use crate::{
    BuiltMesh,
    geometry::{Vector, bounds, dot, norm, subtract, unit},
    mesh_budget::MeshBudget,
    polymesh::PolyMesh,
    solid_mesh::{SolidMesh, side_nodes},
};
use isogaze_core::graph::CancellationToken;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

const DIVISIONS: [u32; 6] = [1, 2, 3, 4, 6, 9];

fn built(shape: &str, sizes: Value) -> BuiltMesh {
    serde_json::from_value(json!({"version": 1, shape: sizes})).unwrap()
}

fn require_separate_points(points: &[Vector], about: &str) {
    let (low, high) = bounds(points).unwrap();
    let near = 1e-7 * norm(subtract(high, low));
    let along = unit([0.5377, 0.8123, 0.2259]).unwrap();
    let mut sorted: Vec<_> = points
        .iter()
        .map(|&point| (dot(point, along), point))
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (index, &(place, point)) in sorted.iter().enumerate() {
        let twin = sorted[index + 1..]
            .iter()
            .take_while(|(other, _)| other - place <= near)
            .find(|(_, other)| norm(subtract(*other, point)) <= near);
        assert_eq!(twin, None, "two nodes at {point:?} in {about}");
    }
}

fn require_whole(mesh: &SolidMesh, sides_per_element: usize, about: &str) {
    require_separate_points(&mesh.points, about);
    let used: BTreeSet<_> = mesh.elements.iter().flatten().copied().collect();
    assert_eq!(used.len(), mesh.points.len(), "unused nodes in {about}");
    let mut users = BTreeMap::<Vec<usize>, Vec<(usize, usize)>>::new();
    for element in 0..mesh.elements.len() {
        for side in 0..sides_per_element {
            let mut nodes = side_nodes(&mesh.elements, element, side);
            nodes.sort_unstable();
            users.entry(nodes).or_default().push((element, side));
        }
    }
    assert!(
        users.values().all(|users| users.len() <= 2),
        "a face with more than two elements in {about}"
    );
    let open: BTreeSet<_> = users
        .into_values()
        .filter(|users| users.len() == 1)
        .flatten()
        .collect();
    let outside: BTreeSet<_> = mesh
        .surfaces
        .iter()
        .flat_map(|surface| surface.sides.iter().copied())
        .collect();
    assert_eq!(open, outside, "a crack or an unnamed face in {about}");
}

fn require_whole_for_all(shape: &str, second: &[u32], sizes: impl Fn(u32, u32) -> Value) {
    for element in ["hexahedron8", "hexahedron20"] {
        for first in DIVISIONS {
            for &second in second {
                let mut document = sizes(first, second);
                document["element"] = json!(element);
                document["layers"] = json!([
                    {"name": "lower", "divisions": 1},
                    {"name": "upper", "divisions": 2}
                ]);
                let about = format!("{shape} {document}");
                let mesh = built(shape, document).solid(String::new()).unwrap();
                require_whole(&mesh, 6, &about);
            }
        }
    }
}

#[test]
fn a_built_block_has_no_cracks() {
    require_whole_for_all("block", &DIVISIONS, |first, second| {
        json!({
            "origin_m": [0.1, -0.3, 0.7],
            "size_m": [0.7, 0.033, 0.011],
            "divisions": [first, second],
            "faces": {"x_min": "a", "x_max": "b", "y_min": "c", "y_max": "d", "z_min": "e", "z_max": "f"}
        })
    });
}

#[test]
fn a_built_cylinder_sector_has_no_cracks() {
    for angle in [7., 90., 180.] {
        require_whole_for_all("cylinder_sector", &DIVISIONS, |first, second| {
            json!({
                "inner_radius_m": 0.011,
                "outer_radius_m": 0.037,
                "angle_deg": angle,
                "length_m": 0.13,
                "divisions": [first, second],
                "faces": {"inner": "a", "outer": "b", "start_angle": "c", "end_angle": "d", "bottom": "e", "top": "f"}
            })
        });
    }
}

#[test]
fn a_built_solid_cylinder_has_no_cracks() {
    for radius in [0.025, 0.0127, 0.1 / 3.] {
        require_whole_for_all("solid_cylinder", &DIVISIONS, |core, rim| {
            json!({
                "radius_m": radius,
                "length_m": 0.5,
                "core_divisions": core,
                "rim_divisions": rim,
                "faces": {"side": "a", "bottom": "b", "top": "c"}
            })
        });
    }
}

#[test]
fn a_built_hollow_sphere_has_no_cracks() {
    for outer in [0.05, 0.037, 0.1 / 3.] {
        require_whole_for_all("hollow_sphere", &[1], |angular, _| {
            json!({
                "inner_radius_m": 0.02,
                "outer_radius_m": outer,
                "angular_divisions": angular,
                "faces": {"inner": "a", "outer": "b", "x_symmetry": "c", "y_symmetry": "d", "z_symmetry": "e"}
            })
        });
    }
}

#[test]
fn a_built_annulus_has_no_cracks() {
    for radial in DIVISIONS {
        for angular in [8, 9, 13, 36] {
            let axial = 3;
            let mesh = built(
                "annulus",
                json!({
                    "inner_radius_m": 0.011,
                    "outer_radius_m": 0.037,
                    "length_m": 0.13,
                    "divisions": [radial, angular, axial]
                }),
            );
            let about = format!("annulus {radial} {angular}");
            let token = CancellationToken::default();
            let mesh = PolyMesh::annulus(
                mesh.annulus.unwrap(),
                String::new(),
                &mut MeshBudget::new(&token),
            )
            .unwrap();
            require_separate_points(mesh.points(), &about);
            let outside: usize = mesh.patches.iter().map(|patch| patch.faces.len()).sum();
            let [radial, angular] = [radial, angular].map(|count| count as usize);
            assert_eq!(outside, 2 * angular * (radial + axial), "{about}");
            let cells = radial * angular * axial;
            let faces = (6 * cells + outside) / 2;
            assert_eq!(mesh.face_count(), faces, "{about}");
            let different: HashSet<_> = (0..faces)
                .map(|face| {
                    let mut nodes = mesh.face_corners(face).to_vec();
                    nodes.sort_unstable();
                    nodes
                })
                .collect();
            assert_eq!(different.len(), faces, "{about}");
        }
    }
}

#[test]
#[should_panic(expected = "two nodes at")]
fn a_doubled_node_is_found() {
    let mut mesh = built(
        "block",
        json!({
            "origin_m": [0, 0, 0], "size_m": [1, 1, 1], "divisions": [2, 1], "element": "hexahedron8",
            "layers": [{"name": "body", "divisions": 1}], "faces": {}
        }),
    )
    .solid(String::new())
    .unwrap();
    mesh.points.push(mesh.points[4]);
    require_whole(&mesh, 6, "a block with a doubled node");
}
