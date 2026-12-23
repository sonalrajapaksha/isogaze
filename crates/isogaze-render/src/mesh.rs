use crate::{
    ColorDomain, ColorTransfer, EdgeKind, RenderEdge, RenderPoint, RenderTri, VectorDisplay,
    average_point_scalar, cell_display_scalar,
    outer_faces::{corners_of, faces_of, outer_faces},
    shaded_triangle,
};
use isogaze_core::{Association, Dataset, Field, graph::CancellationToken};

pub(crate) const PLAIN_COLOR: [u8; 3] = [155, 175, 198];
pub(crate) const MESH_EDGE: [u8; 3] = [32, 38, 48];
const NOT_USED: u32 = u32::MAX;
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
}

#[derive(Default)]
pub(crate) struct Mesh {
    pub(crate) vertices: Vec<[f32; 3]>,
    pub(crate) triangles: Vec<RenderTri>,
    pub(crate) edges: Vec<RenderEdge>,
    pub(crate) points: Vec<RenderPoint>,
}

struct UsedPoints<'a> {
    dataset: &'a Dataset,
    origin: [f64; 3],
    vertex_of: Vec<u32>,
}

impl UsedPoints<'_> {
    fn vertex(&mut self, point: u64, mesh: &mut Mesh) -> u32 {
        let known = &mut self.vertex_of[point as usize];
        if *known == NOT_USED {
            *known = mesh.vertices.len() as u32;
            let position = self.dataset.points[point as usize];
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
}

pub(crate) struct MeshRequest<'a> {
    pub(crate) dataset: &'a Dataset,
    pub(crate) origin: [f64; 3],
    pub(crate) stride: usize,
    pub(crate) coloring: Coloring<'a>,
    pub(crate) opacity: u8,
    pub(crate) line_width: u8,
    pub(crate) layer: u32,
    pub(crate) cancellation: Option<&'a CancellationToken>,
}

impl MeshRequest<'_> {
    pub(crate) fn build(&self) -> Mesh {
        let cells = &self.dataset.cells;
        let mut mesh = Mesh::default();
        let mut used = UsedPoints {
            dataset: self.dataset,
            origin: self.origin,
            vertex_of: vec![NOT_USED; self.dataset.points.len()],
        };
        let is_stopped = || {
            self.cancellation
                .is_some_and(CancellationToken::is_cancelled)
        };
        let outer = outer_faces(cells, self.stride, &is_stopped);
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
                    let mut points = [0; 4];
                    let local = shape[face.face as usize];
                    for (slot, &at) in points.iter_mut().zip(local) {
                        *slot = corners[at];
                    }
                    let points = &points[..local.len()];
                    let color = self.coloring.face(cell, corners, points);
                    self.add_face(&mut mesh, &mut used, points, color, cell);
                    collect_sides(&mut sides, points, &used, true);
                }
                continue;
            }
            let corners = corners_of(cells, cell);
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
                    collect_sides(&mut sides, corners, &used, false);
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
        sides.sort_unstable();
        sides.dedup();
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
            let mut triangle = shaded_triangle(
                &mesh.vertices,
                [vertices[0], vertices[last - 1], vertices[last]],
                (color, cell as u64),
            );
            triangle.opacity = self.opacity;
            triangle.layer = self.layer;
            mesh.triangles.push(triangle);
        }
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
