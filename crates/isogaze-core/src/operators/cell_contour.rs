use super::{
    ContourPolygon, ContourResult, OperatorError, add,
    cell_shape::solid_cells,
    contour_scalar_field, cross,
    curved::needs_straight_cells,
    derived::{Blend, DerivedMesh},
    dot, finite_value, lerp3, lookup_scalar_point_field, norm, scale, sub,
};
use crate::Dataset;
use std::collections::HashSet;

#[derive(Clone, Copy)]
struct Corner {
    id: u64,
    position: [f64; 3],
    value: f64,
}

pub fn contour_cells(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
) -> Result<ContourResult, OperatorError> {
    contour_cells_into(
        dataset,
        scalar_point_field,
        isovalue,
        &mut DerivedMesh::default(),
    )
}

pub(super) fn contour_cells_into(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
    mesh: &mut DerivedMesh,
) -> Result<ContourResult, OperatorError> {
    if !isovalue.is_finite() {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "isovalue",
        });
    }
    needs_straight_cells(dataset)?;
    let field = contour_scalar_field(dataset, scalar_point_field)?;
    let mut polygons = Vec::new();
    let mut shared_faces = HashSet::new();
    let mut range: Option<(f64, f64)> = None;
    for (cell_index, shape, ids) in solid_cells(&dataset.cells) {
        let corners = ids
            .iter()
            .map(|&id| {
                Ok(Corner {
                    id,
                    position: dataset.points[id as usize],
                    value: finite_value(field, id)?,
                })
            })
            .collect::<Result<Vec<_>, OperatorError>>()?;
        let mut above = false;
        let mut below = false;
        for corner in &corners {
            let (low, high) = range.unwrap_or((corner.value, corner.value));
            range = Some((low.min(corner.value), high.max(corner.value)));
            above |= corner.value >= isovalue;
            below |= corner.value <= isovalue;
        }
        if above && below {
            for tetrahedron in tetrahedra(&corners, |corner| corner.id, shape.faces) {
                let face = face_on_surface(&tetrahedron, isovalue);
                if face.is_some_and(|face| shared_faces.contains(&face)) {
                    continue;
                }
                if let Some((polygon, blends)) = cross_section(cell_index, tetrahedron, isovalue) {
                    mesh.polygon(blends, cell_index);
                    polygons.push(polygon);
                    shared_faces.extend(face);
                }
            }
        }
    }
    let (low, high) = range.ok_or(OperatorError::NoSolidCells)?;
    if low == high {
        return Err(OperatorError::DegenerateConstantField {
            name: field.name.clone(),
        });
    }
    let (gradient, unit_normal) = polygons
        .first()
        .map_or(([0.0; 3], [0.0; 3]), |first: &ContourPolygon| {
            (first.gradient, first.unit_normal)
        });
    Ok(ContourResult {
        field_name: field.name.clone(),
        source_association: field.association,
        source_dtype: field.values.dtype(),
        isovalue,
        gradient,
        unit_normal,
        points: polygons
            .iter()
            .flat_map(|polygon| polygon.points.iter().copied())
            .collect(),
        area: polygons.iter().map(|polygon| polygon.area).sum(),
        polygons,
        approximation: None,
    })
}

pub(crate) fn contour_pieces(dataset: &Dataset, field: &str, isovalue: f64) -> u64 {
    let field = lookup_scalar_point_field(dataset, field).ok();
    solid_cells(&dataset.cells)
        .filter(|(_, _, ids)| {
            let Some(field) = field else {
                return true;
            };
            let reaches = |side: f64| {
                ids.iter().any(|&id| {
                    field
                        .values
                        .value_f64(id as usize)
                        .is_some_and(|value| (value - isovalue) * side >= 0.0)
                })
            };
            reaches(1.0) && reaches(-1.0)
        })
        .map(|(_, _, ids)| tetrahedron_count(ids.len()))
        .sum()
}

pub(crate) fn tetrahedron_count(corners: usize) -> u64 {
    match corners {
        4 => 1,
        5 => 2,
        6 => 3,
        _ => 6,
    }
}

pub(super) fn tetrahedra<'a, T: Copy>(
    corners: &'a [T],
    id: impl Fn(&T) -> u64 + Copy + 'a,
    faces: &'static [&'static [usize]],
) -> impl Iterator<Item = [T; 4]> + 'a {
    let apex = corners
        .iter()
        .copied()
        .min_by_key(|corner| id(corner))
        .expect("a solid cell has corners");
    faces
        .iter()
        .filter(move |face| face.iter().all(|&index| id(&corners[index]) != id(&apex)))
        .flat_map(move |face| {
            let first = face
                .iter()
                .enumerate()
                .min_by_key(|&(_, &index)| id(&corners[index]))
                .map_or(0, |(position, _)| position);
            let around = move |step: usize| corners[face[(first + step) % face.len()]];
            (2..face.len()).map(move |last| [apex, around(0), around(last - 1), around(last)])
        })
}

fn face_on_surface(tetrahedron: &[Corner; 4], isovalue: f64) -> Option<[u64; 3]> {
    let mut face = [0; 3];
    let mut count = 0;
    for corner in tetrahedron.iter().filter(|corner| corner.value == isovalue) {
        *face.get_mut(count)? = corner.id;
        count += 1;
    }
    face.sort_unstable();
    (count == 3).then_some(face)
}

fn cross_section(
    cell_index: usize,
    tetrahedron: [Corner; 4],
    isovalue: f64,
) -> Option<(ContourPolygon, Vec<Blend>)> {
    let touches_from_above = face_on_surface(&tetrahedron, isovalue).is_some()
        && tetrahedron.iter().any(|corner| corner.value > isovalue);
    let (above, below): (Vec<Corner>, Vec<Corner>) = tetrahedron.into_iter().partition(|corner| {
        corner.value > isovalue || (corner.value == isovalue && !touches_from_above)
    });
    let mut blends = match (above.as_slice(), below.as_slice()) {
        ([one], others) | (others, [one]) => others
            .iter()
            .map(|other| crossing(*one, *other, isovalue))
            .collect(),
        ([a, b], [c, d]) => [(a, c), (a, d), (b, d), (b, c)]
            .map(|(from, to)| crossing(*from, *to, isovalue))
            .to_vec(),
        _ => return None,
    };
    let mut points: Vec<_> = blends
        .iter()
        .map(|blend: &Blend| {
            let [from, to] = blend.ends.map(|end| {
                tetrahedron
                    .iter()
                    .find(|corner| corner.id == end)
                    .map_or([0.0; 3], |corner| corner.position)
            });
            lerp3(from, to, blend.share)
        })
        .collect();
    let mean = |corners: &[Corner]| {
        let sum = corners
            .iter()
            .fold([0.0; 3], |sum, corner| add(sum, corner.position));
        scale(sum, 1.0 / corners.len() as f64)
    };
    let upward = sub(mean(&above), mean(&below));
    let mut doubled_area = (2..points.len()).fold([0.0; 3], |sum, last| {
        add(
            sum,
            cross(
                sub(points[last - 1], points[0]),
                sub(points[last], points[0]),
            ),
        )
    });
    if dot(doubled_area, upward) < 0.0 {
        points.reverse();
        blends.reverse();
        doubled_area = scale(doubled_area, -1.0);
    }
    let length = norm(doubled_area);
    (length > 0.0).then(|| {
        let polygon = ContourPolygon {
            cell_index,
            points,
            area: 0.5 * length,
            gradient: gradient(&tetrahedron).unwrap_or_default(),
            unit_normal: scale(doubled_area, 1.0 / length),
        };
        (polygon, blends)
    })
}

fn crossing(a: Corner, b: Corner, isovalue: f64) -> Blend {
    let (from, to) = if a.id < b.id { (a, b) } else { (b, a) };
    let share = (isovalue - from.value) / (to.value - from.value);
    Blend::between(from.id, to.id, share)
}

fn gradient([origin, a, b, c]: &[Corner; 4]) -> Option<[f64; 3]> {
    let [u, v, w] = [a, b, c].map(|corner| sub(corner.position, origin.position));
    let volume = dot(u, cross(v, w));
    let rise = [(a, cross(v, w)), (b, cross(w, u)), (c, cross(u, v))]
        .into_iter()
        .fold([0.0; 3], |sum, (corner, area)| {
            add(sum, scale(area, corner.value - origin.value))
        });
    let gradient = scale(rise, 1.0 / volume);
    gradient
        .iter()
        .all(|part| part.is_finite())
        .then_some(gradient)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Association, CellBlock, Field, NumericBuffer,
        execution::estimate_graph_peak_bytes,
        graph::{GraphRevision, Node, NodeId, Operation},
    };
    use std::collections::HashMap;

    fn grid(kind: u8, across: usize, size: f64, value: impl Fn([f64; 3]) -> f64) -> Dataset {
        let side = across + 1;
        let id = |x: usize, y: usize, z: usize| (x + side * (y + side * z)) as u64;
        let mut points = Vec::new();
        for z in 0..side {
            for y in 0..side {
                for x in 0..side {
                    points.push([x, y, z].map(|part| size * part as f64 / across as f64));
                }
            }
        }
        let mut cells: Vec<Vec<u64>> = Vec::new();
        for z in 0..across {
            for y in 0..across {
                for x in 0..across {
                    let c = [
                        id(x, y, z),
                        id(x + 1, y, z),
                        id(x + 1, y + 1, z),
                        id(x, y + 1, z),
                        id(x, y, z + 1),
                        id(x + 1, y, z + 1),
                        id(x + 1, y + 1, z + 1),
                        id(x, y + 1, z + 1),
                    ];
                    let pick = |indices: &[usize]| indices.iter().map(|&i| c[i]).collect();
                    match kind {
                        10 => cells.extend(
                            [
                                [0, 1, 2, 6],
                                [0, 2, 3, 6],
                                [0, 3, 7, 6],
                                [0, 7, 4, 6],
                                [0, 4, 5, 6],
                                [0, 5, 1, 6],
                            ]
                            .map(|corners| pick(&corners)),
                        ),
                        12 => cells.push(pick(&[0, 1, 2, 3, 4, 5, 6, 7])),
                        13 => {
                            cells.extend([[0, 1, 2, 4, 5, 6], [0, 2, 3, 4, 6, 7]].map(|w| pick(&w)))
                        }
                        _ => {
                            let center = points.len() as u64;
                            points.push(
                                [x, y, z].map(|part| size * (part as f64 + 0.5) / across as f64),
                            );
                            cells.extend(
                                [
                                    [0, 1, 2, 3],
                                    [4, 7, 6, 5],
                                    [0, 4, 5, 1],
                                    [1, 5, 6, 2],
                                    [2, 6, 7, 3],
                                    [3, 7, 4, 0],
                                ]
                                .map(|base| {
                                    let mut pyramid: Vec<u64> = pick(&base);
                                    pyramid.push(center);
                                    pyramid
                                }),
                            );
                        }
                    }
                }
            }
        }
        let values: Vec<f64> = points.iter().map(|&point| value(point)).collect();
        let mut end = 0;
        let offsets: Vec<u64> = cells
            .iter()
            .map(|cell| {
                end += cell.len() as u64;
                end
            })
            .collect();
        Dataset::new(
            1,
            points,
            CellBlock {
                types: vec![kind; cells.len()].into(),
                offsets: offsets.into(),
                connectivity: cells.concat().into(),
            },
            vec![Field {
                name: "f".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(values.into()),
            }],
        )
        .unwrap()
    }

    type Edge = [[f64; 3]; 2];

    fn open_edges(contour: &ContourResult) -> Vec<Edge> {
        let mut edges: HashMap<[[u64; 3]; 2], (i32, Edge)> = HashMap::new();
        for polygon in &contour.polygons {
            let count = polygon.points.len();
            for index in 0..count {
                let edge = [polygon.points[index], polygon.points[(index + 1) % count]];
                let bits = edge.map(|point| point.map(|part| (part + 0.0).to_bits()));
                if bits[0] == bits[1] {
                    continue;
                }
                let (key, turn) = if bits[0] < bits[1] {
                    (bits, 1)
                } else {
                    ([bits[1], bits[0]], -1)
                };
                edges.entry(key).or_insert((0, edge)).0 += turn;
            }
        }
        edges
            .into_values()
            .filter_map(|(turns, edge)| (turns != 0).then_some(edge))
            .collect()
    }

    const KINDS: [u8; 4] = [10, 12, 13, 14];

    #[test]
    fn a_linear_field_gives_the_exact_plane_in_every_cell_shape_and_size() {
        for kind in KINDS {
            for size in [1e-6, 1.0, 1e3] {
                for share in [0.3, 0.5] {
                    let mesh = grid(kind, 4, size, |point| 7.0 * point[0] / size);
                    let contour = contour_cells(&mesh, "f", 7.0 * share).unwrap();
                    assert!((contour.area / (size * size) - 1.0).abs() < 1e-9, "{kind}");
                    for polygon in &contour.polygons {
                        assert!((polygon.unit_normal[0] - 1.0).abs() < 1e-9);
                        assert!((polygon.gradient[0] * size - 7.0).abs() < 1e-6);
                    }
                    for point in &contour.points {
                        assert!((point[0] / size - share).abs() < 1e-12);
                    }
                }
            }
        }
    }

    #[test]
    fn a_sphere_is_closed_and_its_area_approaches_the_exact_value() {
        let radius = 0.31;
        let exact = 4.0 * std::f64::consts::PI * radius * radius;
        for kind in KINDS {
            let error = |across| {
                let mesh = grid(kind, across, 1.0, |point| norm(sub(point, [0.5; 3])));
                let contour = contour_cells(&mesh, "f", radius).unwrap();
                assert_eq!(open_edges(&contour), Vec::<Edge>::new(), "{kind}");
                (contour.area / exact - 1.0).abs()
            };
            let (coarse, fine) = (error(8), error(16));
            assert!(
                fine < 0.02 && fine < coarse / 2.0,
                "{kind}: {coarse} {fine}"
            );
        }
    }

    #[test]
    fn a_surface_ends_only_at_the_boundary_of_the_mesh() {
        for kind in KINDS {
            let mesh = grid(kind, 5, 1.0, |[x, y, z]| (3.0 * x).sin() + y * z);
            let contour = contour_cells(&mesh, "f", 0.8).unwrap();
            let edges = open_edges(&contour);
            assert!(!edges.is_empty());
            for [a, b] in edges {
                assert!(
                    (0..3).any(|axis| [0.0, 1.0]
                        .iter()
                        .any(|side| a[axis] == *side && b[axis] == *side)),
                    "{kind}: {a:?} {b:?}"
                );
            }
        }
    }

    #[test]
    fn a_value_outside_the_field_gives_an_empty_contour() {
        let mesh = grid(13, 2, 1.0, |point| point[0]);
        assert!(contour_cells(&mesh, "f", 9.0).unwrap().is_empty());
    }

    #[test]
    fn constant_fields_and_meshes_without_solid_cells_are_refused() {
        assert_eq!(
            contour_cells(&grid(13, 2, 1.0, |_| 4.0), "f", 4.0),
            Err(OperatorError::DegenerateConstantField { name: "f".into() })
        );
        let mut mesh = grid(10, 1, 1.0, |point| point[0]);
        mesh.cells.types = vec![9; mesh.cells.types.len()].into();
        assert_eq!(
            contour_cells(&mesh, "f", 0.5),
            Err(OperatorError::NoSolidCells)
        );
    }

    #[test]
    fn a_ridge_or_a_valley_between_cells_counts_once() {
        for kind in KINDS {
            for sign in [-1.0, 1.0] {
                let mesh = grid(kind, 4, 1.0, |point| sign * (point[0] - 0.5).abs());
                let contour = contour_cells(&mesh, "f", 0.0).unwrap();
                assert!(
                    (contour.area - 1.0).abs() < 1e-12,
                    "{kind} {}",
                    contour.area
                );
            }
            let mesh = grid(kind, 4, 1.0, |point| point[0]);
            for side in [0.0, 0.25, 1.0] {
                let contour = contour_cells(&mesh, "f", side).unwrap();
                assert!((contour.area - 1.0).abs() < 1e-12, "{kind} {side}");
            }
        }
    }

    #[test]
    fn a_flat_tetrahedron_joins_neighbours_with_different_diagonals() {
        let mut mesh = grid(10, 1, 1.0, |_| 0.0);
        mesh.points = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ]
        .into();
        mesh.cells = CellBlock {
            types: vec![10].into(),
            offsets: vec![4].into(),
            connectivity: vec![0, 1, 2, 3].into(),
        };
        mesh.fields = vec![Field {
            name: "f".into(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F64(vec![1.0, -1.0, 1.0, -1.0].into()),
        }]
        .into();
        let contour = contour_cells(&mesh, "f", 0.0).unwrap();
        assert!((contour.area - 0.5).abs() < 1e-12);
        assert_eq!(contour.polygons[0].gradient, [0.0; 3]);
    }

    #[test]
    fn the_memory_estimate_covers_a_field_that_crosses_every_cell() {
        for kind in KINDS {
            let mesh = grid(kind, 6, 1.0, |[x, y, z]| {
                (((x + y + z) * 6.0).round() as i64 % 2) as f64
            });
            let contour = contour_cells(&mesh, "f", 0.5).unwrap();
            let held: usize = contour.points.capacity() * size_of::<[f64; 3]>()
                + contour.polygons.capacity() * size_of::<ContourPolygon>()
                + contour
                    .polygons
                    .iter()
                    .map(|polygon| polygon.points.capacity() * size_of::<[f64; 3]>())
                    .sum::<usize>();
            let graph = |value| {
                let node = |id, operation, inputs| Node {
                    id: NodeId(id),
                    operation,
                    inputs,
                };
                let contour = Operation::Contour {
                    field: "f".into(),
                    value,
                };
                GraphRevision::build(
                    1,
                    vec![
                        node(1, Operation::Source { generation: 1 }, vec![]),
                        node(2, contour, vec![NodeId(1)]),
                    ],
                )
                .unwrap()
            };
            let least = estimate_graph_peak_bytes(&graph(9.0), &mesh);
            let estimate = estimate_graph_peak_bytes(&graph(0.5), &mesh) - least;
            assert!(held as u64 <= estimate, "{kind}: {held} {estimate}");
            assert_eq!(contour_pieces(&mesh, "f", 9.0), 0);
        }
    }
}
