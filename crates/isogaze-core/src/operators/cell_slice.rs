use super::{
    OperatorError, Plane, SlicePolygon, SliceResult, Tolerance, add_section,
    cell_shape::solid_cells, derived::DerivedMesh, dot, finite_value,
    intersect_cell_with_signed_level, lookup_scalar_point_field, norm, sub, validate_plane,
};
use crate::Dataset;
use std::collections::HashSet;

const RELATIVE_TOLERANCE: f64 = 1e-9;

pub fn slice_cells(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
) -> Result<SliceResult, OperatorError> {
    slice_cells_into(
        dataset,
        plane,
        scalar_point_field,
        &mut DerivedMesh::default(),
    )
}

pub(super) fn plane_distances(
    dataset: &Dataset,
    plane: Plane,
) -> Result<(Vec<f64>, Tolerance), OperatorError> {
    let (_, normal_length) = validate_plane(plane)?;
    let bounds = dataset.bounds().ok_or(OperatorError::NoSolidCells)?;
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
    Ok((distances, tolerance))
}

pub(crate) fn sliced_cells(dataset: &Dataset, plane: Plane) -> u64 {
    let Ok((distances, tolerance)) = plane_distances(dataset, plane) else {
        return 0;
    };
    solid_cells(&dataset.cells)
        .filter(|(_, _, corners)| {
            let reaches = |side: f64| {
                corners
                    .iter()
                    .any(|&corner| distances[corner as usize] * side >= -tolerance.length)
            };
            reaches(1.0) && reaches(-1.0)
        })
        .count() as u64
}

pub(super) fn slice_cells_into(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
    mesh: &mut DerivedMesh,
) -> Result<SliceResult, OperatorError> {
    let (unit_normal, _) = validate_plane(plane)?;
    let field = lookup_scalar_point_field(dataset, scalar_point_field)?;
    let (distances, tolerance) = plane_distances(dataset, plane)?;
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
    let mut found_solid_cell = false;
    for (cell_index, shape, corners) in solid_cells(&dataset.cells) {
        found_solid_cell = true;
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
            .map(|&corner| finite_value(field, corner))
            .collect::<Result<Vec<_>, _>>()?;
        let (hits, area) = intersect_cell_with_signed_level(
            &vertices,
            &cell_distances,
            shape.edges,
            Some(&values),
            unit_normal,
            tolerance,
        );
        if hits.len() >= 3 {
            add_section(mesh, &hits, corners, cell_index);
            let points: Vec<_> = hits.iter().map(|hit| hit.position).collect();
            let values: Vec<_> = hits.iter().map(|hit| hit.value).collect();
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
    if !found_solid_cell {
        return Err(OperatorError::NoSolidCells);
    }
    Ok(slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Association, CellBlock, Field, NumericBuffer};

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
            Err(OperatorError::NoSolidCells)
        ));
    }
}
