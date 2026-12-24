use super::{
    RenderEdge, RenderSegment, RenderSnapshot, RenderTri, SLICE_OUTLINE,
    mesh::{Coloring, Mesh, MeshRequest, PLAIN_COLOR},
    mesh_edge, shaded_triangle,
};
use isogaze_core::{
    Dataset,
    execution::{ExecutionOutput, Filtered},
    operators::SliceResult,
    publication::GraphOutputs,
};
use std::{collections::HashMap, sync::Arc};

const RELATIVE_TOLERANCE: f32 = 1e-5;

struct CutPlane {
    normal: [f32; 3],
    offset: f32,
    tolerance: f32,
}

impl CutPlane {
    fn new(slice: &SliceResult, origin: [f64; 3], radius: f32) -> Self {
        let along = |vector: [f64; 3]| -> f64 {
            slice
                .unit_normal
                .iter()
                .zip(vector)
                .map(|(u, v)| u * v)
                .sum()
        };
        Self {
            normal: slice.unit_normal.map(|part| part as f32),
            offset: (slice.plane.offset / along(slice.plane.normal) - along(origin)) as f32,
            tolerance: radius * RELATIVE_TOLERANCE,
        }
    }

    fn height(&self, point: [f32; 3]) -> f32 {
        let height = self
            .normal
            .iter()
            .zip(point)
            .map(|(n, p)| n * p)
            .sum::<f32>()
            - self.offset;
        if height.abs() <= self.tolerance {
            0.0
        } else {
            height
        }
    }
}

#[derive(Default)]
struct CutMesh {
    vertices: Vec<[f32; 3]>,
    triangles: Vec<RenderTri>,
    edges: Vec<RenderEdge>,
}

impl CutMesh {
    fn cut(&mut self, plane: &CutPlane) {
        let heights: Vec<f32> = self
            .vertices
            .iter()
            .map(|vertex| plane.height(*vertex))
            .collect();
        let mut crossings = HashMap::new();
        let vertices = &mut self.vertices;
        let mut crossing = |a: u32, b: u32| {
            *crossings.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let (high, low) = (heights[a as usize], heights[b as usize]);
                let share = high / (high - low);
                let (from, to) = (vertices[a as usize], vertices[b as usize]);
                vertices.push(std::array::from_fn(|axis| {
                    from[axis] + share * (to[axis] - from[axis])
                }));
                vertices.len() as u32 - 1
            })
        };
        let height = |vertex: u32| heights[vertex as usize];
        let mut triangles = Vec::with_capacity(self.triangles.len());
        for triangle in &self.triangles {
            let corners = triangle.vertices;
            if corners.iter().all(|&corner| height(corner) >= 0.0) {
                continue;
            }
            if corners.iter().all(|&corner| height(corner) <= 0.0) {
                triangles.push(*triangle);
                continue;
            }
            let mut kept = Vec::with_capacity(4);
            for index in 0..3 {
                let (a, b) = (corners[index], corners[(index + 1) % 3]);
                if height(a) <= 0.0 {
                    kept.push(a);
                }
                if height(a) * height(b) < 0.0 {
                    kept.push(crossing(a, b));
                }
            }
            triangles.extend((2..kept.len()).map(|last| RenderTri {
                vertices: [kept[0], kept[last - 1], kept[last]],
                ..*triangle
            }));
        }
        let mut edges = Vec::with_capacity(self.edges.len());
        for edge in &self.edges {
            let [a, b] = edge.vertices;
            let vertices = match (height(a) > 0.0, height(b) > 0.0) {
                (false, false) if height(a) < 0.0 || height(b) < 0.0 => [a, b],
                (false, true) if height(a) < 0.0 => [a, crossing(a, b)],
                (true, false) if height(b) < 0.0 => [crossing(a, b), b],
                _ => continue,
            };
            edges.push(RenderEdge { vertices, ..*edge });
        }
        self.triangles = triangles;
        self.edges = edges;
    }

    fn append(&mut self, other: Self) {
        let first = self.vertices.len() as u32;
        self.vertices.extend(other.vertices);
        self.triangles
            .extend(other.triangles.into_iter().map(|triangle| RenderTri {
                vertices: triangle.vertices.map(|vertex| vertex + first),
                ..triangle
            }));
        self.edges
            .extend(other.edges.into_iter().map(|edge| RenderEdge {
                vertices: edge.vertices.map(|vertex| vertex + first),
                ..edge
            }));
    }
}

impl RenderSnapshot {
    pub fn cut_open(self: Arc<Self>, outputs: &GraphOutputs) -> Arc<Self> {
        let slices: Vec<_> = outputs
            .iter()
            .filter_map(|(&node, output)| match output {
                ExecutionOutput::Slice(slice) if !slice.is_empty() => Some((node, slice)),
                _ => None,
            })
            .collect();
        if slices.is_empty() || self.decimation_stride > 1 {
            return self;
        }
        let mut snapshot = Arc::unwrap_or_clone(self);
        let planes: Vec<_> = slices
            .iter()
            .map(|(_, slice)| CutPlane::new(slice, snapshot.origin_f64, snapshot.radius))
            .collect();
        let mut opened = CutMesh {
            vertices: std::mem::take(&mut snapshot.vertices),
            triangles: std::mem::take(&mut snapshot.triangles),
            edges: std::mem::take(&mut snapshot.edges),
        };
        for plane in &planes {
            opened.cut(plane);
        }
        for (index, &(node, slice)) in slices.iter().enumerate() {
            let mut face = snapshot.cut_face(slice, snapshot.opacities.of(node));
            for (other, plane) in planes.iter().enumerate() {
                if other != index {
                    face.cut(plane);
                }
            }
            opened.append(face);
        }
        let outline = |segment: &RenderSegment| segment.color != SLICE_OUTLINE;
        snapshot.overlay_edges.retain(outline);
        snapshot.points.retain(|point| {
            planes
                .iter()
                .all(|plane| plane.height(opened.vertices[point.vertex as usize]) <= 0.0)
        });
        snapshot.first_contour_triangle = opened.triangles.len();
        snapshot.vertices = opened.vertices;
        snapshot.triangles = opened.triangles;
        snapshot.edges = opened.edges;
        Arc::new(snapshot)
    }

    fn curved_cut_face(&self, dataset: &Dataset, opacity: u8) -> Option<CutMesh> {
        let pieces_of = dataset.pieces_of.as_ref()?;
        let shown = self
            .active_field
            .as_ref()
            .and_then(|(association, name)| dataset.field(*association, name));
        let request = MeshRequest {
            dataset,
            origin: self.origin_f64,
            stride: 1,
            coloring: match shown {
                Some(field) => Coloring::Field {
                    field,
                    display: self.vector_display,
                    colors: &self.color_transfer,
                    domain: self.color_transfer.domain_between_nodes(self.color_domain),
                },
                None => Coloring::Solid(PLAIN_COLOR),
            },
            opacity,
            line_width: crate::ONE_PIXEL,
            layer: 0,
            cancellation: None,
            rough_radius: None,
        };
        let Mesh {
            vertices,
            mut triangles,
            edges,
            ..
        } = request.build();
        for triangle in &mut triangles {
            triangle.source_cell_id = u64::from(pieces_of[triangle.source_cell_id as usize]);
        }
        Some(CutMesh {
            vertices,
            triangles,
            edges,
        })
    }

    fn cut_face(&self, slice: &Filtered<SliceResult>, opacity: u8) -> CutMesh {
        if let Some(face) = self.curved_cut_face(&slice.dataset, opacity) {
            return face;
        }
        let domain = self.output_domain();
        let mut face = CutMesh::default();
        for polygon in &slice.polygons {
            let first = face.vertices.len() as u32;
            face.vertices.extend(polygon.points.iter().map(|point| {
                std::array::from_fn::<f32, 3, _>(|axis| {
                    (point[axis] - self.origin_f64[axis]) as f32
                })
            }));
            let value = if polygon.values.is_empty() {
                f64::NAN
            } else {
                polygon.values.iter().sum::<f64>() / polygon.values.len() as f64
            };
            let material = (
                self.output_color((&slice.field_name, value), polygon.cell_index, domain),
                polygon.cell_index as u64,
            );
            let corners = polygon.points.len() as u32;
            for last in 2..corners {
                face.triangles.push(shaded_triangle(
                    &face.vertices,
                    [first, first + last - 1, first + last],
                    material,
                ));
            }
            face.edges.extend(
                (0..corners)
                    .map(|corner| mesh_edge([first + corner, first + (corner + 1) % corners])),
            );
        }
        for triangle in &mut face.triangles {
            triangle.opacity = opacity;
        }
        for edge in &mut face.edges {
            edge.opacity = opacity;
        }
        face
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorMap, RenderQuality, VectorDisplay, map_scalar_color};
    use isogaze_core::{
        Association,
        execution::Filtered,
        graph::NodeId,
        operators::{Plane, slice},
        vtk_xml::parse_vtu_ascii,
    };

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    fn opened(planes: &[([f64; 3], f64)]) -> Arc<RenderSnapshot> {
        let dataset = Arc::new(parse_vtu_ascii(F_CUBE, 1).unwrap());
        let outputs: GraphOutputs = planes
            .iter()
            .enumerate()
            .map(|(index, &(normal, offset))| {
                let slice =
                    Filtered::new(slice(&dataset, Plane { normal, offset }, "pressure").unwrap());
                (NodeId(index as u64 + 2), ExecutionOutput::Slice(slice))
            })
            .collect();
        RenderSnapshot::build(
            dataset,
            Some(&outputs),
            1,
            RenderQuality::Exact,
            Some((Association::Point, "pressure".into())),
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        )
        .cut_open(&outputs)
    }

    fn area(snapshot: &RenderSnapshot) -> f32 {
        snapshot
            .triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] = triangle
                    .vertices
                    .map(|vertex| snapshot.vertices[vertex as usize]);
                let cross =
                    super::super::cross3(super::super::sub3(b, a), super::super::sub3(c, a));
                0.5 * cross.iter().map(|part| part * part).sum::<f32>().sqrt()
            })
            .sum()
    }

    #[test]
    fn a_slice_removes_the_side_of_its_normal_and_closes_the_cut() {
        for (planes, closed_area) in [
            (vec![([0.0, 2.0, 0.0], 1.0)], 4.0),
            (vec![([0.0, -1.0, 0.0], -0.75)], 3.0),
            (vec![([0.0, 1.0, 0.0], 0.5), ([1.0, 0.0, 0.0], 0.5)], 2.5),
            (vec![([0.0, 1.0, 0.0], 1.0)], 6.0),
            (vec![([0.0, 1.0, 0.0], 5.0)], 6.0),
        ] {
            let snapshot = opened(&planes);
            assert!(
                (area(&snapshot) - closed_area).abs() < 1e-4,
                "{planes:?} {}",
                area(&snapshot)
            );
            for (normal, offset) in planes {
                for vertex in snapshot.triangles.iter().flat_map(|found| found.vertices) {
                    let height: f64 = (0..3)
                        .map(|axis| {
                            normal[axis]
                                * (f64::from(snapshot.vertices[vertex as usize][axis])
                                    + snapshot.origin_f64[axis])
                        })
                        .sum();
                    assert!(height <= offset + 1e-5);
                }
            }
        }
    }

    #[test]
    fn the_cut_face_has_the_color_of_the_field_on_the_plane() {
        let snapshot = opened(&[([0.0, 1.0, 0.0], 0.5)]);
        let stats = snapshot.field_stats.as_ref().unwrap();
        let expected = map_scalar_color(135.0, stats.min, stats.max, ColorMap::Viridis);
        assert_eq!(snapshot.triangles.last().unwrap().color, expected);
        assert!(snapshot.overlay_edges.is_empty());
    }
}
