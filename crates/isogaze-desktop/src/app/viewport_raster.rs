use super::*;

const MAX_PIXELS: usize = 4_000_000;
const LEGACY_SIZE: [usize; 2] = [560, 400];
const LARGE_SCENE: usize = 900_000;
const MOTION_FRAME_LIMIT: Duration = Duration::from_millis(12);
const SHARPEN_AFTER: Duration = Duration::from_millis(80);

pub(super) struct ViewportRaster {
    pub(super) physical_size: [usize; 2],
    pub(super) last_motion: Option<Instant>,
    last_draw_time: Duration,
    motion_scale: f64,
    last_draw_moving: bool,
    last_target_size: [usize; 2],
    theme: Option<egui::Theme>,
}

impl Default for ViewportRaster {
    fn default() -> Self {
        Self {
            physical_size: LEGACY_SIZE,
            last_motion: None,
            last_draw_time: Duration::ZERO,
            motion_scale: 1.0,
            last_draw_moving: false,
            last_target_size: LEGACY_SIZE,
            theme: None,
        }
    }
}

fn cap_pixels([width, height]: [usize; 2]) -> [usize; 2] {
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
    pub fn viewport_dimensions(&self) -> ([usize; 2], [usize; 2]) {
        (
            self.viewport_raster.physical_size,
            [self.fb.width, self.fb.height],
        )
    }

    pub(super) fn refresh_texture(&mut self, ctx: &egui::Context) {
        self.draw_viewport_texture(ctx, false);
    }

    pub(super) fn pick_viewport(&mut self, ctx: &egui::Context, position: [f32; 2]) {
        self.draw_viewport_texture(ctx, true);
        if let Some(snapshot) = &self.render_snapshot {
            let x = (position[0] * self.fb.width as f32) as usize;
            let y = (position[1] * self.fb.height as f32) as usize;
            self.last_pick = self.fb.pick(snapshot, x, y);
        }
    }

    fn draw_viewport_texture(&mut self, ctx: &egui::Context, pick: bool) {
        let Some(snapshot) = &self.render_snapshot else {
            return;
        };
        let raster = &mut self.viewport_raster;
        let theme = ctx.theme();
        let full_size = if snapshot.triangles.len() >= LARGE_SCENE {
            LEGACY_SIZE
        } else {
            cap_pixels(raster.physical_size)
        };
        let sharpening_due = raster
            .last_motion
            .map(|motion| SHARPEN_AFTER.saturating_sub(motion.elapsed()))
            .filter(|until| !until.is_zero());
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
        let palette = match theme {
            egui::Theme::Dark => crate::design::Theme::Dark.palette(),
            egui::Theme::Light => crate::design::Theme::Light.palette(),
        };
        let color = palette.field;
        let started = Instant::now();
        render_on_background(
            snapshot,
            &self.camera,
            self.representation,
            &mut self.fb,
            [color.r(), color.g(), color.b()],
            moving_preview,
        );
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
        raster.last_draw_time = started.elapsed();
        raster.last_draw_moving = moving_preview;
        raster.last_target_size = full_size;
        if self.smoke_mode {
            self.last_fb_hash = self.fb.fnv1a_hash();
        }
        raster.theme = Some(theme);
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
