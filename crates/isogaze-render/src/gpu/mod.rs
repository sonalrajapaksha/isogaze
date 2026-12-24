mod loader;
mod pipelines;
mod scene;
mod volume;

use crate::{
    Camera, CameraMode, Projection, RenderSnapshot, RepresentationMode, ViewStyle, axis_markers,
    software::{LIGHT, PEELED_LAYERS, march_steps},
    traced::{LIGHT_SPREAD, lean},
};
use bytemuck::{Pod, Zeroable};
use isogaze_core::graph::CancellationToken;
pub use loader::{LoadedPicture, SceneLoader, TurningCost};
use pipelines::Pipelines;
use scene::{CARD_PATIENCE, GpuScene, Loading, SceneBuffers};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};
use thiserror::Error;

pub const SETTLED_SAMPLES: u32 = 16;
const SHADOW_SIDE: u32 = 2048;
const MOVING_LAYERS: usize = 4;
const NO_PRIMITIVE: u32 = u32::MAX;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum GpuError {
    #[error("no graphics card is available: {0}")]
    NoDevice(String),
    #[error("the graphics card cannot run the 3D view: {0}")]
    Unsupported(String),
    #[error("the model needs {bytes} bytes in one buffer, and the graphics card allows {most}")]
    TooLarge { bytes: u64, most: u64 },
    #[error("the graphics card stopped: {0}")]
    Device(String),
    #[error("the upload to the graphics card was stopped")]
    Stopped,
}

impl GpuError {
    fn lost() -> Self {
        Self::Device("the device was lost".into())
    }

    fn silent(waited: std::time::Duration) -> Self {
        Self::Device(format!(
            "it did not finish its work in {} seconds",
            waited.as_secs()
        ))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    eye_near: [f32; 4],
    forward_far: [f32; 4],
    right_scale: [f32; 4],
    up_scale: [f32; 4],
    picture_offset: [f32; 4],
    target_line_opacity: [f32; 4],
    lifts: [f32; 4],
    wire: [f32; 4],
    flags: [u32; 4],
    counts: [u32; 4],
    axis_points: [[f32; 4]; 4],
    axis_colors: [[f32; 4]; 3],
    march: [f32; 4],
    model: [f32; 4],
}

fn with_fourth([x, y, z]: [f32; 3], w: f32) -> [f32; 4] {
    [x, y, z, w]
}

fn channels(color: [u8; 3]) -> [f32; 3] {
    color.map(|channel| f32::from(channel) / 255.0)
}

impl Frame {
    fn new(
        snapshot: &RenderSnapshot,
        camera: &Camera,
        projection: &Projection,
        style: &ViewStyle,
        size: [u32; 2],
        sample: u32,
        shows_axes: bool,
    ) -> Self {
        let (across, upward) = match projection.mode {
            CameraMode::Perspective => (projection.focal / projection.aspect, projection.focal),
            CameraMode::Orthographic => (
                1.0 / (projection.ortho_scale * projection.aspect),
                1.0 / projection.ortho_scale,
            ),
        };
        let shown_kinds = [
            crate::EdgeKind::Skin,
            crate::EdgeKind::Shell,
            crate::EdgeKind::Line,
        ]
        .into_iter()
        .enumerate()
        .filter(|&(_, kind)| snapshot.shows_edge(kind, style.representation))
        .fold(0b11000, |mask, (bit, _)| mask | 1 << bit);
        let mut axis_points = [[0.0; 4]; 4];
        let mut axis_colors = [[0.0; 4]; 3];
        if shows_axes {
            let picture = projection.picture.map(|side| side as usize);
            let (origin, axes) =
                axis_markers(camera, picture[0], picture[1], style.has_light_background());
            axis_points[0] = [origin[0], origin[1], style.line_scale, 0.0];
            for (index, (end, color)) in axes.into_iter().enumerate() {
                axis_points[index + 1] = [end[0], end[1], 0.0, 0.0];
                axis_colors[index] = with_fourth(channels(color), 1.0);
            }
        }
        Self {
            eye_near: with_fourth(projection.eye, projection.near),
            forward_far: with_fourth(projection.forward, projection.far),
            right_scale: with_fourth(projection.right, across),
            up_scale: with_fourth(projection.up, upward),
            picture_offset: [
                projection.picture[0],
                projection.picture[1],
                projection.offset[0],
                projection.offset[1],
            ],
            target_line_opacity: [
                size[0] as f32,
                size[1] as f32,
                style.line_scale,
                style.opacity.clamp(0.0, 1.0),
            ],
            lifts: [
                projection.overlay_scale,
                projection.least_edge_offset,
                f32::from(u8::from(style.moving)),
                0.0,
            ],
            wire: style
                .wire_color()
                .map_or([0.0; 4], |color| with_fourth(channels(color), 1.0)),
            flags: [
                shown_kinds,
                u32::from(style.representation == RepresentationMode::Points),
                u32::from(projection.mode == CameraMode::Orthographic),
                u32::from(style.moving && camera.distance > snapshot.radius),
            ],
            counts: [
                snapshot.triangles.len() as u32,
                (snapshot.points.len() + snapshot.glyphs.len()) as u32,
                0,
                0,
            ],
            axis_points,
            axis_colors,
            march: {
                let (stride, offset) = march_steps(sample, style.moving);
                [stride, offset, 0.0, 0.0]
            },
            model: [
                snapshot.radius,
                f32::from(
                    u8::from(style.lighting.occlusion) | u8::from(style.lighting.shadows) << 1,
                ),
                sample as f32,
                f32::from(u8::from(snapshot.smooth_normals.is_some())),
            ],
        }
    }
}

struct Layer {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    order: wgpu::TextureView,
}

struct LayerTargets {
    layers: [Layer; 2],
    nearest: wgpu::TextureView,
    behind: [wgpu::BindGroup; 2],
    blended: [wgpu::BindGroup; 2],
    between: [wgpu::BindGroup; 2],
    front: wgpu::TextureView,
    front_source: wgpu::BindGroup,
}

struct Targets {
    size: [u32; 2],
    color: wgpu::TextureView,
    color_source: wgpu::BindGroup,
    depth: wgpu::TextureView,
    average: wgpu::TextureView,
    average_source: wgpu::BindGroup,
    output: wgpu::Texture,
    output_view: wgpu::TextureView,
    layers: Option<LayerTargets>,
}

pub struct GpuRenderer {
    software_backend: Option<wgpu::Backend>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: Arc<Pipelines>,
    frame: wgpu::Buffer,
    light: wgpu::Buffer,
    lights: wgpu::BindGroup,
    shadow: Option<wgpu::TextureView>,
    scenes: Vec<(Weak<RenderSnapshot>, GpuScene)>,
    current: usize,
    targets: Option<Targets>,
    is_lost: Arc<AtomicBool>,
}

pub fn device_descriptor(adapter: &wgpu::Adapter) -> wgpu::DeviceDescriptor<'static> {
    let offered = adapter.limits();
    let base = if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults()
    } else {
        wgpu::Limits::default()
    };
    wgpu::DeviceDescriptor {
        label: Some("Isogaze 3D view"),
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: offered.max_texture_dimension_2d.min(8192),
            max_buffer_size: offered.max_buffer_size,
            max_storage_buffer_binding_size: offered.max_storage_buffer_binding_size,
            max_storage_buffers_per_shader_stage: offered
                .max_storage_buffers_per_shader_stage
                .min(8),
            ..base
        },
        ..Default::default()
    }
}

pub fn requests_software_adapter() -> bool {
    std::env::var_os("ISOGAZE_SOFTWARE_GPU").is_some_and(|value| value == "1")
}

impl GpuRenderer {
    pub(crate) fn software_backend(&self) -> Option<wgpu::Backend> {
        self.software_backend
    }

    pub fn without_window() -> Result<Self, GpuError> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let software = requests_software_adapter();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: software,
            ..Default::default()
        }))
        .map_err(|error| GpuError::NoDevice(error.to_string()))?;
        let is_software = adapter.get_info().device_type == wgpu::DeviceType::Cpu;
        if is_software && !software {
            return Err(GpuError::NoDevice(
                "only a software driver was found".into(),
            ));
        }
        if software && !is_software {
            return Err(GpuError::NoDevice(
                "no software graphics adapter was found".into(),
            ));
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&device_descriptor(&adapter)))
                .map_err(|error| GpuError::NoDevice(error.to_string()))?;
        Self::new(&adapter, device, queue)
    }

    pub fn new(
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
    ) -> Result<Self, GpuError> {
        let supported = adapter.get_downlevel_capabilities().flags;
        if !supported.contains(wgpu::DownlevelFlags::VERTEX_STORAGE)
            || device.limits().max_storage_buffers_per_shader_stage < 5
        {
            return Err(GpuError::Unsupported(
                "it has no storage buffers for vertices".into(),
            ));
        }
        let is_lost = Arc::new(AtomicBool::new(false));
        let lost = Arc::clone(&is_lost);
        device.set_device_lost_callback(move |_, _| lost.store(true, Ordering::Release));
        let pipelines = Arc::new(guarded(&device, || Ok(Pipelines::new(&device)))?);
        let info = adapter.get_info();
        let software_backend = (info.device_type == wgpu::DeviceType::Cpu).then_some(info.backend);
        Ok(Self::with_pipelines(
            device,
            queue,
            pipelines,
            is_lost,
            software_backend,
        ))
    }

    fn with_pipelines(
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipelines: Arc<Pipelines>,
        is_lost: Arc<AtomicBool>,
        software_backend: Option<wgpu::Backend>,
    ) -> Self {
        let frame = scene::frame_buffer::<Frame>(&device);
        let light = scene::frame_buffer::<Frame>(&device);
        let lights = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lights"),
            layout: &pipelines.lights_layout,
            entries: &[(0, &frame), (1, &light)].map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding,
                resource: buffer.as_entire_binding(),
            }),
        });
        Self {
            software_backend,
            device,
            queue,
            pipelines,
            frame,
            light,
            lights,
            shadow: None,
            scenes: Vec::new(),
            current: 0,
            targets: None,
            is_lost,
        }
    }

    pub fn is_lost(&self) -> bool {
        self.is_lost.load(Ordering::Acquire)
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn output(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|targets| &targets.output_view)
    }

    pub fn scene_bytes(&self) -> u64 {
        self.scenes.iter().map(|(_, scene)| scene.bytes).sum()
    }

    pub fn has_size(&self, size: [usize; 2]) -> bool {
        self.targets
            .as_ref()
            .is_some_and(|targets| targets.size == size.map(|side| side as u32))
    }

    pub fn draw(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        style: &ViewStyle,
        size: [usize; 2],
        samples: std::ops::Range<u32>,
    ) -> Result<(), GpuError> {
        let projection = Projection::new(camera, snapshot.radius, size);
        self.draw_projected(snapshot, camera, &projection, style, size, samples, true)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_projected(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        projection: &Projection,
        style: &ViewStyle,
        size: [usize; 2],
        samples: std::ops::Range<u32>,
        shows_axes: bool,
    ) -> Result<(), GpuError> {
        self.check_lost()?;
        let size = size.map(|side| side as u32);
        self.upload(snapshot)?;
        let has_surfaces = style.opacity < 1.0 || self.current_scene()?.is_see_through;
        self.prepare(snapshot, size, has_surfaces || snapshot.volume.is_some())?;
        let device = self.device.clone();
        if style.lighting.is_on() && self.shadow.is_none() {
            self.shadow = Some(guarded(&device, || {
                Ok(self.view([SHADOW_SIDE; 2], wgpu::TextureFormat::Depth32Float))
            })?);
        }
        guarded(&device, || {
            for sample in samples {
                let [x, y] = sample_shift(sample);
                let frame = Frame::new(
                    snapshot,
                    camera,
                    &projection.moved([x, y]),
                    style,
                    size,
                    sample,
                    shows_axes,
                );
                self.queue
                    .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
                if style.lighting.shadows {
                    self.aim_light(snapshot, style, sample);
                }
                self.draw_sample(style, sample, has_surfaces, shows_axes);
            }
            Ok(())
        })?;
        self.check_lost()
    }

    pub fn pick(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        style: &ViewStyle,
        picture: [usize; 2],
        [x, y]: [usize; 2],
    ) -> Result<Option<u32>, GpuError> {
        self.check_lost()?;
        self.upload(snapshot)?;
        let projection =
            Projection::new(camera, snapshot.radius, picture).moved([x as f32, y as f32]);
        let frame = Frame::new(snapshot, camera, &projection, style, [1, 1], 0, false);
        self.queue
            .write_buffer(&self.frame, 0, bytemuck::bytes_of(&frame));
        let order = self.texture([1, 1], wgpu::TextureFormat::R32Uint);
        let depth = self.view([1, 1], wgpu::TextureFormat::Depth32Float);
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = begin(
                &mut encoder,
                &[(
                    &order.create_view(&Default::default()),
                    wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(NO_PRIMITIVE),
                        ..wgpu::Color::BLACK
                    }),
                )],
                Some(&depth),
            );
            let scene = self.current_scene()?;
            pass.set_bind_group(0, &scene.group, &[]);
            pass.set_pipeline(&self.pipelines.pick_triangles);
            pass.draw(first_vertex(scene, style)..scene.triangles * 3, 0..1);
            pass.set_pipeline(&self.pipelines.pick_points);
            pass.draw(0..scene.shown_points(style) * 6, 0..1);
        }
        let bytes = self.read_texture(encoder, &order, [1, 1])?;
        let primitive = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        Ok((primitive != NO_PRIMITIVE).then_some(primitive))
    }

    pub fn read_pixels(&self) -> Result<Vec<u8>, GpuError> {
        let targets = self
            .targets
            .as_ref()
            .ok_or_else(|| GpuError::Device("nothing was drawn".into()))?;
        let encoder = self.device.create_command_encoder(&Default::default());
        self.read_texture(encoder, &targets.output, targets.size)
    }

    pub fn wait(&self) -> Result<(), GpuError> {
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(CARD_PATIENCE),
            })
            .map(|_| ())
            .map_err(|error| match error {
                wgpu::PollError::Timeout => GpuError::silent(CARD_PATIENCE),
                error => GpuError::Device(error.to_string()),
            })
    }

    fn check_lost(&self) -> Result<(), GpuError> {
        if self.is_lost() {
            return Err(GpuError::lost());
        }
        Ok(())
    }

    fn current_scene(&self) -> Result<&GpuScene, GpuError> {
        self.scenes
            .get(self.current)
            .map(|(_, scene)| scene)
            .ok_or_else(|| GpuError::Device("the model is not on the graphics card".into()))
    }

    fn upload(&mut self, snapshot: &Arc<RenderSnapshot>) -> Result<(), GpuError> {
        let known = self
            .scenes
            .iter()
            .position(|(known, _)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(snapshot)));
        if let Some(index) = known {
            self.current = index;
            return Ok(());
        }
        self.scenes.clear();
        let buffers = guarded(&self.device, || {
            Loading {
                device: &self.device,
                queue: &self.queue,
                cancellation: &CancellationToken::default(),
                is_lost: &self.is_lost,
            }
            .scene(snapshot)
        })?;
        self.add_scene(snapshot, buffers)
    }

    fn add_scene(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        buffers: SceneBuffers,
    ) -> Result<(), GpuError> {
        let scene = guarded(&self.device, || {
            GpuScene::new(
                (&self.device, &self.queue),
                (&self.pipelines.scene_layout, &self.pipelines.volume_layout),
                [&self.frame, &self.light],
                wgpu::BufferSize::new(size_of::<Frame>() as u64)
                    .ok_or_else(|| GpuError::Device("the frame has no size".into()))?,
                snapshot,
                buffers,
            )
        })?;
        self.current = self.scenes.len();
        self.scenes.push((Arc::downgrade(snapshot), scene));
        Ok(())
    }

    fn prepare(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        size: [u32; 2],
        needs_layers: bool,
    ) -> Result<(), GpuError> {
        self.upload(snapshot)?;
        let is_ready = self.targets.as_ref().is_some_and(|targets| {
            targets.size == size && (targets.layers.is_some() || !needs_layers)
        });
        if !is_ready {
            let layers_only = self
                .targets
                .as_ref()
                .is_some_and(|targets| targets.size == size);
            let device = self.device.clone();
            guarded(&device, || {
                if !layers_only {
                    self.targets = None;
                    self.targets = Some(self.new_targets(size));
                }
                if needs_layers && let Some(mut targets) = self.targets.take() {
                    targets.layers = Some(self.new_layers(&targets));
                    self.targets = Some(targets);
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    fn texture(&self, [width, height]: [u32; 2], format: wgpu::TextureFormat) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn view(&self, size: [u32; 2], format: wgpu::TextureFormat) -> wgpu::TextureView {
        self.texture(size, format).create_view(&Default::default())
    }

    fn source(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipelines.source_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }

    fn new_targets(&self, size: [u32; 2]) -> Targets {
        let color = self.view(size, wgpu::TextureFormat::Rgba8Unorm);
        let average = self.view(size, wgpu::TextureFormat::Rgba16Float);
        let output = self.texture(size, wgpu::TextureFormat::Rgba8Unorm);
        Targets {
            size,
            color_source: self.source(&color),
            color,
            depth: self.view(size, wgpu::TextureFormat::Depth32Float),
            average_source: self.source(&average),
            average,
            output_view: output.create_view(&Default::default()),
            output,
            layers: None,
        }
    }

    fn new_layers(&self, targets: &Targets) -> LayerTargets {
        let size = targets.size;
        let layers = std::array::from_fn(|_| Layer {
            color: self.view(size, wgpu::TextureFormat::Rgba8Unorm),
            depth: self.view(size, wgpu::TextureFormat::R32Float),
            order: self.view(size, wgpu::TextureFormat::R32Uint),
        });
        let joined = |layout, views: [&wgpu::TextureView; 3]| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout,
                entries: &views
                    .into_iter()
                    .enumerate()
                    .map(|(binding, view)| wgpu::BindGroupEntry {
                        binding: binding as u32,
                        resource: wgpu::BindingResource::TextureView(view),
                    })
                    .collect::<Vec<_>>(),
            })
        };
        let behind = std::array::from_fn(|index| {
            let layer: &Layer = &layers[index];
            joined(
                &self.pipelines.layer_layout,
                [&targets.depth, &layer.depth, &layer.order],
            )
        });
        let between = std::array::from_fn(|last| {
            joined(
                &self.pipelines.between_layout,
                [&targets.depth, &layers[last].depth, &layers[1 - last].depth],
            )
        });
        let front = self.view(size, wgpu::TextureFormat::Rgba16Float);
        LayerTargets {
            blended: std::array::from_fn(|index| self.source(&layers[index].color)),
            layers,
            nearest: self.view(size, wgpu::TextureFormat::Depth32Float),
            behind,
            between,
            front_source: self.source(&front),
            front,
        }
    }

    fn draw_sample(&self, style: &ViewStyle, sample: u32, has_surfaces: bool, shows_axes: bool) {
        let (Some(targets), Some((_, scene))) = (&self.targets, self.scenes.get(self.current))
        else {
            return;
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = begin(
                &mut encoder,
                &[(&targets.color, wgpu::LoadOp::Clear(background(style)))],
                Some(&targets.depth),
            );
            pass.set_bind_group(0, &scene.group, &[]);
            pass.set_pipeline(&self.pipelines.solid_triangles);
            pass.draw(first_vertex(scene, style)..scene.triangles * 3, 0..1);
        }
        self.shade(&mut encoder, targets, scene, style);
        {
            let mut pass = begin_on(
                &mut encoder,
                &[(&targets.color, wgpu::LoadOp::Load)],
                Some((&targets.depth, wgpu::LoadOp::Load)),
            );
            pass.set_bind_group(0, &scene.group, &[]);
            pass.set_pipeline(&self.pipelines.solid_lines);
            pass.draw(0..scene.shown_lines(style) * 6, 0..1);
            pass.set_pipeline(&self.pipelines.solid_points);
            pass.draw(0..scene.shown_points(style) * 6, 0..1);
        }
        if (has_surfaces || scene.volume.is_some())
            && let Some(layers) = &targets.layers
        {
            self.draw_layers(&mut encoder, targets, layers, scene, style, has_surfaces);
        }
        if shows_axes && targets.size.iter().all(|&side| side >= 80) {
            let mut pass = begin(&mut encoder, &[(&targets.color, wgpu::LoadOp::Load)], None);
            pass.set_bind_group(0, &scene.group, &[]);
            pass.set_pipeline(&self.pipelines.axes);
            pass.draw(0..18, 0..1);
        }
        {
            let mut pass = begin(
                &mut encoder,
                &[(
                    &targets.average,
                    if sample == 0 {
                        wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                    } else {
                        wgpu::LoadOp::Load
                    },
                )],
                None,
            );
            pass.set_blend_constant(wgpu::Color {
                r: 1.0 / f64::from(sample + 1),
                g: 1.0 / f64::from(sample + 1),
                b: 1.0 / f64::from(sample + 1),
                a: 1.0 / f64::from(sample + 1),
            });
            pass.set_pipeline(&self.pipelines.add_to_average);
            pass.set_bind_group(0, &targets.color_source, &[]);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = begin(
                &mut encoder,
                &[(
                    &targets.output_view,
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                )],
                None,
            );
            pass.set_pipeline(&self.pipelines.copy);
            pass.set_bind_group(0, &targets.average_source, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

    fn aim_light(&self, snapshot: &RenderSnapshot, style: &ViewStyle, sample: u32) {
        let direction = if sample == 0 {
            LIGHT
        } else {
            let [across, turn] = [2, 3].map(|base| radical_inverse(sample, base));
            lean(LIGHT, LIGHT_SPREAD * across.sqrt(), turn)
        };
        let camera = Camera {
            yaw: direction[1].atan2(direction[0]),
            pitch: direction[2].asin(),
            distance: 2.0 * snapshot.radius,
            mode: CameraMode::Orthographic,
            fov_y_rad: 2.0 * 0.55_f32.atan(),
            screen_offset: [0.0; 2],
        };
        let size = [SHADOW_SIDE; 2];
        let projection = Projection::new(&camera, snapshot.radius, size.map(|side| side as usize));
        let style = ViewStyle {
            moving: false,
            ..*style
        };
        let frame = Frame::new(snapshot, &camera, &projection, &style, size, 0, false);
        self.queue
            .write_buffer(&self.light, 0, bytemuck::bytes_of(&frame));
    }

    fn shade(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        scene: &GpuScene,
        style: &ViewStyle,
    ) {
        let Some(shadow) = self.shadow.as_ref().filter(|_| style.lighting.is_on()) else {
            return;
        };
        if style.lighting.shadows {
            let mut pass = begin(encoder, &[], Some(shadow));
            pass.set_bind_group(0, &scene.light_group, &[]);
            pass.set_pipeline(&self.pipelines.cast_shadows);
            pass.draw(first_vertex(scene, style)..scene.triangles * 3, 0..1);
        }
        let depths = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("depths"),
            layout: &self.pipelines.depths_layout,
            entries: &[(0, &targets.depth), (1, shadow)].map(|(binding, view)| {
                wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(view),
                }
            }),
        });
        let mut pass = begin(encoder, &[(&targets.color, wgpu::LoadOp::Load)], None);
        pass.set_pipeline(&self.pipelines.shade);
        pass.set_bind_group(0, &self.lights, &[]);
        pass.set_bind_group(1, &depths, &[]);
        pass.draw(0..3, 0..1);
    }

    fn draw_layers(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        layers: &LayerTargets,
        scene: &GpuScene,
        style: &ViewStyle,
        has_surfaces: bool,
    ) {
        let march = |encoder: &mut _, last: usize, pipeline| {
            if let Some(volume) = &scene.volume {
                let mut pass = begin(encoder, &[(&layers.front, wgpu::LoadOp::Load)], None);
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &volume.group, &[]);
                pass.set_bind_group(1, &layers.between[last], &[]);
                pass.draw(0..3, 0..1);
            }
        };
        let clear = |value: f64| {
            wgpu::LoadOp::Clear(wgpu::Color {
                r: value,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            })
        };
        begin(
            encoder,
            &[
                (&layers.layers[1].depth, clear(2.0)),
                (&layers.layers[1].order, clear(0.0)),
                (&layers.front, clear(0.0)),
            ],
            None,
        );
        let count = if !has_surfaces {
            0
        } else if style.moving {
            MOVING_LAYERS
        } else {
            PEELED_LAYERS
        };
        for index in 0..count {
            let (current, last) = (index % 2, (index + 1) % 2);
            let layer = &layers.layers[current];
            {
                let mut pass = begin(
                    encoder,
                    &[
                        (&layer.color, clear(0.0)),
                        (&layer.depth, clear(-1.0)),
                        (&layer.order, clear(f64::from(NO_PRIMITIVE))),
                    ],
                    Some(&layers.nearest),
                );
                pass.set_bind_group(0, &scene.group, &[]);
                pass.set_bind_group(1, &layers.behind[last], &[]);
                pass.set_pipeline(&self.pipelines.peel_triangles);
                pass.draw(first_vertex(scene, style)..scene.triangles * 3, 0..1);
                pass.set_pipeline(&self.pipelines.peel_points);
                pass.draw(0..scene.shown_points(style) * 6, 0..1);
                pass.set_pipeline(&self.pipelines.peel_lines);
                pass.draw(0..scene.shown_lines(style) * 6, 0..1);
            }
            march(encoder, last, &self.pipelines.march_to_layer);
            let mut pass = begin(encoder, &[(&layers.front, wgpu::LoadOp::Load)], None);
            pass.set_pipeline(&self.pipelines.blend_behind);
            pass.set_bind_group(0, &layers.blended[current], &[]);
            pass.draw(0..3, 0..1);
        }
        march(encoder, (count + 1) % 2, &self.pipelines.march_to_end);
        let mut pass = begin(encoder, &[(&targets.color, wgpu::LoadOp::Load)], None);
        pass.set_pipeline(&self.pipelines.blend_in_front);
        pass.set_bind_group(0, &layers.front_source, &[]);
        pass.draw(0..3, 0..1);
    }

    fn read_texture(
        &self,
        mut encoder: wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        [width, height]: [u32; 2],
    ) -> Result<Vec<u8>, GpuError> {
        let row = width * 4;
        let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("picture"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.wait()?;
        receiver
            .recv()
            .map_err(|error| GpuError::Device(error.to_string()))?
            .map_err(|error| GpuError::Device(error.to_string()))?;
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|error| GpuError::Device(error.to_string()))?;
        Ok(mapped
            .chunks(padded as usize)
            .flat_map(|line| line[..row as usize].iter().copied())
            .collect())
    }
}

fn first_vertex(scene: &GpuScene, style: &ViewStyle) -> u32 {
    if style.representation.fills_faces() {
        0
    } else {
        scene.first_contour_triangle * 3
    }
}

fn background(style: &ViewStyle) -> wgpu::Color {
    let [red, green, blue, alpha] = style.background.map(|part| f64::from(part) / 255.0);
    wgpu::Color {
        r: red * alpha,
        g: green * alpha,
        b: blue * alpha,
        a: alpha,
    }
}

pub(crate) fn sample_shift(sample: u32) -> [f32; 2] {
    if sample == 0 {
        return [0.0; 2];
    }
    [2, 3].map(|base| radical_inverse(sample, base) - 0.5)
}

pub(crate) fn radical_inverse(mut index: u32, base: u32) -> f32 {
    let (mut inverse, mut share) = (0.0, 1.0);
    while index > 0 {
        share /= base as f32;
        inverse += share * (index % base) as f32;
        index /= base;
    }
    inverse
}

fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    colors: &[(&wgpu::TextureView, wgpu::LoadOp<wgpu::Color>)],
    depth: Option<&wgpu::TextureView>,
) -> wgpu::RenderPass<'a> {
    begin_on(
        encoder,
        colors,
        depth.map(|view| (view, wgpu::LoadOp::Clear(0.0))),
    )
}

fn begin_on<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    colors: &[(&wgpu::TextureView, wgpu::LoadOp<wgpu::Color>)],
    depth: Option<(&wgpu::TextureView, wgpu::LoadOp<f32>)>,
) -> wgpu::RenderPass<'a> {
    let colors: Vec<_> = colors
        .iter()
        .map(|&(view, load)| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        })
        .collect();
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        color_attachments: &colors,
        depth_stencil_attachment: depth.map(|(view, load)| {
            wgpu::RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }
        }),
        ..Default::default()
    })
}

fn guarded<T>(
    device: &wgpu::Device,
    work: impl FnOnce() -> Result<T, GpuError>,
) -> Result<T, GpuError> {
    let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let result = work();
    let errors = [internal, validation, memory].map(|scope| pollster::block_on(scope.pop()));
    if let Some(error) = errors.into_iter().flatten().next() {
        return Err(GpuError::Device(error.to_string()));
    }
    result
}

#[cfg(test)]
mod tests;
