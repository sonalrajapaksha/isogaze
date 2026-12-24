use crate::{
    EdgeKind, RenderEdge, RenderPoint, RenderSnapshot, RenderTri, mesh::PLAIN_COLOR,
    shaded_triangle,
};
use std::{
    collections::{HashMap, HashSet},
    hash::{BuildHasherDefault, Hasher},
    sync::Arc,
};

const FEWEST_TRIANGLES: usize = 600_000;
const MOST_TRIANGLES: usize = 400_000;
const MOST_LINES: usize = 200_000;
const FINEST_GRID: u32 = 512;
const SKIN_PER_SIDE: u64 = 24;
const SIMPLER_BYTES: u64 = 24 << 20;
const SHARED_PLACE_PER_TRIANGLE: u64 = 28;
const ROUGH_BYTES: u64 = 64 << 20;
const NOT_PLACED: u32 = u32::MAX;

#[derive(Default)]
struct QuickHasher(u64);

impl Hasher for QuickHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 29)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u64(u64::from(byte));
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.write_u64(u64::from(value));
    }

    fn write_u64(&mut self, value: u64) {
        self.0 = (self.0.rotate_left(23) ^ value).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type Quick = BuildHasherDefault<QuickHasher>;

struct Thinned {
    vertices: Vec<[f32; 3]>,
    triangles: Vec<RenderTri>,
    first_contour_triangle: usize,
}

fn smallest_first([a, b, c]: [u32; 3]) -> [u32; 3] {
    if a < b && a < c {
        [a, b, c]
    } else if b < c {
        [b, c, a]
    } else {
        [c, a, b]
    }
}

impl RenderSnapshot {
    pub fn simpler(&self) -> Option<Arc<Self>> {
        if self.is_simpler || self.triangles.len().max(self.edges.len() / 2) < FEWEST_TRIANGLES {
            return None;
        }
        let mut side = FINEST_GRID;
        let thinned = loop {
            let thinned = self.thinned(side);
            if thinned.triangles.len() <= MOST_TRIANGLES || side <= 8 {
                break thinned;
            }
            side = side * 2 / 3;
        };
        let mut vertices = thinned.vertices;
        let mut points: Vec<_> = (0..vertices.len() as u32)
            .map(|vertex| RenderPoint {
                vertex,
                color: PLAIN_COLOR,
                opacity: u8::MAX,
                layer: 0,
                source_cell_id: 0,
            })
            .collect();
        for triangle in &thinned.triangles {
            for vertex in triangle.vertices {
                points[vertex as usize] = RenderPoint {
                    vertex,
                    color: triangle.color,
                    opacity: triangle.opacity,
                    layer: triangle.layer,
                    source_cell_id: triangle.source_cell_id,
                };
            }
        }
        let mut moved: HashMap<u32, u32, Quick> = HashMap::default();
        let mut copy = |vertex: u32| {
            *moved.entry(vertex).or_insert_with(|| {
                vertices.push(self.vertices[vertex as usize]);
                vertices.len() as u32 - 1
            })
        };
        let single = |point: &&RenderPoint| self.is_vertex_cell(point);
        let step = self
            .points
            .iter()
            .filter(single)
            .count()
            .div_ceil(MOST_LINES);
        points.extend(
            self.points
                .iter()
                .filter(single)
                .step_by(step.max(1))
                .map(|point| RenderPoint {
                    vertex: copy(point.vertex),
                    ..*point
                }),
        );
        let mut edges = Vec::new();
        for is_line in [true, false] {
            let wanted = |edge: &&RenderEdge| (edge.kind == EdgeKind::Line) == is_line;
            let step = self
                .edges
                .iter()
                .filter(wanted)
                .count()
                .div_ceil(MOST_LINES);
            edges.extend(
                self.edges
                    .iter()
                    .filter(wanted)
                    .step_by(step.max(1))
                    .map(|edge| RenderEdge {
                        vertices: edge.vertices.map(&mut copy),
                        ..*edge
                    }),
            );
        }
        let mut simpler = Self {
            triangles: thinned.triangles,
            first_contour_triangle: thinned.first_contour_triangle,
            vertices,
            edges,
            points,
            is_simpler: true,
            smooth_normals: None,
            simpler: None,
            ..self.without_mesh()
        };
        simpler.count_bytes();
        let simpler = Arc::new(simpler);
        Some(if self.smooth_normals.is_some() {
            simpler.with_smooth_normals()
        } else {
            simpler
        })
    }

    pub fn is_simpler(&self) -> bool {
        self.is_simpler
    }

    pub fn for_turning(&self) -> Option<&Arc<Self>> {
        self.simpler.as_ref()
    }

    pub fn with_simpler(self: Arc<Self>) -> Arc<Self> {
        let Some(simpler) = self.simpler() else {
            return self;
        };
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot.simpler = Some(simpler);
        Arc::new(snapshot)
    }

    fn thinned(&self, side: u32) -> Thinned {
        let scale = side as f32 / (2.0 * self.radius);
        let mut place = vec![NOT_PLACED; self.vertices.len()];
        let mut boxes: HashMap<(u64, u32), u32, Quick> = HashMap::default();
        let mut known: HashSet<[u32; 3], Quick> = HashSet::default();
        let mut thinned = Thinned {
            vertices: Vec::new(),
            triangles: Vec::new(),
            first_contour_triangle: 0,
        };
        for (index, triangle) in self.triangles.iter().enumerate() {
            if index == self.first_contour_triangle {
                thinned.first_contour_triangle = thinned.triangles.len();
            }
            let vertices = triangle.vertices.map(|vertex| {
                let placed = &mut place[vertex as usize];
                if *placed == NOT_PLACED {
                    let position = self.vertices[vertex as usize];
                    let at = position.map(|part| {
                        ((part + self.radius) * scale).clamp(0.0, (side - 1) as f32) as u64
                    });
                    let key = (at[0] | at[1] << 16 | at[2] << 32, triangle.layer);
                    *placed = *boxes.entry(key).or_insert_with(|| {
                        thinned.vertices.push(position);
                        thinned.vertices.len() as u32 - 1
                    });
                }
                *placed
            });
            let [a, b, c] = vertices;
            if a == b || b == c || c == a || !known.insert(smallest_first(vertices)) {
                continue;
            }
            thinned.triangles.push(RenderTri {
                normal: triangle.normal,
                opacity: triangle.opacity,
                layer: triangle.layer,
                ..shaded_triangle(
                    &thinned.vertices,
                    vertices,
                    (triangle.color, triangle.source_cell_id),
                )
            });
        }
        if self.first_contour_triangle >= self.triangles.len() {
            thinned.first_contour_triangle = thinned.triangles.len();
        }
        thinned
    }

    fn without_mesh(&self) -> Self {
        Self {
            project_revision: self.project_revision,
            source_generation: self.source_generation,
            quality: self.quality,
            decimation_stride: self.decimation_stride,
            origin_f64: self.origin_f64,
            radius: self.radius,
            bounds: self.bounds,
            dataset: Arc::clone(&self.dataset),
            active_field: self.active_field.clone(),
            field_stats: self.field_stats.clone(),
            vector_display: self.vector_display,
            color_transfer: self.color_transfer.clone(),
            color_domain: self.color_domain,
            triangles: Vec::new(),
            first_contour_triangle: 0,
            hides_skin: self.hides_skin,
            vertices: Vec::new(),
            edges: Vec::new(),
            glyphs: self.glyphs.clone(),
            overlay_edges: self.overlay_edges.clone(),
            points: Vec::new(),
            layers: self.layers.clone(),
            opacities: self.opacities.clone(),
            volume: self.volume.clone(),
            smooth_normals: None,
            is_simpler: false,
            simpler: None,
            estimated_bytes: 0,
        }
    }

    pub(crate) fn count_bytes(&mut self) {
        self.estimated_bytes = self.triangles.len() * size_of::<RenderTri>()
            + self.vertices.len() * size_of::<[f32; 3]>()
            + self.edges.len() * size_of::<RenderEdge>()
            + (self.glyphs.len() + self.overlay_edges.len()) * size_of::<crate::RenderSegment>()
            + self.points.len() * size_of::<RenderPoint>();
    }

    pub fn most_rough_bytes() -> u64 {
        ROUGH_BYTES
    }

    pub fn expected_bytes(dataset: &isogaze_core::Dataset) -> u64 {
        let mut flat_corners = 0_u64;
        let mut flat_triangles = 0_u64;
        let mut solids = 0_u64;
        let mut curved_faces = 0;
        let mut has_curves = false;
        let mut start = 0;
        for (&kind, &end) in dataset.cells.types.iter().zip(dataset.cells.offsets.iter()) {
            if crate::is_solid(kind) {
                solids += 1;
                has_curves |= isogaze_core::shape::is_quadratic(kind);
            } else if isogaze_core::shape::is_quadratic(kind) {
                curved_faces += 1;
            } else {
                flat_corners += end - start;
                flat_triangles += (end - start).saturating_sub(2);
            }
            start = end;
        }
        let points = dataset.points.len() as u64;
        let skin = (6 * solids).min(SKIN_PER_SIDE * (solids as f64).powf(2.0 / 3.0) as u64);
        if has_curves {
            curved_faces += skin as usize;
        }
        let curved_corners = crate::curved::most_triangles(curved_faces) as u64;
        let triangles = flat_triangles + 2 * skin + curved_corners;
        let edges = flat_corners * 5 / 8 + 2 * skin + curved_corners / 4;
        let vertices = (flat_corners + 4 * skin).min(points) + curved_corners;
        let simpler = if triangles >= FEWEST_TRIANGLES as u64 {
            SIMPLER_BYTES
        } else {
            0
        };
        triangles * size_of::<RenderTri>() as u64
            + edges * size_of::<RenderEdge>() as u64
            + vertices * (size_of::<[f32; 3]>() + size_of::<RenderPoint>()) as u64
            + simpler
            + curved_corners * SHARED_PLACE_PER_TRIANGLE
    }

    pub fn memory(&self) -> u64 {
        let own = self.estimated_bytes as u64
            + self
                .smooth_normals
                .as_ref()
                .map_or(0, |normals| (normals.len() * size_of::<[u32; 3]>()) as u64);
        own + self.simpler.as_ref().map_or(0, |simpler| simpler.memory())
    }
}

#[cfg(test)]
mod tests {
    use crate::smooth::tests::{plain, sphere};
    use std::sync::Arc;

    #[test]
    fn a_large_ball_gets_a_simpler_one_with_the_same_shape_at_every_size() {
        for scale in [1e-6, 1.0, 1e3] {
            let ball = plain(sphere(600, scale));
            let simpler = ball.simpler().unwrap();
            assert!(simpler.is_simpler() && !ball.is_simpler());
            assert!(simpler.triangles.len() * 3 < ball.triangles.len());
            assert_eq!(simpler.radius, ball.radius);
            for vertex in &simpler.vertices {
                let length = vertex.iter().map(|part| part * part).sum::<f32>().sqrt();
                assert!((length / scale as f32 - 1.0).abs() < 1e-3, "{length}");
            }
            for triangle in &simpler.triangles {
                assert!(
                    crate::dot3(
                        triangle.normal,
                        crate::norm3(simpler.vertices[triangle.vertices[0] as usize]),
                    )
                    .abs()
                        > 0.9
                );
            }
        }
    }

    #[test]
    fn a_rough_picture_keeps_the_shape_and_the_cells_in_little_memory() {
        use crate::{SnapshotRequest, dataset_bounds, outer_faces::tests::box_of_hexahedra};
        for size in [1e-6, 1.0, 1e3] {
            let count = [80, 80, 80];
            let dataset = Arc::new(box_of_hexahedra(count, size / 80.0));
            let build = |is_rough| {
                SnapshotRequest {
                    frame: dataset_bounds(&dataset),
                    dataset: Arc::clone(&dataset),
                    outputs: None,
                    project_revision: 1,
                    quality: crate::RenderQuality::Exact,
                    active_field: None,
                    vector_display: crate::VectorDisplay::Magnitude,
                    color_transfer: crate::ColorTransfer::default(),
                    show_velocity_glyphs: false,
                    is_rough,
                }
                .build(&isogaze_core::graph::CancellationToken::default())
                .unwrap()
            };
            let (full, rough) = (build(false), build(true));
            assert!(rough.is_simpler() && !full.is_simpler());
            assert!(rough.edges.is_empty());
            assert!(rough.memory() <= super::RenderSnapshot::most_rough_bytes());
            let area = |snapshot: &super::RenderSnapshot| -> f64 {
                snapshot
                    .triangles
                    .iter()
                    .map(|triangle| {
                        let [a, b, c] = triangle.vertices.map(|at| snapshot.vertices[at as usize]);
                        let cross = crate::cross3(crate::sub3(b, a), crate::sub3(c, a));
                        f64::from(crate::dot3(cross, cross)).sqrt() / 2.0
                    })
                    .sum()
            };
            assert!((area(&rough) / area(&full) - 1.0).abs() < 0.02);
            assert!(
                rough
                    .triangles
                    .iter()
                    .all(|triangle| (triangle.source_cell_id as usize) < 80 * 80 * 80)
            );
        }
    }

    #[test]
    fn a_small_model_needs_no_simpler_one() {
        let ball = plain(sphere(24, 1.0));
        assert!(ball.simpler().is_none());
        assert!(Arc::clone(&ball).with_simpler().for_turning().is_none());
    }
}
