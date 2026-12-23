use crate::{
    Camera, Framebuffer, Projection, RenderSnapshot, ViewStyle,
    bvh::{Bounds, Bvh, Ray},
    cross3, dot3,
    gpu::{radical_inverse, sample_shift},
    norm3,
    software::{AMBIENT, LIGHT, march_steps, render_lines},
    sub3,
};
use isogaze_core::graph::CancellationToken;
use std::sync::Arc;

pub const OCCLUSION_REACH: f32 = 0.5;
pub const LIGHT_SPREAD: f32 = 0.08;
const MOST_LAYERS: usize = 64;
const FULL: f32 = 0.999;
const LIFT: f32 = 2e-4;

pub struct TracedModel {
    snapshot: Arc<RenderSnapshot>,
    scale: f32,
    bvh: Bvh,
}

struct Hit {
    distance: f32,
    triangle: u32,
    weights: [f32; 3],
}

impl TracedModel {
    pub fn most_bytes(snapshot: &RenderSnapshot) -> u64 {
        2 * snapshot.triangles.len() as u64 * Bvh::BYTES_PER_ITEM
    }

    pub fn build(snapshot: &Arc<RenderSnapshot>, cancellation: &CancellationToken) -> Option<Self> {
        let scale = 1.0 / snapshot.radius;
        let corners = |index: usize| {
            snapshot.triangles[index]
                .vertices
                .map(|vertex| snapshot.vertices[vertex as usize].map(|part| part * scale))
        };
        let bvh = Bvh::build(
            |index| Bounds::of(&corners(index)),
            snapshot.triangles.len(),
            cancellation,
        )?;
        Some(Self {
            snapshot: Arc::clone(snapshot),
            scale,
            bvh,
        })
    }

    pub fn snapshot(&self) -> &Arc<RenderSnapshot> {
        &self.snapshot
    }

    fn corners(&self, index: u32) -> [[f32; 3]; 3] {
        self.snapshot.triangles[index as usize]
            .vertices
            .map(|vertex| self.snapshot.vertices[vertex as usize].map(|part| part * self.scale))
    }

    fn opacity(&self, index: u32, style: &ViewStyle) -> f32 {
        if !style.representation.fills_faces()
            && (index as usize) < self.snapshot.first_contour_triangle
        {
            return 0.0;
        }
        f32::from(self.snapshot.triangles[index as usize].opacity) / 255.0 * style.opacity
    }

    fn next_hit(
        &self,
        ray: &Ray,
        (after, last): (f32, Option<u32>),
        limit: f32,
        style: &ViewStyle,
    ) -> Option<Hit> {
        let mut nearest: Option<Hit> = None;
        self.bvh.visit(ray, limit, |index, limit| {
            let Some((distance, weights)) = crossing(ray, self.corners(index)) else {
                return limit;
            };
            let is_after =
                distance > after || (distance == after && last.is_some_and(|last| index > last));
            let is_nearer = nearest.as_ref().map_or(distance <= limit, |hit| {
                (distance, index) < (hit.distance, hit.triangle)
            });
            if is_after && is_nearer && self.opacity(index, style) > 0.0 {
                nearest = Some(Hit {
                    distance,
                    triangle: index,
                    weights,
                });
                return distance;
            }
            limit
        });
        nearest
    }

    fn light_through(&self, ray: &Ray, style: &ViewStyle) -> f32 {
        let mut through = 1.0;
        self.bvh.visit(ray, f32::MAX, |index, limit| {
            let opacity = self.opacity(index, style);
            if opacity > 0.0 && crossing(ray, self.corners(index)).is_some_and(|(at, _)| at > 0.0) {
                through *= 1.0 - opacity;
            }
            if through < 0.004 { -1.0 } else { limit }
        });
        through
    }

    fn openness(&self, ray: &Ray, style: &ViewStyle) -> f32 {
        self.next_hit(ray, (0.0, None), OCCLUSION_REACH, style)
            .map_or(1.0, |hit| {
                let share = hit.distance / OCCLUSION_REACH;
                1.0 - self.opacity(hit.triangle, style) * (1.0 - share * share)
            })
    }

    fn color(&self, ray: &Ray, hit: &Hit, style: &ViewStyle, random: [f32; 4]) -> [f32; 3] {
        let triangle = &self.snapshot.triangles[hit.triangle as usize];
        let toward_eye = |normal: [f32; 3]| {
            if dot3(normal, ray.direction) > 0.0 {
                normal.map(|part| -part)
            } else {
                normal
            }
        };
        let normal = self.snapshot.normal_at(hit.triangle as usize, hit.weights);
        let mut ambient = AMBIENT;
        let mut direct = (1.0 - AMBIENT) * dot3(normal, LIGHT).abs();
        if style.lighting.occlusion || style.lighting.shadows {
            let [a, b, c] = self.corners(hit.triangle);
            let flat = toward_eye(norm3(cross3(sub3(b, a), sub3(c, a))));
            let start = std::array::from_fn(|axis| {
                ray.origin[axis] + hit.distance * ray.direction[axis] + LIFT * flat[axis]
            });
            if style.lighting.occlusion {
                let around = toward_eye(normal);
                let direction = lean(around, random[0].sqrt(), random[1]);
                if dot3(direction, flat) > 0.0 {
                    ambient *= self.openness(&Ray::new(start, direction), style);
                }
            }
            if style.lighting.shadows {
                let direction = lean(LIGHT, LIGHT_SPREAD * random[2].sqrt(), random[3]);
                direct *= self.light_through(&Ray::new(start, direction), style);
            }
        }
        triangle
            .color
            .map(|channel| f32::from(channel) / 255.0 * (ambient + direct).min(1.0))
    }
}

fn lean(axis: [f32; 3], sideways: f32, turn: f32) -> [f32; 3] {
    let other = if axis[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let right = norm3(cross3(axis, other));
    let up = cross3(right, axis);
    let (sin, cos) = (std::f32::consts::TAU * turn).sin_cos();
    let along = (1.0 - sideways * sideways).max(0.0).sqrt();
    norm3(std::array::from_fn(|part| {
        along * axis[part] + sideways * (cos * right[part] + sin * up[part])
    }))
}

fn crossing(ray: &Ray, [a, b, c]: [[f32; 3]; 3]) -> Option<(f32, [f32; 3])> {
    let (ab, ac) = (sub3(b, a), sub3(c, a));
    let turned = cross3(ray.direction, ac);
    let volume = dot3(ab, turned);
    if volume == 0.0 {
        return None;
    }
    let from = sub3(ray.origin, a);
    let u = dot3(from, turned) / volume;
    let across = cross3(from, ab);
    let v = dot3(ray.direction, across) / volume;
    let rest = 1.0 - u - v;
    (u.min(v).min(rest) >= -1e-6).then(|| (dot3(ac, across) / volume, [rest, u, v]))
}

pub struct StillPicture {
    size: [usize; 2],
    origin: [usize; 2],
    sums: Vec<[f32; 4]>,
    samples: u32,
    lines: Framebuffer,
}

impl StillPicture {
    pub fn new(size: [usize; 2], origin: [usize; 2]) -> Self {
        Self {
            size,
            origin,
            sums: vec![[0.0; 4]; size[0] * size[1]],
            samples: 0,
            lines: Framebuffer::new(size[0], size[1]),
        }
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    pub fn add_sample(
        &mut self,
        model: &TracedModel,
        camera: &Camera,
        picture: [usize; 2],
        style: &ViewStyle,
        threads: usize,
        cancellation: &CancellationToken,
    ) -> bool {
        let [x, y] = sample_shift(self.samples);
        let origin = self.origin.map(|part| part as f32);
        let projection = Projection::new(camera, model.snapshot.radius, picture)
            .moved([origin[0] + x, origin[1] + y]);
        render_lines(&model.snapshot, &projection, style, &mut self.lines);
        let [width, height] = self.size;
        let row = std::sync::atomic::AtomicUsize::new(0);
        let rows: Vec<_> = self
            .sums
            .chunks_mut(width)
            .map(|row| std::sync::Mutex::new(Some(row)))
            .collect();
        let sample = Sample {
            model,
            projection: &projection,
            style,
            lines: &self.lines,
            number: self.samples,
            origin: self.origin,
        };
        std::thread::scope(|scope| {
            for _ in 0..threads.max(1) {
                scope.spawn(|| {
                    while !cancellation.is_cancelled() {
                        let y = row.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if y >= height {
                            break;
                        }
                        let sums = rows[y].lock().ok().and_then(|mut row| row.take());
                        for (x, sum) in sums.into_iter().flatten().enumerate() {
                            let color = sample.color([x, y]);
                            for (sum, part) in sum.iter_mut().zip(color) {
                                *sum += part;
                            }
                        }
                    }
                });
            }
        });
        if cancellation.is_cancelled() {
            return false;
        }
        self.samples += 1;
        true
    }

    pub fn pixels(&self) -> Vec<u8> {
        let share = 1.0 / self.samples.max(1) as f32;
        self.sums
            .iter()
            .flat_map(|sum| {
                let [red, green, blue, alpha] = sum.map(|part| part * share);
                let straight = if alpha > 0.0 { 1.0 / alpha } else { 0.0 };
                [red * straight, green * straight, blue * straight, alpha]
                    .map(|part| (part * 255.0).round().clamp(0.0, 255.0) as u8)
            })
            .collect()
    }
}

struct Sample<'a> {
    model: &'a TracedModel,
    projection: &'a Projection,
    style: &'a ViewStyle,
    lines: &'a Framebuffer,
    number: u32,
    origin: [usize; 2],
}

impl Sample<'_> {
    fn random(&self, pixel: [usize; 2], dimension: u32) -> f32 {
        let mut hash = (pixel[0] + self.origin[0]) as u32;
        hash = (hash ^ 0x9e37_79b9).wrapping_mul(0x85eb_ca6b) ^ (pixel[1] + self.origin[1]) as u32;
        hash =
            (hash ^ (hash >> 15)).wrapping_mul(0xc2b2_ae35) ^ dimension.wrapping_mul(0x27d4_eb2f);
        hash = (hash ^ (hash >> 13)).wrapping_mul(0x85eb_ca6b);
        hash ^= hash >> 16;
        let base = [2, 3, 5, 7][dimension as usize % 4];
        let shift = (hash >> 8) as f32 / 16_777_216.0;
        (radical_inverse(self.number + 1, base) + shift).fract()
    }

    fn color(&self, pixel: [usize; 2]) -> [f32; 4] {
        let scale = self.model.scale;
        let (origin, direction) = self
            .projection
            .ray(pixel[0] as f32 + 0.5, pixel[1] as f32 + 0.5);
        let ray = Ray::new(origin.map(|part| part * scale), direction);
        let at = pixel[1] * self.lines.width + pixel[0];
        let line_depth = self.lines.depth[at] * scale;
        let march = march_steps(self.number, false);
        let volume = self.model.snapshot.volume.as_ref();
        let mut front = [0.0_f32; 4];
        let mut key = (self.projection.near * scale, None);
        let mut line_waits = line_depth.is_finite();
        for layer in 0..MOST_LAYERS as u32 {
            let limit = if line_waits { line_depth } else { f32::MAX };
            let hit = self.model.next_hit(&ray, key, limit, self.style);
            let end = hit.as_ref().map_or(limit, |hit| hit.distance);
            if let Some(volume) = volume {
                let reach = [key.0 / scale, (end / scale).min(f32::MAX)];
                volume.march((origin, direction), reach, march, &mut front);
            }
            let (color, opacity) = if let Some(hit) = hit {
                key = (hit.distance, Some(hit.triangle));
                let random =
                    std::array::from_fn(|part| self.random(pixel, 4 * layer + part as u32));
                (
                    self.model.color(&ray, &hit, self.style, random),
                    self.model.opacity(hit.triangle, self.style),
                )
            } else if line_waits {
                line_waits = false;
                key = (key.0.max(line_depth), key.1.filter(|_| key.0 >= line_depth));
                let color = &self.lines.rgb[3 * at..3 * at + 3];
                (
                    std::array::from_fn(|channel| f32::from(color[channel]) / 255.0),
                    f32::from(self.lines.alpha[at]) / 255.0,
                )
            } else {
                break;
            };
            let share = (1.0 - front[3]) * opacity;
            for channel in 0..3 {
                front[channel] += share * color[channel];
            }
            front[3] += share;
            if front[3] >= FULL {
                break;
            }
        }
        let background = self.style.background.map(|part| f32::from(part) / 255.0);
        let rest = (1.0 - front[3]) * background[3];
        [
            front[0] + rest * background[0],
            front[1] + rest * background[1],
            front[2] + rest * background[2],
            front[3] + rest,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        CameraMode, ColorMap, Lighting, Opacities, RenderQuality, RepresentationMode,
        VectorDisplay, render_view,
        smooth::tests::{plain, sphere},
    };
    use isogaze_core::{Association, CellBlock, Dataset, vtk_xml::parse_vtu_ascii};

    fn traced(
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        style: &ViewStyle,
        size: [usize; 2],
        samples: u32,
    ) -> Vec<u8> {
        let running = CancellationToken::default();
        let model = TracedModel::build(snapshot, &running).unwrap();
        let mut picture = StillPicture::new(size, [0, 0]);
        for _ in 0..samples {
            assert!(picture.add_sample(&model, camera, size, style, 4, &running));
        }
        picture.pixels()
    }

    #[test]
    fn without_shadows_a_traced_picture_equals_the_drawn_one() {
        let mesh = include_str!("../../../fixtures/phase-02/f-mesh.vtu");
        let size = [240, 180];
        let mut drawn = Framebuffer::new(size[0], size[1]);
        for (source, smooth) in [(1.0, false), (0.4, false), (1.0, true)] {
            for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
                let snapshot = RenderSnapshot::build(
                    Arc::new(parse_vtu_ascii(mesh, 1).unwrap()),
                    None,
                    1,
                    RenderQuality::Exact,
                    Some((Association::Point, "pressure".into())),
                    VectorDisplay::Magnitude,
                    ColorMap::Viridis,
                    false,
                )
                .with_opacities(Opacities {
                    source,
                    ..Opacities::default()
                });
                let snapshot = if smooth {
                    snapshot.with_smooth_normals()
                } else {
                    snapshot
                };
                let mut camera = Camera {
                    mode,
                    ..Camera::default()
                };
                camera.reset_to_bounds(snapshot.radius);
                let style = ViewStyle {
                    representation: RepresentationMode::SurfaceWithEdges,
                    ..ViewStyle::default()
                };
                let pixels = traced(&snapshot, &camera, &style, size, 1);
                render_view(&snapshot, &camera, &style, &mut drawn);
                let different = pixels
                    .chunks(4)
                    .zip(drawn.rgb.chunks(3))
                    .filter(|(a, b)| a.iter().zip(b.iter()).any(|(a, b)| a.abs_diff(*b) > 3))
                    .count();
                let share = different as f64 / (size[0] * size[1]) as f64;
                assert!(share < 0.02, "{source} {smooth} {mode:?} {share}");
            }
        }
    }

    #[test]
    fn a_ball_above_a_plate_darkens_it_below_and_leaves_the_far_end_lit() {
        for scale in [1e-6, 1.0, 1e3] {
            let ball = sphere(16, 0.5);
            let mut points: Vec<[f64; 3]> = ball.points.to_vec();
            let first = points.len() as u64;
            points.extend([
                [-4.0, -4.0, -0.6],
                [4.0, -4.0, -0.6],
                [4.0, 4.0, -0.6],
                [-4.0, 4.0, -0.6],
            ]);
            let mut connectivity = ball.cells.connectivity.to_vec();
            connectivity.extend([0, 1, 2, 0, 2, 3].map(|corner| first + corner));
            let cells = connectivity.len() / 3;
            let dataset = Dataset::new(
                1,
                points
                    .iter()
                    .map(|point| point.map(|part| part * scale))
                    .collect(),
                CellBlock {
                    types: vec![5; cells].into(),
                    offsets: (1..=cells).map(|cell| 3 * cell as u64).collect(),
                    connectivity: connectivity.into(),
                },
                Vec::new(),
            )
            .unwrap();
            let snapshot = plain(dataset);
            let running = CancellationToken::default();
            let model = TracedModel::build(&snapshot, &running).unwrap();
            let height = 0.05 * f64::from(snapshot.radius) + -0.6 * scale;
            let light = |x: f32, y: f32, lighting: Lighting| {
                let origin = [x * scale as f32, y * scale as f32, height as f32];
                let origin: [f32; 3] = std::array::from_fn(|axis| {
                    (origin[axis] - snapshot.origin_f64[axis] as f32) * model.scale
                });
                let ray = Ray::new(origin, [0.0, 0.0, -1.0]);
                let style = ViewStyle {
                    lighting,
                    ..ViewStyle::default()
                };
                let hit = model.next_hit(&ray, (0.0, None), 1.0, &style).unwrap();
                (0..256)
                    .map(|index| {
                        let random = [2, 3, 5, 7].map(|base| radical_inverse(index + 1, base));
                        model.color(&ray, &hit, &style, random)[0]
                    })
                    .sum::<f32>()
                    / 256.0
            };
            let shadows = Lighting {
                shadows: true,
                occlusion: false,
            };
            let occlusion = Lighting {
                shadows: false,
                occlusion: true,
            };
            let below = [-0.6 * LIGHT[0] / LIGHT[2], -0.6 * LIGHT[1] / LIGHT[2]];
            let open = light(3.0, 3.0, Lighting::default());
            assert!((light(3.0, 3.0, shadows) - open).abs() < 1e-3);
            let ambient = AMBIENT / (AMBIENT + (1.0 - AMBIENT) * LIGHT[2]) * open;
            let shaded = light(below[0], below[1], shadows);
            assert!(
                (shaded - ambient).abs() < 1e-3,
                "{scale} {shaded} {ambient}"
            );
            assert!(light(0.0, 0.0, occlusion) < 0.8 * open);
            assert!(light(3.0, 3.0, occlusion) > 0.97 * open);
        }
    }

    #[test]
    fn a_clear_background_stays_clear_and_a_cancel_stops() {
        let snapshot = plain(sphere(12, 1.0));
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        let style = ViewStyle {
            background: [0; 4],
            ..ViewStyle::default()
        };
        let pixels = traced(&snapshot, &camera, &style, [60, 60], 4);
        assert_eq!(pixels[3], 0);
        assert_eq!(pixels[(30 * 60 + 30) * 4 + 3], 255);
        let stopped = CancellationToken::default();
        stopped.cancel();
        assert!(TracedModel::build(&snapshot, &stopped).is_none());
    }
}
