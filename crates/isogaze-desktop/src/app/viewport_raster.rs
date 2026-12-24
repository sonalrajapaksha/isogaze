use super::*;
use crate::render::{
    ViewStyle, draw_axes,
    gpu::{GpuError, GpuRenderer, LoadedPicture, SETTLED_SAMPLES},
    hash_bytes, pick_primitive, render_view,
};

use std::sync::mpsc::TryRecvError;

const MAX_PIXELS: usize = 4_000_000;
const LEGACY_SIZE: [usize; 2] = [560, 400];
const LARGE_SCENE: usize = 900_000;
const MOTION_FRAME_LIMIT: Duration = Duration::from_millis(12);
const SLOW_TURNING_FRAME: Duration = Duration::from_millis(30);
const SHARPEN_AFTER: Duration = Duration::from_millis(80);

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ViewTexture {
    pub(super) id: egui::TextureId,
    pub(super) size: [usize; 2],
}

pub(super) struct GpuView {
    renderer: GpuRenderer,
    window: eframe::egui_wgpu::RenderState,
    texture: Option<egui::TextureId>,
    samples: u32,
}

impl GpuView {
    pub(super) fn new(window: &eframe::egui_wgpu::RenderState) -> Result<Self, GpuError> {
        Ok(Self {
            renderer: GpuRenderer::new(
                &window.adapter,
                window.device.clone(),
                window.queue.clone(),
            )?,
            window: window.clone(),
            texture: None,
            samples: 0,
        })
    }

    fn draw(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        style: &ViewStyle,
        size: [usize; 2],
        restarts: bool,
    ) -> Result<ViewTexture, GpuError> {
        let is_new_target = !self.renderer.has_size(size);
        if restarts || is_new_target {
            self.samples = 0;
        }
        self.renderer.draw(
            snapshot,
            camera,
            style,
            size,
            self.samples..self.samples + 1,
        )?;
        self.samples += 1;
        let output = self
            .renderer
            .output()
            .ok_or_else(|| GpuError::Device("nothing was drawn".into()))?;
        let mut shown = self.window.renderer.write();
        let id = match self.texture {
            Some(id) => {
                if is_new_target {
                    shown.update_egui_texture_from_wgpu_texture(
                        &self.window.device,
                        output,
                        eframe::wgpu::FilterMode::Linear,
                        id,
                    );
                }
                id
            }
            None => shown.register_native_texture(
                &self.window.device,
                output,
                eframe::wgpu::FilterMode::Linear,
            ),
        };
        self.texture = Some(id);
        Ok(ViewTexture { id, size })
    }
}

pub(super) struct ViewportRaster {
    pub(super) gpu: Option<GpuView>,
    starting: Option<Receiver<Result<GpuView, GpuError>>>,
    pub(super) shown: Option<ViewTexture>,
    pub(super) software_reason: Option<String>,
    pub(super) drawn_pixels: usize,
    pub(super) physical_size: [usize; 2],
    pub(super) last_motion: Option<Instant>,
    last_draw_time: Duration,
    whole_draw_time: Duration,
    motion_scale: f64,
    last_draw_moving: bool,
    last_target_size: [usize; 2],
    theme: Option<egui::Theme>,
    background: Option<[u8; 4]>,
}

impl Default for ViewportRaster {
    fn default() -> Self {
        Self {
            gpu: None,
            starting: None,
            shown: None,
            software_reason: None,
            drawn_pixels: 0,
            physical_size: LEGACY_SIZE,
            last_motion: None,
            last_draw_time: Duration::ZERO,
            whole_draw_time: Duration::ZERO,
            motion_scale: 1.0,
            last_draw_moving: false,
            last_target_size: LEGACY_SIZE,
            theme: None,
            background: None,
        }
    }
}

impl ViewportRaster {
    pub(super) fn sharpening_due(&self) -> Option<Duration> {
        self.last_motion
            .map(|motion| SHARPEN_AFTER.saturating_sub(motion.elapsed()))
            .filter(|until| !until.is_zero())
    }
}

pub(super) fn cap_pixels([width, height]: [usize; 2]) -> [usize; 2] {
    let width = width.clamp(1, MAX_PIXELS);
    let height = height.clamp(1, MAX_PIXELS);
    if width.saturating_mul(height) <= MAX_PIXELS {
        return [width, height];
    }
    let scale = (MAX_PIXELS as f64 / (width as f64 * height as f64)).sqrt();
    [
        ((width as f64 * scale) as usize).max(1),
        ((height as f64 * scale) as usize).max(1),
    ]
}

impl DesktopApp {
    pub(super) fn start_graphics_card(
        &mut self,
        window: eframe::egui_wgpu::RenderState,
        context: egui::Context,
    ) {
        let (sender, receiver) = std::sync::mpsc::channel();
        self.viewport_raster.starting = Some(receiver);
        self.picture_work.waits_for_the_card = true;
        std::thread::spawn(move || {
            let _ = sender.send(GpuView::new(&window));
            context.request_repaint();
        });
    }

    pub(super) fn receive_graphics_card(&mut self) {
        let Some(starting) = &self.viewport_raster.starting else {
            return;
        };
        let result = match starting.try_recv() {
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err(GpuError::Device("the graphics card did not start".into()))
            }
            Ok(result) => result,
        };
        self.viewport_raster.starting = None;
        self.picture_work.waits_for_the_card = false;
        match result {
            Ok(view) => self.use_graphics_card(view),
            Err(error) => self.use_software(&error),
        }
        self.render_dirty = true;
    }

    pub(super) fn forget_loaded_pictures(&mut self) {
        if let Some(gpu) = &mut self.viewport_raster.gpu {
            gpu.renderer.forget_pictures();
        }
    }

    pub(super) fn use_graphics_card(&mut self, view: GpuView) {
        self.use_picture_loader(Some(view.renderer.loader()));
        self.viewport_raster.gpu = Some(view);
    }

    pub(super) fn take_loaded_picture(&mut self, loaded: LoadedPicture) {
        if let Some(gpu) = &mut self.viewport_raster.gpu
            && let Err(error) = gpu.renderer.show_loaded(loaded)
        {
            self.use_software(&error);
        }
    }

    fn turning_model(&self, moving: bool, expected: Duration) -> Option<Arc<RenderSnapshot>> {
        let whole = self.render_snapshot.as_ref()?;
        whole
            .for_turning()
            .filter(|_| moving && expected > SLOW_TURNING_FRAME)
            .or(Some(whole))
            .cloned()
    }

    pub fn viewport_dimensions(&self) -> ([usize; 2], [usize; 2]) {
        (
            self.viewport_raster.physical_size,
            self.viewport_raster
                .shown
                .map_or([self.fb.width, self.fb.height], |shown| shown.size),
        )
    }

    pub(super) fn refresh_texture(&mut self, ctx: &egui::Context) {
        if self.viewport_raster.gpu.is_some() && !self.draw_on_graphics_card(ctx) {
            self.render_dirty = true;
        }
        if self.viewport_raster.gpu.is_none() {
            self.draw_viewport_texture(ctx, false);
        }
        self.trace_view(ctx);
    }

    pub(super) fn pick_viewport(&mut self, ctx: &egui::Context, position: [f32; 2]) {
        let Some(snapshot) = self.render_snapshot.clone() else {
            return;
        };
        let at = |size: [usize; 2]| {
            std::array::from_fn(|axis| {
                ((position[axis] * size[axis] as f32) as usize).min(size[axis].saturating_sub(1))
            })
        };
        let style = self.view_style(ctx.theme(), false);
        let size = cap_pixels(self.viewport_raster.physical_size);
        let camera = self.camera;
        let with_node = |pick: Option<PickResult>| {
            pick.map(|pick| pick.with_nearest_node(&snapshot, &camera, position, size))
        };
        if let Some(gpu) = &mut self.viewport_raster.gpu {
            match gpu
                .renderer
                .pick(&snapshot, &self.camera, &style, size, at(size))
            {
                Ok(primitive) => {
                    self.last_pick = with_node(
                        primitive.and_then(|primitive| pick_primitive(&snapshot, primitive)),
                    );
                    return;
                }
                Err(error) => self.use_software(&error),
            }
        }
        self.draw_viewport_texture(ctx, true);
        let [x, y] = at([self.fb.width, self.fb.height]);
        self.last_pick = with_node(self.fb.pick(&snapshot, x, y));
    }

    pub(super) fn use_software(&mut self, error: &GpuError) {
        self.viewport_raster.gpu = None;
        self.use_picture_loader(None);
        self.viewport_raster.shown = None;
        self.viewport_raster.software_reason = Some(error.to_string());
        self.render_dirty = true;
        self.wgpu_available = false;
    }

    pub(super) fn view_style(&self, theme: egui::Theme, moving: bool) -> ViewStyle {
        let design_theme = match theme {
            egui::Theme::Dark => crate::design::Theme::Dark,
            egui::Theme::Light => crate::design::Theme::Light,
        };
        ViewStyle {
            representation: self.representation,
            opacity: self.inside.whole,
            lighting: self.picture_view.lighting,
            background: self.viewport_background.rgba(design_theme),
            moving,
            ..ViewStyle::default()
        }
    }

    fn draw_on_graphics_card(&mut self, ctx: &egui::Context) -> bool {
        let Some(snapshot) = self.render_snapshot.clone() else {
            return true;
        };
        let theme = ctx.theme();
        let sharpening_due = self.viewport_raster.sharpening_due();
        let moving = sharpening_due.is_some();
        let size = cap_pixels(self.viewport_raster.physical_size);
        let style = self.view_style(theme, moving);
        let expected = self
            .picture_work
            .turning_cost()
            .of(&style, !snapshot.opacities.is_solid());
        let snapshot = self.turning_model(moving, expected).unwrap_or(snapshot);
        let raster = &mut self.viewport_raster;
        let Some(gpu) = &mut raster.gpu else {
            return false;
        };
        let restarts = self.render_dirty
            || raster.shown.is_none()
            || raster.theme != Some(theme)
            || raster.background != Some(style.background)
            || raster.last_target_size != size
            || raster.last_draw_moving != moving;
        if let Some(until) = sharpening_due {
            ctx.request_repaint_after(until);
        }
        if !restarts && (moving || gpu.samples >= SETTLED_SAMPLES) {
            return true;
        }
        match gpu.draw(&snapshot, &self.camera, &style, size, restarts) {
            Ok(shown) => {
                raster.shown = Some(shown);
                raster.theme = Some(theme);
                raster.background = Some(style.background);
                raster.last_target_size = size;
                raster.last_draw_moving = moving;
                self.render_dirty = false;
                if !moving && gpu.samples < SETTLED_SAMPLES {
                    ctx.request_repaint();
                }
                if self.smoke_mode
                    && let Ok(pixels) = gpu.renderer.read_pixels()
                {
                    self.last_fb_hash = hash_bytes(&pixels);
                    raster.drawn_pixels = pixels
                        .chunks(4)
                        .filter(|pixel| **pixel != style.background)
                        .count();
                }
                true
            }
            Err(error) => {
                self.use_software(&error);
                false
            }
        }
    }

    fn draw_viewport_texture(&mut self, ctx: &egui::Context, pick: bool) {
        let theme = ctx.theme();
        let settled = self.view_style(theme, false);
        let moving = !pick && self.viewport_raster.sharpening_due().is_some();
        let Some(snapshot) = self.turning_model(moving, self.viewport_raster.whole_draw_time)
        else {
            return;
        };
        let raster = &mut self.viewport_raster;
        let full_size = if snapshot.triangles.len() >= LARGE_SCENE {
            LEGACY_SIZE
        } else {
            cap_pixels(raster.physical_size)
        };
        let sharpening_due = raster.sharpening_due();
        let moving_preview = !pick && sharpening_due.is_some();
        if !moving_preview {
            raster.motion_scale = 1.0;
        } else if !raster.last_draw_moving {
            let baseline_pixels = LEGACY_SIZE[0] * LEGACY_SIZE[1];
            raster.motion_scale = (baseline_pixels as f64 / (full_size[0] * full_size[1]) as f64)
                .sqrt()
                .min(1.0);
        }
        if let Some(until) = sharpening_due.filter(|_| moving_preview) {
            ctx.request_repaint_after(until);
        }
        if !self.render_dirty
            && self.texture.is_some()
            && raster.theme == Some(theme)
            && raster.background == Some(settled.background)
            && raster.last_target_size == full_size
            && raster.last_draw_moving == moving_preview
        {
            return;
        }
        if moving_preview && raster.last_draw_time > MOTION_FRAME_LIMIT {
            let step = (MOTION_FRAME_LIMIT.as_secs_f64() / raster.last_draw_time.as_secs_f64())
                .sqrt()
                .clamp(0.5, 0.9);
            let minimum_scale = (160.0 / full_size[0].max(full_size[1]) as f64).min(1.0);
            raster.motion_scale = (raster.motion_scale * step).max(minimum_scale);
        }
        let [width, height] =
            full_size.map(|side| ((side as f64 * raster.motion_scale).round() as usize).max(1));
        self.fb.resize(width, height);
        let started = Instant::now();
        let style = ViewStyle {
            moving: moving_preview,
            ..settled
        };
        render_view(&snapshot, &self.camera, &style, &mut self.fb);
        draw_axes(&mut self.fb, &self.camera, style.has_light_background());
        let image = egui::ColorImage::from_rgb([width, height], &self.fb.rgb);
        match &mut self.texture {
            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
            None => {
                self.texture = Some(ctx.load_texture(
                    "isogaze_vtk_viewport",
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            }
        }
        raster.shown = self.texture.as_ref().map(|texture| ViewTexture {
            id: texture.id(),
            size: texture.resolution(),
        });
        raster.last_draw_time = started.elapsed();
        if !snapshot.is_simpler() {
            raster.whole_draw_time = raster.last_draw_time;
        }
        raster.last_draw_moving = moving_preview;
        raster.last_target_size = full_size;
        if self.smoke_mode {
            self.last_fb_hash = self.fb.fnv1a_hash();
            raster.drawn_pixels = self.fb.rasterized_pixels;
        }
        raster.theme = Some(theme);
        raster.background = Some(settled.background);
        self.render_dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn framebuffer_cap_preserves_normal_sizes_and_bounds_large_surfaces() {
        assert_eq!(cap_pixels([1865, 807]), [1865, 807]);
        let [width, height] = cap_pixels([7000, 4000]);
        assert!(width * height <= MAX_PIXELS);
        assert!((width as f32 / height as f32 - 7.0 / 4.0).abs() < 0.01);
        for size in [[usize::MAX, 1], [1, usize::MAX], [usize::MAX; 2]] {
            let [width, height] = cap_pixels(size);
            assert!((1..=MAX_PIXELS).contains(&(width * height)));
        }
    }
}
