use crate::{
    ColorDomain, ColorTransfer, EdgeKind, RenderEdge, RenderPoint, RenderTri, VectorDisplay,
    average_point_scalar, cell_display_scalar,
    curved::{self, EdgeKey, Pattern, Weights, edge_key},
    outer_faces::{corners_of, face_corners, faces_of, outer_faces},
    pieces::{SidesInside, without_halved_faces},
    shaded_triangle,
};
use isogaze_core::{
    Association, Dataset, Field,
    graph::CancellationToken,
    shape::{self, Element},
};
use std::collections::{HashMap, HashSet};

pub(crate) const PLAIN_COLOR: [u8; 3] = [155, 175, 198];
pub(crate) const MESH_EDGE: [u8; 3] = [32, 38, 48];
const NOT_USED: u32 = u32::MAX;
const NOT_A_NODE: u64 = u64::MAX;
const ROUGH_BOXES_PER_SIDE: f64 = 256.0;
const LINE_LEVEL: u32 = 3;
const CELLS_BETWEEN_CHECKS: usize = 1 << 14;

#[derive(Clone, Copy)]
pub(crate) enum Coloring<'a> {
    Solid([u8; 3]),
    Field {
        field: &'a Field,
        display: VectorDisplay,
        colors: &'a ColorTransfer,
        domain: ColorDomain,
    },
}

impl Coloring<'_> {
    fn cell(&self, cell: usize, corners: &[u64]) -> [u8; 3] {
        match *self {
            Self::Solid(color) => color,
            Self::Field {
                field,
                display,
                colors,
                domain,
            } => colors.lookup(cell_display_scalar(field, cell, corners, display), domain),
        }
    }

    pub(crate) fn face(&self, cell: usize, corners: &[u64], face: &[u64]) -> [u8; 3] {
        match *self {
            Self::Field {
                field,
                display,
                colors,
                domain,
            } if field.association == Association::Point => {
                colors.lookup(average_point_scalar(field, face, display), domain)
            }
            _ => self.cell(cell, corners),
        }
    }

    pub(crate) fn at(
        &self,
        cell: usize,
        corners: &[u64],
        nodes: &[u64],
        weights: &Weights,
    ) -> [u8; 3] {
        match *self {
            Self::Field {
                field,
                display,
                colors,
                domain,
            } if field.association == Association::Point => {
                let value = curved::scalar(field, nodes, weights, display);
                colors.lookup(value, colors.domain_between_nodes(domain))
            }
            _ => self.cell(cell, corners),
        }
    }
}

#[derive(Default)]
pub(crate) struct Mesh {
    pub(crate) vertices: Vec<[f32; 3]>,
    pub(crate) triangles: Vec<RenderTri>,
    pub(crate) edges: Vec<RenderEdge>,
    pub(crate) points: Vec<RenderPoint>,
}

#[derive(Default)]
struct Boxes {
    size: f64,
    vertex_in: HashMap<[u32; 3], u32>,
    triangles: HashSet<[u32; 3]>,
}

impl Boxes {
    fn at(&self, position: [f64; 3]) -> [u32; 3] {
        position.map(|part| {
            (part / self.size + ROUGH_BOXES_PER_SIDE / 2.0).clamp(0.0, ROUGH_BOXES_PER_SIDE - 1.0)
                as u32
        })
    }

    fn accepts(&mut self, mut corners: [u32; 3]) -> bool {
        corners.sort_unstable();
        corners[0] != corners[1] && corners[1] != corners[2] && self.triangles.insert(corners)
    }
}

struct UsedPoints<'a> {
    boxes: Option<Boxes>,
    dataset: &'a Dataset,
    origin: [f64; 3],
    vertex_of: Vec<u32>,
    on_sides: HashMap<EdgeKey, u32>,
}

impl UsedPoints<'_> {
    fn vertex(&mut self, point: u64, mesh: &mut Mesh) -> u32 {
        let known = &mut self.vertex_of[point as usize];
        if *known == NOT_USED {
            let position = self.dataset.points[point as usize];
            let next = mesh.vertices.len() as u32;
            if let Some(boxes) = &mut self.boxes {
                let at = boxes.at(std::array::from_fn(|axis| {
                    position[axis] - self.origin[axis]
                }));
                *known = *boxes.vertex_in.entry(at).or_insert(next);
                if *known != next {
                    return *known;
                }
            }
            *known = next;
            mesh.vertices.push(std::array::from_fn(|axis| {
                (position[axis] - self.origin[axis]) as f32
            }));
            mesh.points.push(RenderPoint {
                vertex: *known,
                color: PLAIN_COLOR,
                opacity: u8::MAX,
                layer: 0,
                source_cell_id: 0,
            });
        }
        *known
    }

    fn curved_vertex(
        &mut self,
        nodes: &[u64],
        weights: &Weights,
        is_on_a_side: bool,
        mesh: &mut Mesh,
    ) -> u32 {
        let next = mesh.vertices.len() as u32;
        if is_on_a_side {
            let vertex = *self
                .on_sides
                .entry(edge_key(nodes, weights))
                .or_insert(next);
            if vertex != next {
                return vertex;
            }
        }
        let position = curved::place(self.dataset, nodes, weights);
        mesh.vertices.push(std::array::from_fn(|axis| {
            (position[axis] - self.origin[axis]) as f32
        }));
        mesh.points.push(RenderPoint {
            vertex: next,
            color: PLAIN_COLOR,
            opacity: 0,
            layer: 0,
            source_cell_id: NOT_A_NODE,
        });
        next
    }
}

pub(crate) struct MeshRequest<'a> {
    pub(crate) dataset: &'a Dataset,
    pub(crate) origin: [f64; 3],
    pub(crate) stride: usize,
    pub(crate) coloring: Coloring<'a>,
    pub(crate) opacity: u8,
    pub(crate) line_width: u8,
    pub(crate) layer: u32,
    pub(crate) rough_radius: Option<f64>,
    pub(crate) cancellation: Option<&'a CancellationToken>,
}

impl MeshRequest<'_> {
    pub(crate) fn build(&self) -> Mesh {
        let cells = &self.dataset.cells;
        let mut mesh = Mesh::default();
        let mut used = UsedPoints {
            boxes: self.rough_radius.map(|radius| Boxes {
                size: 2.0 * radius / ROUGH_BOXES_PER_SIDE,
                ..Boxes::default()
            }),
            dataset: self.dataset,
            origin: self.origin,
            vertex_of: vec![NOT_USED; self.dataset.points.len()],
            on_sides: HashMap::new(),
        };
        let is_stopped = || {
            self.cancellation
                .is_some_and(CancellationToken::is_cancelled)
        };
        let mut outer = outer_faces(cells, self.stride, &is_stopped);
        if self.dataset.pieces_of.is_some() {
            outer = without_halved_faces(cells, outer);
        }
        let has_curves = curved::has_curves(cells);
        let is_rough = self.rough_radius.is_some();
        let level = curved::level_for(if has_curves && !is_rough {
            curved::count_faces(cells, outer.len())
        } else {
            0
        });
        let mut remaining = outer.iter().peekable();
        let mut sides = Vec::new();
        for cell in (0..cells.types.len()).step_by(self.stride) {
            if cell.is_multiple_of(CELLS_BETWEEN_CHECKS) && is_stopped() {
                return mesh;
            }
            let kind = cells.types[cell];
            let shape = faces_of(kind);
            if !shape.is_empty() {
                while let Some(face) = remaining.next_if(|face| face.cell as usize == cell) {
                    let corners = corners_of(cells, cell);
                    let local = shape[face.face as usize];
                    if shape::is_quadratic(kind) && !is_rough {
                        let nodes: Vec<u64> = local.iter().map(|&at| corners[at]).collect();
                        let pattern = Pattern::of_face(Element::face_type(local.len()), level);
                        for side in
                            self.add_curved_face(&mut mesh, &mut used, &nodes, pattern, cell)
                        {
                            sides.push((side[0], side[1], true));
                        }
                        continue;
                    }
                    let local = face_corners(local);
                    let mut points = [0; 4];
                    for (slot, &at) in points.iter_mut().zip(local) {
                        *slot = corners[at];
                    }
                    let points = &points[..local.len()];
                    let color = self.coloring.face(cell, corners, points);
                    self.add_face(&mut mesh, &mut used, points, color, cell);
                    if !is_rough {
                        collect_sides(&mut sides, points, &used, true);
                    }
                }
                continue;
            }
            let corners = corners_of(cells, cell);
            match kind {
                21 => {
                    self.add_curved_line(&mut mesh, &mut used, corners, cell);
                    continue;
                }
                22 | 23 | 28 if is_rough => {
                    let points = face_corners_of(kind, corners);
                    let color = self.coloring.cell(cell, corners);
                    self.add_face(&mut mesh, &mut used, points, color, cell);
                    continue;
                }
                22 | 23 | 28 => {
                    let pattern = Pattern::of_face(kind, level);
                    for side in self.add_curved_face(&mut mesh, &mut used, corners, pattern, cell) {
                        sides.push((side[0], side[1], false));
                    }
                    continue;
                }
                _ => {}
            }
            let color = self.coloring.cell(cell, corners);
            match kind {
                3 | 4 => {
                    for ends in corners.windows(2) {
                        let vertices = [
                            self.add_point(&mut mesh, &mut used, ends[0], color, cell),
                            self.add_point(&mut mesh, &mut used, ends[1], color, cell),
                        ];
                        mesh.edges.push(RenderEdge {
                            vertices,
                            color,
                            opacity: self.opacity,
                            kind: EdgeKind::Line,
                            width: self.line_width,
                        });
                    }
                }
                5 | 9 => {
                    self.add_face(&mut mesh, &mut used, corners, color, cell);
                    if !is_rough {
                        collect_sides(&mut sides, corners, &used, false);
                    }
                }
                _ => {
                    for &corner in corners {
                        self.add_point(&mut mesh, &mut used, corner, color, cell);
                    }
                }
            }
        }
        if is_stopped() {
            return mesh;
        }
        if has_curves {
            mesh.points
                .retain(|point| point.source_cell_id != NOT_A_NODE);
        }
        sides.sort_unstable();
        sides.dedup();
        if let Some(inside) = SidesInside::of(self.dataset, &mesh.triangles) {
            sides.retain(|&(a, b, _)| !inside.contains(a, b));
        }
        mesh.edges
            .extend(sides.into_iter().map(|(a, b, is_skin)| RenderEdge {
                vertices: [a, b],
                color: MESH_EDGE,
                opacity: self.opacity,
                kind: if is_skin {
                    EdgeKind::Skin
                } else {
                    EdgeKind::Shell
                },
                width: crate::ONE_PIXEL,
            }));
        mesh
    }

    fn add_point(
        &self,
        mesh: &mut Mesh,
        used: &mut UsedPoints<'_>,
        point: u64,
        color: [u8; 3],
        cell: usize,
    ) -> u32 {
        let vertex = used.vertex(point, mesh);
        mesh.points[vertex as usize] = RenderPoint {
            vertex,
            color,
            opacity: self.opacity,
            layer: self.layer,
            source_cell_id: cell as u64,
        };
        vertex
    }

    fn add_curved_vertex(
        &self,
        mesh: &mut Mesh,
        used: &mut UsedPoints<'_>,
        nodes: &[u64],
        weights: &Weights,
        is_on_a_side: bool,
        cell: usize,
    ) -> u32 {
        if let [(node, _)] = weights[..] {
            let corners = corners_of(&self.dataset.cells, cell);
            let color = self.coloring.at(cell, corners, nodes, weights);
            return self.add_point(mesh, used, nodes[node], color, cell);
        }
        used.curved_vertex(nodes, weights, is_on_a_side, mesh)
    }

    fn add_curved_face(
        &self,
        mesh: &mut Mesh,
        used: &mut UsedPoints<'_>,
        nodes: &[u64],
        pattern: Option<&'static Pattern>,
        cell: usize,
    ) -> Vec<[u32; 2]> {
        let Some(pattern) = pattern else {
            return Vec::new();
        };
        let corners = corners_of(&self.dataset.cells, cell);
        let vertices: Vec<u32> = pattern
            .split
            .places
            .iter()
            .zip(&pattern.is_on_a_side)
            .map(|(place, &is_on_a_side)| {
                self.add_curved_vertex(mesh, used, nodes, &place.weights, is_on_a_side, cell)
            })
            .collect();
        for part in &pattern.triangles {
            let color = self.coloring.at(cell, corners, nodes, &part.middle);
            let mut triangle = shaded_triangle(
                &mesh.vertices,
                part.places.map(|place| vertices[place]),
                (color, cell as u64),
            );
            triangle.opacity = self.opacity;
            triangle.layer = self.layer;
            mesh.triangles.push(triangle);
        }
        pattern
            .sides
            .iter()
            .map(|side| {
                let [a, b] = side.places.map(|place| vertices[place]);
                [a.min(b), a.max(b)]
            })
            .collect()
    }

    pub(crate) fn curved_path(&self, nodes: &[u64], cell: usize) -> Vec<(Weights, [u8; 3])> {
        let Some(element) = shape::element(21) else {
            return Vec::new();
        };
        let steps = 1 << LINE_LEVEL;
        (0..=2 * steps)
            .map(|half| {
                let weights =
                    curved::weights_at(element, [half as f64 / (2 * steps) as f64, 0.0, 0.0]);
                let color = self.coloring.at(cell, nodes, nodes, &weights);
                (weights, color)
            })
            .collect()
    }

    fn add_curved_line(
        &self,
        mesh: &mut Mesh,
        used: &mut UsedPoints<'_>,
        nodes: &[u64],
        cell: usize,
    ) {
        let path = self.curved_path(nodes, cell);
        let mut before = None;
        for pair in path.chunks(2) {
            let vertex = self.add_curved_vertex(mesh, used, nodes, &pair[0].0, false, cell);
            if let Some((start, color)) = before {
                mesh.edges.push(RenderEdge {
                    vertices: [start, vertex],
                    color,
                    opacity: self.opacity,
                    kind: EdgeKind::Line,
                    width: self.line_width,
                });
            }
            before = pair.get(1).map(|(_, color)| (vertex, *color));
        }
    }

    fn add_face(
        &self,
        mesh: &mut Mesh,
        used: &mut UsedPoints<'_>,
        points: &[u64],
        color: [u8; 3],
        cell: usize,
    ) {
        let mut vertices = [0; 4];
        for (vertex, &point) in vertices.iter_mut().zip(points) {
            *vertex = self.add_point(mesh, used, point, color, cell);
        }
        for last in 2..points.len() {
            let corners = [vertices[0], vertices[last - 1], vertices[last]];
            if used
                .boxes
                .as_mut()
                .is_some_and(|boxes| !boxes.accepts(corners))
            {
                continue;
            }
            let mut triangle = shaded_triangle(&mesh.vertices, corners, (color, cell as u64));
            triangle.opacity = self.opacity;
            triangle.layer = self.layer;
            mesh.triangles.push(triangle);
        }
    }
}

fn face_corners_of(kind: u8, corners: &[u64]) -> &[u64] {
    match kind {
        22 => &corners[..3],
        _ => &corners[..4],
    }
}

fn collect_sides(
    sides: &mut Vec<(u32, u32, bool)>,
    points: &[u64],
    used: &UsedPoints<'_>,
    is_skin: bool,
) {
    for (index, &point) in points.iter().enumerate() {
        let a = used.vertex_of[point as usize];
        let b = used.vertex_of[points[(index + 1) % points.len()] as usize];
        sides.push((a.min(b), a.max(b), is_skin));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outer_faces::tests::box_of_hexahedra;

    #[test]
    fn a_solid_mesh_draws_its_skin_once() {
        let dataset = box_of_hexahedra([4, 3, 2], 0.5);
        let mesh = MeshRequest {
            dataset: &dataset,
            origin: [0.0; 3],
            stride: 1,
            coloring: Coloring::Solid(PLAIN_COLOR),
            opacity: 255,
            line_width: crate::ONE_PIXEL,
            layer: 0,
            rough_radius: None,
            cancellation: None,
        }
        .build();
        let faces = 2 * (4 * 3 + 3 * 2 + 2 * 4);
        assert_eq!(mesh.triangles.len(), 2 * faces);
        assert_eq!(mesh.edges.len(), 2 * faces);
        assert_eq!(mesh.vertices.len(), faces + 2);
        assert_eq!(mesh.points.len(), mesh.vertices.len());
    }
}
