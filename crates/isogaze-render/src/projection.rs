use crate::{Camera, CameraMode, cross3, dot3, norm3, sub3};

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
            offset: [0.0; 2],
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
