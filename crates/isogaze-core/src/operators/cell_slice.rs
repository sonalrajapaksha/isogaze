use super::{
    HEX_EDGES, HEX_OUTWARD_FACES, OperatorError, Plane, SlicePolygon, SliceResult, Tolerance,
    VTK_HEXAHEDRON, dot, intersect_cell_with_signed_level, lookup_scalar_point_field, norm, sub,
    validate_plane,
};
use crate::{Association, Dataset};
use std::collections::HashSet;

const VTK_TETRA: u8 = 10;
const VTK_WEDGE: u8 = 13;
const VTK_PYRAMID: u8 = 14;
const RELATIVE_TOLERANCE: f64 = 1e-9;

struct CellShape {
    edges: &'static [[usize; 2]],
    faces: &'static [&'static [usize]],
}

const TETRA: CellShape = CellShape {
    edges: &[[0, 1], [1, 2], [2, 0], [0, 3], [1, 3], [2, 3]],
    faces: &[&[0, 2, 1], &[0, 1, 3], &[1, 2, 3], &[2, 0, 3]],
};

const HEXAHEDRON: CellShape = CellShape {
    edges: &HEX_EDGES,
    faces: &[
        &HEX_OUTWARD_FACES[0],
        &HEX_OUTWARD_FACES[1],
        &HEX_OUTWARD_FACES[2],
        &HEX_OUTWARD_FACES[3],
        &HEX_OUTWARD_FACES[4],
        &HEX_OUTWARD_FACES[5],
    ],
};

const WEDGE: CellShape = CellShape {
    edges: &[
        [0, 1],
        [1, 2],
        [2, 0],
        [3, 4],
        [4, 5],
        [5, 3],
        [0, 3],
        [1, 4],
        [2, 5],
    ],
    faces: &[
        &[0, 1, 2],
        &[3, 5, 4],
        &[0, 3, 4, 1],
        &[1, 4, 5, 2],
        &[2, 5, 3, 0],
    ],
};

const PYRAMID: CellShape = CellShape {
    edges: &[
        [0, 1],
        [1, 2],
        [2, 3],
        [3, 0],
        [0, 4],
        [1, 4],
        [2, 4],
        [3, 4],
    ],
    faces: &[
        &[0, 3, 2, 1],
        &[0, 1, 4],
        &[1, 2, 4],
        &[2, 3, 4],
        &[3, 0, 4],
    ],
};

fn cell_shape(cell_type: u8) -> Option<&'static CellShape> {
    match cell_type {
        VTK_TETRA => Some(&TETRA),
        VTK_HEXAHEDRON => Some(&HEXAHEDRON),
        VTK_WEDGE => Some(&WEDGE),
        VTK_PYRAMID => Some(&PYRAMID),
        _ => None,
    }
}

pub fn slice_cells(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
) -> Result<SliceResult, OperatorError> {
    let (unit_normal, normal_length) = validate_plane(plane)?;
    let field = lookup_scalar_point_field(dataset, scalar_point_field)?;
    let bounds = dataset
        .bounds()
        .ok_or_else(|| OperatorError::UnsupportedSliceMesh {
            reason: "the mesh has no finite points".into(),
        })?;
    let size = norm(sub(
        bounds.map(|[_, high]| high),
        bounds.map(|[low, _]| low),
    ));
    let tolerance = Tolerance {
        length: RELATIVE_TOLERANCE * size,
        area: (RELATIVE_TOLERANCE * size).powi(2),
    };
    let distances: Vec<f64> = dataset
        .points
        .iter()
        .map(|point| (dot(plane.normal, *point) - plane.offset) / normal_length)
        .collect();

    let mut slice = SliceResult {
        plane,
        unit_normal,
        field_name: field.name.clone(),
        source_association: field.association,
        source_dtype: field.values.dtype(),
        points: Vec::new(),
        values: Vec::new(),
        area: 0.0,
        polygons: Vec::new(),
    };
    let mut shared_faces = HashSet::new();
    let mut solid_cells = 0_usize;
    let mut start = 0_usize;
    for (cell_index, (&cell_type, &end)) in dataset
        .cells
        .types
        .iter()
        .zip(dataset.cells.offsets.iter())
        .enumerate()
    {
        let end = end as usize;
        let corners = &dataset.cells.connectivity[start..end];
        start = end;
        let Some(shape) = cell_shape(cell_type) else {
            continue;
        };
        solid_cells += 1;
        let cell_distances: Vec<f64> = corners
            .iter()
            .map(|&corner| distances[corner as usize])
            .collect();
        let reaches = |side: f64| {
            cell_distances
                .iter()
                .any(|distance| distance * side >= -tolerance.length)
        };
        if !reaches(1.0) || !reaches(-1.0) {
            continue;
        }
        let on_plane = shape.faces.iter().find(|face| {
            face.iter()
                .all(|&corner| cell_distances[corner].abs() <= tolerance.length)
        });
        if let Some(face) = on_plane {
            let mut key: Vec<u64> = face.iter().map(|&corner| corners[corner]).collect();
            key.sort_unstable();
            if !shared_faces.insert(key) {
                continue;
            }
        }
        let vertices: Vec<[f64; 3]> = corners
            .iter()
            .map(|&corner| dataset.points[corner as usize])
            .collect();
        let values = corners
            .iter()
            .map(|&corner| {
                field
                    .values
                    .value_f64(corner as usize)
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| OperatorError::NonFiniteFieldValue {
                        association: Association::Point,
                        name: field.name.clone(),
                        index: corner as usize,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let (points, values, area) = intersect_cell_with_signed_level(
            &vertices,
            &cell_distances,
            shape.edges,
            Some(&values),
            unit_normal,
            tolerance,
        );
        if points.len() >= 3 {
            slice.area += area;
            slice.points.extend_from_slice(&points);
            slice.values.extend_from_slice(&values);
            slice.polygons.push(SlicePolygon {
                cell_index,
                points,
                values,
                area,
            });
        }
    }
    if solid_cells == 0 {
        return Err(OperatorError::UnsupportedSliceMesh {
            reason:
                "a slice needs tetrahedra, hexahedra, wedges or pyramids, and the mesh has none"
                    .into(),
        });
    }
    Ok(slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CellBlock, Field, NumericBuffer};

    const CUBE: [[f64; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];

    fn linear(point: [f64; 3]) -> f64 {
        3.0 + 10.0 * point[0] - 4.0 * point[1] + 7.0 * point[2]
    }

    fn mesh(points: &[[f64; 3]], cells: &[(u8, &[u64])], size: f64) -> Dataset {
        let mut end = 0;
        Dataset::new(
            1,
            points.iter().map(|point| point.map(|c| c * size)).collect(),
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
            vec![Field {
                name: "speed".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(points.iter().map(|point| linear(*point)).collect()),
            }],
        )
        .unwrap()
    }

    fn cubes(size: f64) -> Vec<(&'static str, Dataset)> {
        let mut with_centre = CUBE.to_vec();
        with_centre.push([0.5; 3]);
        vec![
            (
                "wedges",
                mesh(
                    &CUBE,
                    &[(13, &[0, 1, 2, 4, 5, 6]), (13, &[0, 2, 3, 4, 6, 7])],
                    size,
                ),
            ),
            (
                "tetrahedra",
                mesh(
                    &CUBE,
                    &[
                        (10, &[0, 1, 2, 6]),
                        (10, &[0, 2, 3, 6]),
                        (10, &[0, 3, 7, 6]),
                        (10, &[0, 7, 4, 6]),
                        (10, &[0, 4, 5, 6]),
                        (10, &[0, 5, 1, 6]),
                    ],
                    size,
                ),
            ),
            (
                "pyramids",
                mesh(
                    &with_centre,
                    &[
                        (14, &[0, 1, 2, 3, 8]),
                        (14, &[4, 7, 6, 5, 8]),
                        (14, &[0, 4, 5, 1, 8]),
                        (14, &[3, 2, 6, 7, 8]),
                        (14, &[0, 3, 7, 4, 8]),
                        (14, &[1, 5, 6, 2, 8]),
                    ],
                    size,
                ),
            ),
            (
                "hexahedron",
                mesh(&CUBE, &[(12, &[0, 1, 2, 3, 4, 5, 6, 7])], size),
            ),
        ]
    }

    #[test]
    fn every_cell_shape_gives_the_whole_section_and_exact_linear_values() {
        let diagonal = 3.0_f64.sqrt() * 0.75;
        for size in [1e-6, 1.0, 1e3] {
            for (name, cube) in cubes(size) {
                for (normal, offset, area) in [
                    ([0.0, 0.0, 1.0], 0.3, 1.0),
                    ([0.0, 2.0, 0.0], 1.4, 1.0),
                    ([1.0, 1.0, 0.0], 1.0, 2.0_f64.sqrt()),
                    ([1.0, 1.0, 1.0], 1.5, diagonal),
                    ([0.0, 0.0, 1.0], 0.0, 1.0),
                    ([0.0, 0.0, 1.0], 1.0, 1.0),
                ] {
                    let plane = Plane {
                        normal,
                        offset: offset * size,
                    };
                    let slice = slice_cells(&cube, plane, "speed").unwrap();
                    let relative = slice.area / (area * size * size);
                    assert!(
                        (relative - 1.0).abs() < 1e-9,
                        "{name} {normal:?} {relative}"
                    );
                    for (point, value) in slice.points.iter().zip(&slice.values) {
                        assert!((dot(normal, *point) - plane.offset).abs() <= 1e-8 * size);
                        assert!((linear(point.map(|c| c / size)) - value).abs() < 1e-7);
                    }
                }
            }
        }
    }

    #[test]
    fn a_plane_outside_the_mesh_gives_an_empty_slice() {
        for (_, cube) in cubes(1.0) {
            let plane = Plane {
                normal: [1.0, 0.0, 0.0],
                offset: 1.5,
            };
            assert!(slice_cells(&cube, plane, "speed").unwrap().is_empty());
        }
    }

    #[test]
    fn a_mesh_without_solid_cells_is_refused() {
        let surface = mesh(&CUBE, &[(9, &[0, 1, 2, 3])], 1.0);
        let plane = Plane {
            normal: [1.0, 0.0, 0.0],
            offset: 0.5,
        };
        assert!(matches!(
            slice_cells(&surface, plane, "speed"),
            Err(OperatorError::UnsupportedSliceMesh { .. })
        ));
    }
}
