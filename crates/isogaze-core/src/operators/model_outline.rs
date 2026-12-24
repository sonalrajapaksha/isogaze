use super::{
    OperatorError, add,
    cell_shape::solid_cells,
    cross,
    derived::{Blend, DerivedMesh, POLYLINE},
    dot, norm, scale, sub,
};
use crate::{Dataset, shape::Element};
use std::collections::HashMap;

const NO_POINT: u64 = u64::MAX;

struct BoundaryFace {
    corners: [u64; 4],
    cell_center: [f64; 3],
}

struct BoundaryEdge {
    faces: u32,
    first_normal: [f64; 3],
    is_crease: bool,
}

pub fn outline_dataset(dataset: &Dataset, crease_degrees: f64) -> Result<Dataset, OperatorError> {
    let edges = model_outline(dataset, crease_degrees);
    let mut mesh = DerivedMesh::default();
    for ends in edges {
        let ends = ends.map(|end| mesh.point(Blend::vertex(end)));
        mesh.cell(POLYLINE, &ends, 0);
    }
    let bare = Dataset {
        fields: Vec::new().into(),
        ..dataset.clone()
    };
    mesh.into_dataset(&bare)
}

pub fn model_outline(dataset: &Dataset, crease_degrees: f64) -> Vec<[u64; 2]> {
    let mut faces: HashMap<[u64; 4], Option<BoundaryFace>> = HashMap::new();
    let mut middles: HashMap<[u64; 2], u64> = HashMap::new();
    for (_, shape, corners) in solid_cells(&dataset.cells) {
        for edge in shape.edges {
            if let Some(middle) = edge.middle {
                let [a, b] = edge.ends.map(|end| corners[end]);
                middles.insert([a.min(b), a.max(b)], corners[middle]);
            }
        }
        let center = scale(
            corners.iter().fold([0.0; 3], |sum, &corner| {
                add(sum, dataset.points[corner as usize])
            }),
            1.0 / corners.len() as f64,
        );
        for face in shape.faces {
            let mut ids = [NO_POINT; 4];
            for (id, &corner) in ids.iter_mut().zip(Element::face_corners(face)) {
                *id = corners[corner];
            }
            let mut key = ids;
            key.sort_unstable();
            faces
                .entry(key)
                .and_modify(|seen| *seen = None)
                .or_insert(Some(BoundaryFace {
                    corners: ids,
                    cell_center: center,
                }));
        }
    }
    let mut edges: HashMap<[u64; 2], BoundaryEdge> = HashMap::new();
    let least_cosine = crease_degrees.to_radians().cos();
    for BoundaryFace {
        corners,
        cell_center,
    } in faces.into_values().flatten()
    {
        let face = &corners[..corners.iter().take_while(|&&id| id != NO_POINT).count()];
        let corner = |index: usize| dataset.points[face[index] as usize];
        let area = (2..face.len()).fold([0.0; 3], |sum, last| {
            add(
                sum,
                cross(
                    sub(corner(last - 1), corner(0)),
                    sub(corner(last), corner(0)),
                ),
            )
        });
        let length = norm(area);
        if length == 0.0 {
            continue;
        }
        let outward = dot(area, sub(corner(0), cell_center)).signum();
        let normal = scale(area, outward / length);
        for index in 0..face.len() {
            let (a, b) = (face[index], face[(index + 1) % face.len()]);
            edges
                .entry([a.min(b), a.max(b)])
                .and_modify(|edge| {
                    edge.faces += 1;
                    edge.is_crease |= dot(edge.first_normal, normal) < least_cosine;
                })
                .or_insert(BoundaryEdge {
                    faces: 1,
                    first_normal: normal,
                    is_crease: false,
                });
        }
    }
    let mut outline: Vec<_> = edges
        .into_iter()
        .filter_map(|(ends, edge)| (edge.faces != 2 || edge.is_crease).then_some(ends))
        .flat_map(|[a, b]| {
            let middle = middles.get(&[a, b]);
            let halves = middle.map(|&m| [[a.min(m), a.max(m)], [b.min(m), b.max(m)]]);
            halves.map_or_else(|| vec![[a, b]], Vec::from)
        })
        .collect();
    outline.sort_unstable();
    outline
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CellBlock;

    #[test]
    fn a_box_of_wedges_keeps_its_twelve_sides_and_no_diagonal() {
        let mesh = Dataset::new(
            1,
            vec![
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [2.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [2.0, 0.0, 1.0],
                [2.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
            CellBlock {
                types: vec![13, 13].into(),
                offsets: vec![6, 12].into(),
                connectivity: vec![0, 1, 2, 4, 5, 6, 0, 2, 3, 4, 6, 7].into(),
            },
            Vec::new(),
        )
        .unwrap();
        let outline = model_outline(&mesh, 30.0);
        assert_eq!(outline.len(), 12);
        assert!(!outline.contains(&[0, 2]) && !outline.contains(&[4, 6]));
    }

    fn mesh(points: Vec<[f64; 3]>, cells: &[(u8, &[u64])]) -> Dataset {
        let mut end = 0;
        Dataset::new(
            1,
            points,
            CellBlock {
                types: cells.iter().map(|(kind, _)| *kind).collect(),
                offsets: cells
                    .iter()
                    .map(|(_, corners)| {
                        end += corners.len() as u64;
                        end
                    })
                    .collect(),
                connectivity: cells
                    .iter()
                    .flat_map(|(_, corners)| corners.iter().copied())
                    .collect(),
            },
            Vec::new(),
        )
        .unwrap()
    }

    #[test]
    fn a_flat_side_of_wedges_and_boxes_has_no_crease() {
        let layer = |z: f64| {
            [
                [0.0, 0.0, z],
                [1.0, 0.0, z],
                [1.0, 1.0, z],
                [0.0, 1.0, z],
                [2.0, 0.0, z],
                [2.0, 1.0, z],
            ]
        };
        let outline = model_outline(
            &mesh(
                [layer(0.0), layer(1.0)].concat(),
                &[
                    (12, &[0, 1, 2, 3, 6, 7, 8, 9]),
                    (13, &[1, 4, 5, 7, 10, 11]),
                    (13, &[1, 5, 2, 7, 11, 8]),
                ],
            ),
            30.0,
        );
        assert!(!outline.contains(&[1, 2]) && !outline.contains(&[7, 8]));
        assert_eq!(outline.len(), 16);
    }

    #[test]
    fn an_edge_where_two_boxes_touch_is_always_drawn() {
        let mut points = Vec::new();
        for z in [0.0, 1.0] {
            for y in [0.0, 1.0, 2.0] {
                for x in [0.0, 1.0, 2.0] {
                    points.push([x, y, z]);
                }
            }
        }
        for _ in 0..20 {
            let outline = model_outline(
                &mesh(
                    points.clone(),
                    &[
                        (12, &[0, 1, 4, 3, 9, 10, 13, 12]),
                        (12, &[4, 5, 8, 7, 13, 14, 17, 16]),
                    ],
                ),
                30.0,
            );
            assert!(outline.contains(&[4, 13]));
        }
    }
}
