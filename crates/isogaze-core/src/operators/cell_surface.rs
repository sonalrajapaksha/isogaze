use super::{
    OperatorError, SurfaceFace, SurfaceResult, add,
    cell_shape::{cell_shape, solid_cells},
    cross,
    curved::{cell_points, curved_element, refuse_turned},
    derived::{cell_corners, empty_like, with_used_points},
    dot,
    flat_section::{Dimension, cell_dimension, dimension, quad_halves},
    norm,
    quadrature::sample_curved,
    scale, sub,
};
use crate::{
    Dataset,
    graph::CancellationToken,
    shape::{Element, element},
};
use std::collections::{HashMap, HashSet};

const NO_POINT: u64 = u64::MAX;
const INSIDE_EVERY_SOLID: [f64; 3] = [0.25; 3];

type FaceKey = [u64; 4];

#[derive(Clone, Copy)]
struct OwnedFace {
    corners: [u64; 4],
    cell: usize,
    position: usize,
    center: [f64; 3],
}

impl OwnedFace {
    fn corners(&self) -> &[u64] {
        &self.corners[..if self.corners[3] == NO_POINT { 3 } else { 4 }]
    }

    fn triangle(self, [a, b, c]: [u64; 3]) -> Self {
        Self {
            corners: [a, b, c, NO_POINT],
            ..self
        }
    }
}

fn face_key(corners: &[u64]) -> FaceKey {
    let mut key = [NO_POINT; 4];
    key[..corners.len()].copy_from_slice(corners);
    key.sort_unstable();
    key
}

fn face_corners(face: &[usize], ids: &[u64]) -> [u64; 4] {
    let mut corners = [NO_POINT; 4];
    for (corner, &local) in corners.iter_mut().zip(face) {
        *corner = ids[local];
    }
    corners
}

pub fn extract_surface(dataset: &Dataset) -> Result<(SurfaceResult, Dataset), OperatorError> {
    extract_surface_until(dataset, &CancellationToken::default())
}

pub(crate) fn extract_surface_until(
    dataset: &Dataset,
    stop: &CancellationToken,
) -> Result<(SurfaceResult, Dataset), OperatorError> {
    match dimension(dataset) {
        None => {
            let result = SurfaceResult {
                source_cell_index: 0,
                faces: Vec::new(),
                total_area: 0.0,
            };
            return Ok((result, empty_like(dataset)?));
        }
        Some(Dimension::Points | Dimension::Lines) => return Err(OperatorError::NoSurface),
        Some(Dimension::Surfaces | Dimension::Solids) => {}
    }
    let boundary = boundary_faces(dataset);
    let shown = boundary.iter().map(|face| face.cell).chain(
        (0..dataset.cells.types.len())
            .filter(|&cell| cell_dimension(dataset.cells.types[cell]) == Dimension::Surfaces),
    );
    refuse_turned(dataset, shown, stop)?;
    let on_boundary: HashSet<FaceKey> = boundary
        .iter()
        .map(|face| face_key(face.corners()))
        .collect();
    let shells = dataset
        .cells
        .types
        .iter()
        .enumerate()
        .filter(|&(_, &kind)| cell_dimension(kind) == Dimension::Surfaces)
        .filter_map(|(cell, _)| {
            let nodes = cell_corners(&dataset.cells, cell);
            let corners = element(dataset.cells.types[cell])
                .map_or(nodes, |element| &nodes[..element.corners]);
            (!on_boundary.contains(&face_key(corners))).then_some((nodes, cell))
        });

    let mut faces = Vec::with_capacity(boundary.len());
    let mut types = Vec::with_capacity(boundary.len());
    let mut offsets = Vec::with_capacity(boundary.len());
    let mut connectivity = Vec::new();
    let mut source_cells = Vec::with_capacity(boundary.len());
    let mut total_area = 0.0;
    let mut add_ring = |ring: Vec<u64>, face: SurfaceFace, cell: usize| {
        total_area += face.area;
        faces.push(face);
        types.push(Element::face_type(ring.len()));
        connectivity.extend(ring);
        offsets.push(connectivity.len() as u64);
        source_cells.push(cell);
    };
    let mut add_face = |corners: &[u64], cell: usize, center: Option<[f64; 3]>| {
        let mut ring = corners.to_vec();
        if ring.len() > 4 {
            let face = measured_curve(dataset, &ring);
            if face.area > 0.0 {
                add_ring(ring, face, cell);
            }
            return;
        }
        let mut face = measured(dataset, &ring);
        if face.area == 0.0 {
            return;
        }
        if center
            .is_some_and(|center| dot(face.outward_normal, sub(face.vertices[0], center)) < 0.0)
        {
            ring.reverse();
            face = measured(dataset, &ring);
        }
        add_ring(ring, face, cell);
    };
    for face in &boundary {
        if let Some(element) = curved_element(dataset.cells.types[face.cell]) {
            let ids = cell_corners(&dataset.cells, face.cell);
            let ring = outward_ring(dataset, element, ids, element.faces[face.position]);
            add_face(&ring, face.cell, None);
            continue;
        }
        add_face(face.corners(), face.cell, Some(face.center));
    }
    for (corners, cell) in shells {
        add_face(corners, cell, None);
    }
    let surface = with_used_points(dataset, types, offsets, connectivity, &source_cells)?;
    Ok((
        SurfaceResult {
            source_cell_index: 0,
            faces,
            total_area,
        },
        surface,
    ))
}

fn boundary_faces(dataset: &Dataset) -> Vec<OwnedFace> {
    let mut unpaired: HashMap<FaceKey, (usize, u8)> = HashMap::new();
    for (cell, shape, ids) in solid_cells(&dataset.cells) {
        for (position, face) in (0_u8..).zip(shape.faces) {
            let face = Element::face_corners(face);
            let key = face_key(&face_corners(face, ids)[..face.len()]);
            if unpaired.remove(&key).is_none() {
                unpaired.insert(key, (cell, position));
            }
        }
    }
    let mut open: HashMap<FaceKey, OwnedFace> = unpaired
        .into_iter()
        .filter_map(|(key, (cell, position))| {
            let ids = cell_corners(&dataset.cells, cell);
            let shape = cell_shape(dataset.cells.types[cell])?;
            let sum = ids
                .iter()
                .fold([0.0; 3], |sum, &id| add(sum, dataset.points[id as usize]));
            let face = OwnedFace {
                corners: face_corners(
                    Element::face_corners(shape.faces[usize::from(position)]),
                    ids,
                ),
                cell,
                position: usize::from(position),
                center: scale(sum, 1.0 / ids.len() as f64),
            };
            Some((key, face))
        })
        .collect();
    let quads: Vec<FaceKey> = open
        .iter()
        .filter(|(_, face)| curved_element(dataset.cells.types[face.cell]).is_none())
        .filter_map(|(key, face)| (face.corners().len() == 4).then_some(*key))
        .collect();
    let mut halves = Vec::new();
    if quads.len() < open.len() {
        for key in quads {
            let face = open[&key];
            let [a, b, c, d] = face.corners;
            let matched = [quad_halves(&face.corners), other_halves([a, b, c, d])]
                .into_iter()
                .find(|split| split.iter().any(|half| open.contains_key(&face_key(half))));
            if let Some(split) = matched {
                open.remove(&key);
                for half in split {
                    if open.remove(&face_key(&half)).is_none() {
                        halves.push(face.triangle(half));
                    }
                }
            }
        }
    }
    let mut boundary: Vec<OwnedFace> = open.into_values().chain(halves).collect();
    boundary.sort_unstable_by_key(|face| (face.cell, face.position, face.corners));
    boundary
}

fn other_halves(corners: [u64; 4]) -> [[u64; 3]; 2] {
    let [[first, second, third], [_, _, fourth]] = quad_halves(&corners);
    [[second, third, fourth], [second, fourth, first]]
}

fn outward_ring(dataset: &Dataset, element: &Element, ids: &[u64], face: &[usize]) -> Vec<u64> {
    let mut ring: Vec<u64> = face.iter().map(|&node| ids[node]).collect();
    let [a, b, c] = element.tangents(&cell_points(dataset, ids), INSIDE_EVERY_SOLID);
    if dot(cross(a, b), c) < 0.0 {
        let corners = Element::face_corners(face).len();
        ring[1..corners].reverse();
        ring[corners..2 * corners].reverse();
    }
    ring
}

fn measured_curve(dataset: &Dataset, ring: &[u64]) -> SurfaceFace {
    let mut area = 0.0;
    let mut direction = [0.0; 3];
    if let Some(element) = curved_element(Element::face_type(ring.len())) {
        sample_curved(
            element,
            ring,
            |id| dataset.points[id as usize],
            |sample| {
                area += sample.size;
                direction = add(direction, sample.area_vector);
            },
        );
    }
    let corners = if ring.len() == 6 { 3 } else { 4 };
    let point_indices: [usize; 4] =
        std::array::from_fn(|index| ring[index.min(corners - 1)] as usize);
    let length = norm(direction);
    SurfaceFace {
        point_indices,
        vertices: point_indices.map(|index| dataset.points[index]),
        outward_normal: if length > 0.0 {
            scale(direction, 1.0 / length)
        } else {
            [0.0; 3]
        },
        area,
    }
}

fn measured(dataset: &Dataset, ring: &[u64]) -> SurfaceFace {
    let last = ring[ring.len() - 1];
    let point_indices: [usize; 4] =
        std::array::from_fn(|index| ring.get(index).copied().unwrap_or(last) as usize);
    let vertices = point_indices.map(|index| dataset.points[index]);
    let doubled = |[a, b, c]: [u64; 3]| {
        let [a, b, c] = [a, b, c].map(|id| dataset.points[id as usize]);
        cross(sub(b, a), sub(c, a))
    };
    let (area, direction) = if ring.len() == 3 {
        let area = doubled([ring[0], ring[1], ring[2]]);
        (0.5 * norm(area), area)
    } else {
        let [one, other] = quad_halves(ring).map(doubled);
        (0.5 * (norm(one) + norm(other)), add(one, other))
    };
    let length = norm(direction);
    SurfaceFace {
        point_indices,
        vertices,
        outward_normal: if length > 0.0 {
            scale(direction, 1.0 / length)
        } else {
            [0.0; 3]
        },
        area,
    }
}
