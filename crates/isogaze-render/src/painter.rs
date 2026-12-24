use crate::{
    Camera, Framebuffer, Projection, RenderSnapshot, StillPicture, TracedModel, ViewStyle,
    gpu::{GpuError, GpuRenderer, sample_shift},
    legend::{draw_axis_marks, draw_legend, scale_of},
    software::render_projected,
};
use isogaze_core::{export::ExportError, graph::CancellationToken};
use std::{
    path::PathBuf,
    sync::{Arc, Weak},
};
use thiserror::Error;

pub const MOST_PICTURE_SIDE: usize = 7680;
pub const MOST_PICTURE_PIXELS: usize = 7680 * 4320;
const TILE: usize = 1536;

#[derive(Debug, Error)]
pub enum PictureError {
    #[error(
        "a picture needs 1 to {MOST_PICTURE_SIDE} pixels on each side and at most 7680 × 4320 in all"
    )]
    Size,
    #[error("a picture needs 1 to 4096 samples for each pixel")]
    Samples,
    #[error("the picture was cancelled, and no file was changed")]
    Cancelled,
    #[error("the picture could not be encoded: {0}")]
    Encoding(String),
    #[error("an animation needs 1 to 10000 frames and 1 to 60 frames for each second")]
    Frames,
    #[error("frame {frame} could not be made: {reason}")]
    Frame { frame: usize, reason: String },
    #[error(
        "ffmpeg was not found. Install it to write MP4, or choose a GIF or a folder of PNG files"
    )]
    NoFfmpeg,
    #[error("ffmpeg is installed at {path} but did not work: {reason}")]
    Ffmpeg { path: PathBuf, reason: String },
    #[error("an MP4 file needs an even width and height")]
    OddSize,
    #[error(
        "an MP4 file cannot have a transparent background. Choose a color, or write a folder of PNG files"
    )]
    TransparentMp4,
    #[error(transparent)]
    Export(#[from] ExportError),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PictureRequest {
    pub size: [usize; 2],
    pub style: ViewStyle,
    pub samples: u32,
    pub is_traced: bool,
    pub shows_legend: bool,
    pub shows_axes: bool,
}

impl Default for PictureRequest {
    fn default() -> Self {
        Self {
            size: [1920, 1080],
            style: ViewStyle::default(),
            samples: 16,
            is_traced: false,
            shows_legend: true,
            shows_axes: true,
        }
    }
}

impl PictureRequest {
    pub fn check(&self) -> Result<(), PictureError> {
        let [width, height] = self.size;
        let fits = [width, height]
            .iter()
            .all(|side| (1..=MOST_PICTURE_SIDE).contains(side));
        if !fits || width * height > MOST_PICTURE_PIXELS {
            return Err(PictureError::Size);
        }
        if !(1..=4096).contains(&self.samples) {
            return Err(PictureError::Samples);
        }
        Ok(())
    }

    pub fn effective_samples(&self) -> u32 {
        self.samples.max(4)
    }

    pub fn most_bytes(&self, snapshot: &RenderSnapshot) -> u64 {
        let pixels = (self.size[0] * self.size[1]) as u64;
        let tile = pixels.min((TILE * TILE) as u64);
        8 * pixels + 64 * tile + TracedModel::most_bytes(snapshot)
    }

    fn needs_tracing(&self) -> bool {
        let is_tiled = self.size.iter().any(|&side| side > TILE);
        self.is_traced || (is_tiled && self.style.lighting.occlusion)
    }
}

pub struct Painter {
    gpu: Option<GpuRenderer>,
    reason: Option<String>,
    traced: Option<(Weak<RenderSnapshot>, TracedModel)>,
}

impl Painter {
    pub fn new() -> Self {
        match GpuRenderer::without_window() {
            Ok(renderer) => Self {
                gpu: Some(renderer),
                reason: None,
                traced: None,
            },
            Err(error) => Self {
                reason: Some(error.to_string()),
                ..Self::with_processor()
            },
        }
    }

    pub fn with_processor() -> Self {
        Self {
            gpu: None,
            reason: None,
            traced: None,
        }
    }

    pub fn copies_of_the_model(&self, request: &PictureRequest) -> u64 {
        1 + u64::from(self.gpu.is_some() && !request.needs_tracing())
    }

    pub fn path_for(&self, request: &PictureRequest) -> String {
        if request.needs_tracing() {
            return "ray traced by the processor".into();
        }
        match (&self.gpu, &self.reason) {
            (Some(renderer), _) => renderer.software_backend().map_or_else(
                || "drawn by the graphics card".into(),
                |backend| format!("drawn through software graphics ({backend:?})"),
            ),
            (None, Some(reason)) => format!("drawn by the processor ({reason})"),
            (None, None) => "drawn by the processor".into(),
        }
    }

    pub fn draw(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        request: &PictureRequest,
        cancellation: &CancellationToken,
    ) -> Result<Picture, PictureError> {
        request.check()?;
        let [width, height] = request.size;
        let mut style = request.style;
        style.moving = false;
        style.line_scale *= scale_of(request.size).max(1.0);
        let mut picture = Picture {
            size: request.size,
            rgba: vec![0; 4 * width * height],
        };
        for top in (0..height).step_by(TILE) {
            for left in (0..width).step_by(TILE) {
                let tile = Part {
                    origin: [left, top],
                    size: [(width - left).min(TILE), (height - top).min(TILE)],
                };
                let pixels = if request.needs_tracing() {
                    self.trace(snapshot, camera, request, &style, tile, cancellation)?
                } else {
                    self.draw_part(snapshot, camera, request, &style, tile, cancellation)?
                };
                for (row, line) in pixels.chunks(4 * tile.size[0]).enumerate() {
                    let at = 4 * ((top + row) * width + left);
                    picture.rgba[at..at + line.len()].copy_from_slice(line);
                }
            }
        }
        if request.shows_axes {
            draw_axis_marks(&mut picture, camera, &style);
        }
        if request.shows_legend {
            draw_legend(&mut picture, snapshot, &style);
        }
        Ok(picture)
    }

    fn draw_part(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        request: &PictureRequest,
        style: &ViewStyle,
        part: Part,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, PictureError> {
        let projection = Projection::new(camera, snapshot.radius, request.size)
            .moved(part.origin.map(|side| side as f32));
        if let Some(gpu) = &mut self.gpu {
            let mut draw = || -> Result<Option<Vec<u8>>, GpuError> {
                for sample in 0..request.effective_samples() {
                    if cancellation.is_cancelled() {
                        return Ok(None);
                    }
                    gpu.draw_projected(
                        snapshot,
                        camera,
                        &projection,
                        style,
                        part.size,
                        sample..sample + 1,
                        false,
                    )?;
                    if sample % 8 == 7 {
                        gpu.wait()?;
                    }
                }
                gpu.read_pixels().map(Some)
            };
            match draw() {
                Ok(Some(pixels)) => return Ok(straight(pixels)),
                Ok(None) => return Err(PictureError::Cancelled),
                Err(error) => {
                    self.gpu = None;
                    self.reason = Some(error.to_string());
                }
            }
        }
        let mut fb = Framebuffer::new(part.size[0], part.size[1]);
        let mut sums = vec![0.0_f32; 4 * part.size[0] * part.size[1]];
        for sample in 0..request.effective_samples() {
            if cancellation.is_cancelled() {
                return Err(PictureError::Cancelled);
            }
            let moved = projection.moved(sample_shift(sample));
            render_projected(snapshot, camera, &moved, style, sample, &mut fb);
            for ((sum, color), &alpha) in sums
                .chunks_mut(4)
                .zip(fb.rgb.chunks(3))
                .zip(fb.alpha.iter())
            {
                let share = f32::from(alpha) / 255.0;
                for (sum, &channel) in sum.iter_mut().zip(color) {
                    *sum += share * f32::from(channel);
                }
                sum[3] += f32::from(alpha);
            }
        }
        let share = 1.0 / request.effective_samples() as f32;
        Ok(straight(
            sums.into_iter()
                .map(|sum| (sum * share).round() as u8)
                .collect(),
        ))
    }

    fn trace(
        &mut self,
        snapshot: &Arc<RenderSnapshot>,
        camera: &Camera,
        request: &PictureRequest,
        style: &ViewStyle,
        part: Part,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, PictureError> {
        let is_known = self
            .traced
            .as_ref()
            .is_some_and(|(known, _)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(snapshot)));
        if !is_known {
            self.traced = None;
            let model =
                TracedModel::build(snapshot, cancellation).ok_or(PictureError::Cancelled)?;
            self.traced = Some((Arc::downgrade(snapshot), model));
        }
        let mut still = StillPicture::new(part.size, part.origin);
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        if let Some((_, model)) = &self.traced {
            for _ in 0..request.effective_samples() {
                if !still.add_sample(model, camera, request.size, style, threads, cancellation) {
                    return Err(PictureError::Cancelled);
                }
            }
        }
        Ok(still.pixels())
    }
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct Part {
    origin: [usize; 2],
    size: [usize; 2],
}

fn straight(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.chunks_mut(4) {
        let alpha = u32::from(pixel[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ColorMap, RenderQuality, RepresentationMode, VectorDisplay,
        smooth::tests::{plain, sphere},
    };
    use isogaze_core::{Association, vtk_xml::parse_vtu_ascii};

    fn view(snapshot: &RenderSnapshot) -> Camera {
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        camera
    }

    #[test]
    fn a_picture_made_of_tiles_has_no_seams_on_any_path() {
        let snapshot = plain(sphere(20, 1.0)).with_smooth_normals();
        let camera = view(&snapshot);
        let running = CancellationToken::default();
        let request = PictureRequest {
            size: [TILE + 200, 40],
            samples: 2,
            shows_axes: false,
            ..PictureRequest::default()
        };
        for (mut painter, is_traced) in [
            (Painter::new(), false),
            (Painter::with_processor(), false),
            (Painter::with_processor(), true),
        ] {
            let request = PictureRequest {
                is_traced,
                ..request.clone()
            };
            let picture = painter
                .draw(&snapshot, &camera, &request, &running)
                .unwrap();
            let mut rows = 0;
            for row in picture.rgba.chunks(4 * request.size[0]) {
                let near = |x: usize| i32::from(row[4 * x]);
                let step = (near(TILE) - near(TILE - 1)).abs();
                assert!(step < 6, "{step}");
                rows += usize::from(
                    row[4 * (request.size[0] / 2)].abs_diff(request.style.background[0]) > 20,
                );
            }
            assert!(rows > 20);
        }
    }

    #[test]
    fn a_clear_picture_has_straight_colors_and_a_legend() {
        let mesh = include_str!("../../../fixtures/phase-02/f-mesh.vtu");
        let snapshot = RenderSnapshot::build(
            Arc::new(parse_vtu_ascii(mesh, 1).unwrap()),
            None,
            1,
            RenderQuality::Exact,
            Some((Association::Point, "pressure".into())),
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        );
        let running = CancellationToken::default();
        let mut request = PictureRequest {
            size: [500, 400],
            samples: 1,
            shows_axes: false,
            shows_legend: false,
            style: ViewStyle {
                background: [0; 4],
                representation: RepresentationMode::Surface,
                ..ViewStyle::default()
            },
            ..PictureRequest::default()
        };
        let mut painter = Painter::with_processor();
        let camera = view(&snapshot);
        let bare = painter
            .draw(&snapshot, &camera, &request, &running)
            .unwrap();
        assert_eq!(bare.rgba[3], 0);
        let edge: Vec<_> = bare
            .rgba
            .chunks(4)
            .filter(|pixel| (60..200).contains(&pixel[3]))
            .collect();
        assert!(edge.len() > 20);
        assert!(
            edge.iter()
                .all(|pixel| pixel[..3].iter().any(|&part| part > 25))
        );
        request.shows_legend = true;
        let with_legend = painter
            .draw(&snapshot, &camera, &request, &running)
            .unwrap();
        let corner = 4 * (370 * 500 + 470);
        assert_eq!(with_legend.rgba[corner + 3], 255);
        assert_eq!(bare.rgba[corner + 3], 0);
        let stopped = CancellationToken::default();
        stopped.cancel();
        assert!(matches!(
            painter.draw(&snapshot, &camera, &request, &stopped),
            Err(PictureError::Cancelled)
        ));
        request.size = [9000, 10];
        assert!(matches!(request.check(), Err(PictureError::Size)));
    }
}
