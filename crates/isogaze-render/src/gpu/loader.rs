use super::MOVING_LAYERS;
use super::scene::{CARD_PATIENCE, Patience, wait_without_blocking_others};
use super::{
    CancellationToken, GpuError, GpuRenderer, Loading, NO_PRIMITIVE, SceneBuffers, begin, guarded,
};
use crate::{Camera, Projection, RenderSnapshot, RepresentationMode, ViewStyle};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

const TRIANGLES_IN_A_PART: u32 = 500_000;
const TIMING_SIZE: [u32; 2] = [256, 256];

pub struct SceneLoader {
    renderer: GpuRenderer,
}

pub struct LoadedPicture {
    snapshot: Arc<RenderSnapshot>,
    scenes: Vec<(Arc<RenderSnapshot>, SceneBuffers)>,
    pub turning_cost: TurningCost,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TurningCost {
    surface: Duration,
    lines_per_triangle: f32,
}

impl TurningCost {
    pub fn of(&self, style: &ViewStyle, is_see_through: bool) -> Duration {
        let with_lines = match style.representation {
            RepresentationMode::Surface => 1.0,
            _ => 1.0 + 2.0 * self.lines_per_triangle,
        };
        let layers = if is_see_through || style.opacity < 1.0 {
            1 + MOVING_LAYERS
        } else {
            1
        };
        self.surface.mul_f32(with_lines * layers as f32)
    }
}

impl LoadedPicture {
    pub fn snapshot(&self) -> &Arc<RenderSnapshot> {
        &self.snapshot
    }
}

impl GpuRenderer {
    pub fn loader(&self) -> SceneLoader {
        SceneLoader {
            renderer: Self::with_pipelines(
                self.device.clone(),
                self.queue.clone(),
                Arc::clone(&self.pipelines),
                Arc::clone(&self.is_lost),
                self.software_backend,
            ),
        }
    }

    pub fn forget_pictures(&mut self) {
        self.scenes.clear();
    }

    pub fn show_loaded(&mut self, picture: LoadedPicture) -> Result<(), GpuError> {
        self.check_lost()?;
        self.scenes.clear();
        for (snapshot, buffers) in picture.scenes {
            self.add_scene(&snapshot, buffers)?;
        }
        Ok(())
    }

    fn draw_part(
        &self,
        snapshot: &RenderSnapshot,
        triangles: std::ops::Range<u32>,
        [color, depth]: [&wgpu::TextureView; 2],
        cancellation: &CancellationToken,
    ) -> Result<(), GpuError> {
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        let projection = Projection::new(
            &camera,
            snapshot.radius,
            TIMING_SIZE.map(|side| side as usize),
        );
        let frame = super::Frame::new(
            snapshot,
            &camera,
            &projection,
            &ViewStyle::default(),
            TIMING_SIZE,
            0,
            false,
        );
        self.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let scene = self.current_scene()?;
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = begin(
                &mut encoder,
                &[(
                    color,
                    wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(NO_PRIMITIVE),
                        ..wgpu::Color::BLACK
                    }),
                )],
                Some(depth),
            );
            pass.set_bind_group(0, &scene.group, &[]);
            pass.set_pipeline(&self.pipelines.pick_triangles);
            pass.draw(triangles.start * 3..triangles.end * 3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
        wait_without_blocking_others(
            &self.device,
            &self.queue,
            &Patience {
                cancellation,
                is_lost: &self.is_lost,
                limit: CARD_PATIENCE,
            },
        )
    }
}

impl SceneLoader {
    pub fn load(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        cancellation: &CancellationToken,
    ) -> Result<LoadedPicture, GpuError> {
        self.renderer.check_lost()?;
        let mut scenes = Vec::new();
        let device = self.renderer.device.clone();
        for shown in [Some(snapshot), snapshot.for_turning()]
            .into_iter()
            .flatten()
        {
            let buffers = guarded(&device, || {
                Loading {
                    device: &self.renderer.device,
                    queue: &self.renderer.queue,
                    cancellation,
                    is_lost: &self.renderer.is_lost,
                }
                .scene(shown)
            })?;
            scenes.push((Arc::clone(shown), buffers));
        }
        let turning_cost = if snapshot.for_turning().is_some() {
            TurningCost {
                surface: self.time_a_frame(snapshot, scenes[0].1.clone(), cancellation)?,
                lines_per_triangle: snapshot.edges.len() as f32
                    / snapshot.triangles.len().max(1) as f32,
            }
        } else {
            TurningCost::default()
        };
        Ok(LoadedPicture {
            snapshot: Arc::clone(snapshot),
            scenes,
            turning_cost,
        })
    }

    fn time_a_frame(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        buffers: SceneBuffers,
        cancellation: &CancellationToken,
    ) -> Result<Duration, GpuError> {
        let color = self
            .renderer
            .view(TIMING_SIZE, wgpu::TextureFormat::R32Uint);
        let depth = self
            .renderer
            .view(TIMING_SIZE, wgpu::TextureFormat::Depth32Float);
        self.renderer.scenes.clear();
        self.renderer.add_scene(snapshot, buffers)?;
        let count = snapshot.triangles.len() as u32;
        let mut total = Duration::ZERO;
        for is_timed in [false, true] {
            for first in (0..count).step_by(TRIANGLES_IN_A_PART as usize) {
                let started = Instant::now();
                let part = first..count.min(first + TRIANGLES_IN_A_PART);
                self.renderer
                    .draw_part(snapshot, part, [&color, &depth], cancellation)?;
                if is_timed {
                    total += started.elapsed();
                }
            }
        }
        self.renderer.scenes.clear();
        Ok(total)
    }
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;
