use eframe::egui::{Color32, ColorImage};

use super::viewport::CadCamera;

pub const NOTHING: u32 = 0;
const EDGE_REACH: isize = 4;
const EDGE_NEARER: f32 = 0.004;

pub struct Raster {
    size: [usize; 2],
    pub pixels: Vec<Color32>,
    depth: Vec<f32>,
    items: Vec<u32>,
    lines: Vec<u32>,
}

impl Raster {
    pub fn new(size: [usize; 2], background: Color32) -> Self {
        let count = size[0] * size[1];
        Self {
            size,
            pixels: vec![background; count],
            depth: vec![f32::NEG_INFINITY; count],
            items: vec![NOTHING; count],
            lines: vec![NOTHING; count],
        }
    }

    pub fn triangle(&mut self, corners: [[f32; 3]; 3], item: u32, colour: Color32) {
        self.cover(corners, |raster, at, depth| {
            if depth > raster.depth[at] {
                raster.depth[at] = depth;
                raster.items[at] = item;
                raster.pixels[at] = colour;
            }
        });
    }

    fn cover(&mut self, corners: [[f32; 3]; 3], mut put: impl FnMut(&mut Self, usize, f32)) {
        let [a, b, c] = corners;
        let twice_area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if !twice_area.is_finite() || twice_area.abs() < 1e-9 {
            return;
        }
        let size = self.size;
        let low = |axis: usize| a[axis].min(b[axis]).min(c[axis]).floor().max(0.) as usize;
        let high = |axis: usize| {
            (a[axis].max(b[axis]).max(c[axis]).ceil().max(0.) as usize).min(size[axis])
        };
        for y in low(1)..high(1) {
            for x in low(0)..high(0) {
                let [px, py] = [x as f32 + 0.5, y as f32 + 0.5];
                let u = ((b[0] - px) * (c[1] - py) - (b[1] - py) * (c[0] - px)) / twice_area;
                let v = ((c[0] - px) * (a[1] - py) - (c[1] - py) * (a[0] - px)) / twice_area;
                let w = 1. - u - v;
                if u < -1e-4 || v < -1e-4 || w < -1e-4 {
                    continue;
                }
                let depth = u * a[2] + v * b[2] + w * c[2];
                let at = y * self.size[0] + x;
                put(self, at, depth);
            }
        }
    }

    pub fn wash(&mut self, corners: [[f32; 3]; 3], colour: Color32, share: f32) {
        self.cover(corners, |raster, at, depth| {
            if depth > raster.depth[at] {
                raster.pixels[at] = raster.pixels[at].lerp_to_gamma(colour, share);
            }
        });
    }

    pub fn line(&mut self, from: [f32; 3], to: [f32; 3], item: u32, colour: Color32, width: i32) {
        let steps = (to[0] - from[0])
            .abs()
            .max((to[1] - from[1]).abs())
            .ceil()
            .clamp(1., 16_384.) as usize;
        for step in 0..=steps {
            let share = step as f32 / steps as f32;
            let [x, y, depth] =
                std::array::from_fn(|axis| from[axis] + (to[axis] - from[axis]) * share);
            for dy in 0..width {
                for dx in 0..width {
                    let column = x.floor() as i64 + i64::from(dx - width / 2);
                    let row = y.floor() as i64 + i64::from(dy - width / 2);
                    let (Ok(column), Ok(row)) = (usize::try_from(column), usize::try_from(row))
                    else {
                        continue;
                    };
                    if column >= self.size[0] || row >= self.size[1] {
                        continue;
                    }
                    let at = row * self.size[0] + column;
                    if depth + EDGE_NEARER >= self.depth[at] {
                        self.pixels[at] = colour;
                        self.lines[at] = item;
                    }
                }
            }
        }
    }

    pub fn item_at(&self, x: usize, y: usize) -> u32 {
        let mut nearest = (isize::MAX, NOTHING);
        for dy in -EDGE_REACH..=EDGE_REACH {
            for dx in -EDGE_REACH..=EDGE_REACH {
                let (Some(column), Some(row)) =
                    (x.checked_add_signed(dx), y.checked_add_signed(dy))
                else {
                    continue;
                };
                if column >= self.size[0] || row >= self.size[1] {
                    continue;
                }
                let line = self.lines[row * self.size[0] + column];
                let distance = dx * dx + dy * dy;
                if line != NOTHING && distance < nearest.0 {
                    nearest = (distance, line);
                }
            }
        }
        if nearest.1 != NOTHING {
            return nearest.1;
        }
        self.items
            .get(y * self.size[0] + x)
            .copied()
            .unwrap_or(NOTHING)
    }

    pub fn image(&self) -> ColorImage {
        ColorImage::new(self.size, self.pixels.clone())
    }
}

pub fn screen(camera: &CadCamera, point: [f64; 3], size: [usize; 2]) -> [f32; 3] {
    let [x, y, depth] = camera.project(point, size[0].min(size[1]) as f64);
    [
        (size[0] as f64 * 0.5 + x) as f32,
        (size[1] as f64 * 0.5 - y) as f32,
        depth as f32,
    ]
}
