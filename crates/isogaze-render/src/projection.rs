use crate::{Camera, CameraMode, RenderSnapshot, cross3, dot3, norm3, sub3};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub origin: [usize; 2],
    pub size: [usize; 2],
}

#[derive(Debug, Clone, Copy)]
pub struct Projection {
    pub(crate) eye: [f32; 3],
    pub(crate) forward: [f32; 3],
    pub(crate) right: [f32; 3],
    pub(crate) up: [f32; 3],
    pub(crate) mode: CameraMode,
    pub(crate) focal: f32,
    pub(crate) aspect: f32,
    pub(crate) ortho_scale: f32,
    pub(crate) near: f32,
    pub(crate) far: f32,
    pub(crate) picture: [f32; 2],
    pub(crate) offset: [f32; 2],
    pub(crate) overlay_scale: f32,
    pub(crate) least_edge_offset: f32,
}

impl Projection {
    pub fn new(camera: &Camera, radius: f32, picture: [usize; 2]) -> Self {
        let eye = [
            camera.distance * camera.pitch.cos() * camera.yaw.cos(),
            camera.distance * camera.pitch.cos() * camera.yaw.sin(),
            camera.distance * camera.pitch.sin(),
        ];
        let forward = norm3([-eye[0], -eye[1], -eye[2]]);
        let right = norm3(cross3(forward, [0.0, 0.0, 1.0]));
        let up = cross3(right, forward);
        let half_view = (0.5 * camera.fov_y_rad).tan();
        let picture = picture.map(|side| side as f32);
        Self {
            eye,
            forward,
            right,
            up,
            mode: camera.mode,
            focal: 1.0 / half_view,
            aspect: (picture[0] / picture[1].max(1.0)).max(0.1),
            ortho_scale: camera.distance * half_view,
            near: camera.distance * 0.016,
            far: camera.distance + 8.0 * radius,
            picture,
            offset: std::array::from_fn(|axis| camera.screen_offset[axis] * picture[axis]),
            overlay_scale: camera.distance * 0.32,
            least_edge_offset: camera.distance * 0.000_032,
        }
    }

    pub(crate) fn moved(mut self, origin: [f32; 2]) -> Self {
        self.offset = [self.offset[0] - origin[0], self.offset[1] - origin[1]];
        self
    }

    pub(crate) fn pixel(&self, point: [f32; 3]) -> Option<[f32; 3]> {
        let relative = sub3(point, self.eye);
        let depth = dot3(relative, self.forward);
        if depth <= self.near {
            return None;
        }
        let (x, y) = (dot3(relative, self.right), dot3(relative, self.up));
        let (x, y) = match self.mode {
            CameraMode::Perspective => (
                (x * self.focal / self.aspect) / depth,
                y * self.focal / depth,
            ),
            CameraMode::Orthographic => {
                (x / (self.ortho_scale * self.aspect), y / self.ortho_scale)
            }
        };
        Some([
            (x * 0.5 + 0.5) * self.picture[0] + self.offset[0],
            (0.5 - y * 0.5) * self.picture[1] + self.offset[1],
            depth,
        ])
    }

    pub fn ray(&self, x: f32, y: f32) -> ([f32; 3], [f32; 3]) {
        let ndc_x = (x - self.offset[0]) / self.picture[0] * 2.0 - 1.0;
        let ndc_y = 1.0 - (y - self.offset[1]) / self.picture[1] * 2.0;
        let along = |across: f32, upward: f32, base: [f32; 3]| {
            std::array::from_fn(|axis| {
                base[axis] + across * self.right[axis] + upward * self.up[axis]
            })
        };
        match self.mode {
            CameraMode::Perspective => (
                self.eye,
                along(
                    ndc_x * self.aspect / self.focal,
                    ndc_y / self.focal,
                    self.forward,
                ),
            ),
            CameraMode::Orthographic => (
                along(
                    ndc_x * self.ortho_scale * self.aspect,
                    ndc_y * self.ortho_scale,
                    self.eye,
                ),
                self.forward,
            ),
        }
    }

    pub(crate) fn surface_weights(&self, weights: [f32; 3], depths: [f32; 3]) -> [f32; 3] {
        match self.mode {
            CameraMode::Perspective => {
                std::array::from_fn(|corner| weights[corner] * depths[0] / depths[corner])
            }
            CameraMode::Orthographic => weights,
        }
    }

    pub(crate) fn weighted_depth(&self, weights: [f32; 3], depths: [f32; 3]) -> f32 {
        let blend = |value: fn(f32) -> f32| {
            weights[0] * value(depths[0])
                + weights[1] * value(depths[1])
                + weights[2] * value(depths[2])
        };
        match self.mode {
            CameraMode::Perspective => 1.0 / blend(|depth| 1.0 / depth),
            CameraMode::Orthographic => blend(|depth| depth),
        }
    }
}

fn frame_points(snapshot: &RenderSnapshot) -> Vec<[f32; 3]> {
    let mut used = vec![false; snapshot.vertices.len()];
    for triangle in snapshot
        .triangles
        .iter()
        .filter(|triangle| triangle.opacity > 0)
    {
        for vertex in triangle.vertices {
            used[vertex as usize] = true;
        }
    }
    for edge in snapshot.edges.iter().filter(|edge| edge.opacity > 0) {
        for vertex in edge.vertices {
            used[vertex as usize] = true;
        }
    }
    for point in snapshot.points.iter().filter(|point| point.opacity > 0) {
        used[point.vertex as usize] = true;
    }
    snapshot
        .vertices
        .iter()
        .zip(used)
        .filter_map(|(&point, used)| used.then_some(point))
        .chain(
            snapshot
                .overlay_edges
                .iter()
                .flat_map(|edge| [edge.a, edge.b]),
        )
        .collect()
}

fn projected_bounds(projection: &Projection, points: &[[f32; 3]]) -> Option<[[f32; 2]; 2]> {
    let mut low = [f32::INFINITY; 2];
    let mut high = [f32::NEG_INFINITY; 2];
    for &point in points {
        let [x, y, _] = projection.pixel(point)?;
        for (axis, value) in [x, y].into_iter().enumerate() {
            low[axis] = low[axis].min(value);
            high[axis] = high[axis].max(value);
        }
    }
    (!points.is_empty()).then_some([low, high])
}

fn model_corners(snapshot: &RenderSnapshot) -> Vec<[f32; 3]> {
    let known = snapshot.bounds.iter().flat_map(|bounds| {
        [bounds.min, bounds.max].map(|corner| {
            std::array::from_fn(|axis| (corner[axis] - snapshot.origin_f64[axis]) as f32)
        })
    });
    let ends = known.chain(snapshot.vertices.iter().copied()).fold(
        None,
        |ends: Option<[[f32; 3]; 2]>, point| {
            let [low, high] = ends.unwrap_or([point; 2]);
            Some([
                std::array::from_fn(|axis| low[axis].min(point[axis])),
                std::array::from_fn(|axis| high[axis].max(point[axis])),
            ])
        },
    );
    ends.map_or_else(Vec::new, |ends| {
        (0..8)
            .map(|corner| std::array::from_fn(|axis| ends[corner >> axis & 1][axis]))
            .collect()
    })
}

impl Camera {
    pub fn frame_model(&mut self, snapshot: &RenderSnapshot, size: [usize; 2]) {
        self.frame_points(&model_corners(snapshot), snapshot.radius, size, false);
    }

    pub fn shows_model(&self, snapshot: &RenderSnapshot, size: [usize; 2]) -> bool {
        let projection = Projection::new(self, snapshot.radius, size);
        projected_bounds(&projection, &model_corners(snapshot)).is_some_and(|[low, high]| {
            (0..2).all(|axis| low[axis] >= 0.0 && high[axis] <= projection.picture[axis])
        })
    }

    pub fn frame_picture(&mut self, snapshot: &RenderSnapshot, size: [usize; 2], turns: bool) {
        self.frame_points(&frame_points(snapshot), snapshot.radius, size, turns);
    }

    fn frame_points(&mut self, points: &[[f32; 3]], radius: f32, size: [usize; 2], turns: bool) {
        const FRAME_FRACTION: f32 = 0.84;
        let draws = if turns { 24 } else { 1 };
        let mut distance = radius * 0.02;
        self.screen_offset = [0.0; 2];
        for step in 0..draws {
            let mut view = *self;
            view.yaw += std::f32::consts::TAU * step as f32 / draws as f32;
            let projection = Projection::new(&view, radius, size);
            let horizontal = projection.focal / (projection.aspect * FRAME_FRACTION);
            let vertical = projection.focal / FRAME_FRACTION;
            for &point in points {
                let screen = (dot3(point, projection.right).abs() * horizontal)
                    .max(dot3(point, projection.up).abs() * vertical);
                let depth = dot3(point, projection.forward);
                let required = if self.mode == CameraMode::Perspective {
                    screen - depth
                } else {
                    screen
                };
                distance = distance.max(required).max(-depth / 0.984);
            }
        }
        if distance.is_finite() && distance > radius * 0.02 {
            self.distance = distance * 1.025;
        } else {
            self.fit_to_picture(radius, size);
        }
        if !turns && points.len() > 1 {
            let mut near = radius * 0.02;
            let mut far = self.distance;
            for _ in 0..12 {
                self.distance = near.midpoint(far);
                let projection = Projection::new(self, radius, size);
                let inside = projected_bounds(&projection, points).is_some_and(|[min, max]| {
                    (0..2).all(|axis| {
                        max[axis] - min[axis] <= FRAME_FRACTION * projection.picture[axis]
                    })
                });
                if inside {
                    far = self.distance;
                } else {
                    near = self.distance;
                }
            }
            self.distance = far;
        }
        self.center_on_points(radius, size, points);
    }

    pub fn center_picture(&mut self, snapshot: &RenderSnapshot, size: [usize; 2]) {
        self.center_on_points(snapshot.radius, size, &frame_points(snapshot));
    }

    fn center_on_points(&mut self, radius: f32, size: [usize; 2], points: &[[f32; 3]]) {
        self.screen_offset = [0.0; 2];
        let view = Projection::new(self, radius, size);
        if let Some([low, high]) = projected_bounds(&view, points) {
            self.screen_offset = std::array::from_fn(|axis| {
                0.5 - low[axis].midpoint(high[axis]) / view.picture[axis]
            });
        }
    }
}

pub fn world_projection(
    camera: &Camera,
    snapshot: &crate::RenderSnapshot,
    size: [f32; 2],
) -> impl Fn([f64; 3]) -> Option<[f32; 2]> {
    let picture = size.map(|side| side.round().max(1.0) as usize);
    let projection = Projection::new(camera, snapshot.radius, picture);
    let origin = snapshot.origin_f64;
    move |point| {
        let [x, y, _] = projection.pixel(std::array::from_fn(|i| (point[i] - origin[i]) as f32))?;
        Some([
            x * size[0] / picture[0] as f32,
            y * size[1] / picture[1] as f32,
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_fills_a_centered_frame() {
        let mesh = crate::outer_faces::tests::box_of_hexahedra([7, 2, 1], 1.0);
        let parts = crate::smooth::tests::plain(mesh);
        let size = [1920, 1080];
        for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
            let mut camera = Camera {
                mode,
                ..Camera::default()
            };
            camera.frame_picture(&parts, size, false);
            let projection = Projection::new(&camera, parts.radius, size);
            let [low, high] = projected_bounds(&projection, &frame_points(&parts)).unwrap();
            let mut largest = 0.0_f32;
            for axis in 0..2 {
                assert!((low[axis] + high[axis] - size[axis] as f32).abs() < 0.001);
                largest = largest.max((high[axis] - low[axis]) / size[axis] as f32);
            }
            assert!((0.838..=0.841).contains(&largest));
        }
    }

    #[test]
    fn the_first_view_shows_every_corner_of_the_model_with_a_margin() {
        for sides in [[4, 4, 4], [40, 1, 1], [1, 1, 40], [20, 20, 1]] {
            for scale in [1e-6, 1.0, 1e3] {
                let mesh = crate::outer_faces::tests::box_of_hexahedra(sides, scale);
                let parts = crate::smooth::tests::plain(mesh);
                for size in [[1280, 800], [1900, 400], [500, 1300]] {
                    for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
                        for (yaw, pitch) in [(0.65, 0.5), (0.0, 0.0), (1.57, 0.0), (0.0, 1.44)] {
                            let mut camera = Camera {
                                mode,
                                yaw,
                                pitch,
                                ..Camera::default()
                            };
                            camera.frame_model(&parts, size);
                            let view = Projection::new(&camera, parts.radius, size);
                            let [low, high] =
                                projected_bounds(&view, &model_corners(&parts)).unwrap();
                            for axis in 0..2 {
                                let margin = 0.079 * size[axis] as f32;
                                assert!(
                                    low[axis] >= margin && high[axis] <= size[axis] as f32 - margin,
                                    "{sides:?} {scale} {size:?} {mode:?} {low:?} {high:?}"
                                );
                            }
                            assert!(camera.shows_model(&parts, size));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_ray_through_a_pixel_reaches_the_point_that_projects_there() {
        for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
            for scale in [1e-6_f32, 1.0, 1e3] {
                let mut camera = Camera {
                    mode,
                    ..Camera::default()
                };
                camera.reset_to_bounds(scale);
                let projection = Projection::new(&camera, scale, [640, 360]).moved([100.0, 40.0]);
                let point = [0.3 * scale, -0.2 * scale, 0.1 * scale];
                let [x, y, depth] = projection.pixel(point).unwrap();
                let (origin, direction) = projection.ray(x, y);
                for axis in 0..3 {
                    let reached = origin[axis] + depth * direction[axis];
                    assert!((reached - point[axis]).abs() < 2e-5 * scale, "{mode:?}");
                }
            }
        }
    }
}
