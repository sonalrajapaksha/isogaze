use crate::painter::Picture;
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};

const CURVE_STEPS: usize = 6;
const ROWS_PER_PIXEL: usize = 4;

#[derive(Default)]
struct Outline {
    segments: Vec<[[f32; 2]; 2]>,
    first: [f32; 2],
    at: [f32; 2],
    shift: [f32; 2],
}

impl Outline {
    fn place(&self, x: f32, y: f32) -> [f32; 2] {
        [self.shift[0] + x, self.shift[1] - y]
    }

    fn line_to_point(&mut self, end: [f32; 2]) {
        self.segments.push([self.at, end]);
        self.at = end;
    }

    fn curve(&mut self, points: &[[f32; 2]]) {
        let mut all = vec![self.at];
        all.extend_from_slice(points);
        for step in 1..=CURVE_STEPS {
            let t = step as f32 / CURVE_STEPS as f32;
            let mut level = all.clone();
            while level.len() > 1 {
                level = level
                    .windows(2)
                    .map(|pair| {
                        std::array::from_fn(|axis| {
                            pair[0][axis] + t * (pair[1][axis] - pair[0][axis])
                        })
                    })
                    .collect();
            }
            self.line_to_point(level[0]);
        }
    }
}

impl OutlinePen for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.place(x, y);
        self.first = self.at;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.line_to_point(self.place(x, y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.curve(&[self.place(cx, cy), self.place(x, y)]);
    }

    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        self.curve(&[self.place(ax, ay), self.place(bx, by), self.place(x, y)]);
    }

    fn close(&mut self) {
        self.line_to_point(self.first);
    }
}

fn outline(text: &str, size: f32, at: [f32; 2], font: &[u8]) -> (Outline, f32) {
    let mut outline = Outline::default();
    let Ok(font) = FontRef::new(font) else {
        return (outline, 0.0);
    };
    let size = Size::new(size);
    let glyphs = font.outline_glyphs();
    let metrics = font.glyph_metrics(size, LocationRef::default());
    let mut x = at[0];
    for letter in text.chars() {
        let glyph = font
            .charmap()
            .map(letter)
            .or_else(|| font.charmap().map('?'))
            .unwrap_or_default();
        outline.shift = [x, at[1]];
        if let Some(shape) = glyphs.get(glyph) {
            let settings = DrawSettings::unhinted(size, LocationRef::default());
            let _ = shape.draw(settings, &mut outline);
        }
        x += metrics.advance_width(glyph).unwrap_or(0.0);
    }
    (outline, x - at[0])
}

pub(crate) fn text_width(text: &str, size: f32) -> f32 {
    outline(text, size, [0.0; 2], epaint_default_fonts::HACK_REGULAR).1
}

pub(crate) fn label_width(text: &str, size: f32) -> f32 {
    outline(text, size, [0.0; 2], epaint_default_fonts::UBUNTU_LIGHT).1
}

impl Picture {
    pub(crate) fn blend(&mut self, x: usize, y: usize, color: [u8; 3], cover: f32) {
        if x >= self.size[0] || y >= self.size[1] || cover <= 0.0 {
            return;
        }
        let at = 4 * (y * self.size[0] + x);
        let pixel = &mut self.rgba[at..at + 4];
        let behind = f32::from(pixel[3]) / 255.0 * (1.0 - cover);
        let alpha = cover + behind;
        for (channel, color) in pixel.iter_mut().zip(color) {
            let mixed = (cover * f32::from(color) + behind * f32::from(*channel)) / alpha;
            *channel = mixed.round() as u8;
        }
        pixel[3] = (alpha * 255.0).round() as u8;
    }

    pub(crate) fn fill(&mut self, [x, y]: [f32; 2], [width, height]: [f32; 2], color: [u8; 3]) {
        let share = |index: usize, low: f32, high: f32| {
            (high.min(index as f32 + 1.0) - low.max(index as f32)).clamp(0.0, 1.0)
        };
        for row in y.max(0.0) as usize..(y + height).ceil().max(0.0) as usize {
            for column in x.max(0.0) as usize..(x + width).ceil().max(0.0) as usize {
                let cover = share(row, y, y + height) * share(column, x, x + width);
                self.blend(column, row, color, cover);
            }
        }
    }

    pub(crate) fn write(&mut self, text: &str, size: f32, baseline: [f32; 2], color: [u8; 3]) {
        self.write_with_font(
            text,
            size,
            baseline,
            color,
            epaint_default_fonts::HACK_REGULAR,
        );
    }

    pub(crate) fn write_label(
        &mut self,
        text: &str,
        size: f32,
        baseline: [f32; 2],
        color: [u8; 3],
    ) {
        self.write_with_font(
            text,
            size,
            baseline,
            color,
            epaint_default_fonts::UBUNTU_LIGHT,
        );
    }

    fn write_with_font(
        &mut self,
        text: &str,
        size: f32,
        baseline: [f32; 2],
        color: [u8; 3],
        font: &[u8],
    ) {
        let (outline, _) = outline(text, size, baseline, font);
        let low = outline.segments.iter().flatten().map(|point| point[1]);
        let (top, bottom) = low.fold((f32::MAX, f32::MIN), |(top, bottom), y| {
            (top.min(y), bottom.max(y))
        });
        if top > bottom {
            return;
        }
        let width = self.size[0];
        let last = (bottom.ceil().max(0.0) as usize).min(self.size[1]);
        for row in top.max(0.0) as usize..last {
            let mut cover = vec![0.0_f32; width];
            for part in 0..ROWS_PER_PIXEL {
                let y = row as f32 + (part as f32 + 0.5) / ROWS_PER_PIXEL as f32;
                let mut crossings: Vec<(f32, i32)> = outline
                    .segments
                    .iter()
                    .filter(|[a, b]| (a[1] <= y) != (b[1] <= y))
                    .map(|[a, b]| {
                        let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                        (x, if a[1] < b[1] { 1 } else { -1 })
                    })
                    .collect();
                crossings.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                for pair in crossings.windows(2) {
                    winding += pair[0].1;
                    if winding != 0 {
                        let (from, to) = (pair[0].0.max(0.0), pair[1].0.min(width as f32));
                        let last = to.ceil().max(0.0) as usize;
                        let inside = cover.iter_mut().enumerate().take(last);
                        for (x, cover) in inside.skip(from as usize) {
                            let share = to.min(x as f32 + 1.0) - from.max(x as f32);
                            *cover += share.max(0.0) / ROWS_PER_PIXEL as f32;
                        }
                    }
                }
            }
            for (x, cover) in cover.into_iter().enumerate() {
                self.blend(x, row, color, cover.min(1.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_cover_their_area_and_scale_with_size() {
        let ink = |size: f32| {
            let mut picture = Picture {
                size: [400, 200],
                rgba: vec![255; 4 * 400 * 200],
            };
            picture.write("H", size, [20.0, 150.0], [0, 0, 0]);
            picture
                .rgba
                .chunks(4)
                .map(|pixel| f64::from(255 - pixel[0]) / 255.0)
                .sum::<f64>()
        };
        let (small, large) = (ink(40.0), ink(80.0));
        assert!(small > 100.0);
        assert!((large / small - 4.0).abs() < 0.05, "{small} {large}");
        assert!((text_width("1234", 20.0) - 2.0 * text_width("12", 20.0)).abs() < 1e-3);
    }

    #[test]
    fn a_rectangle_covers_parts_of_pixels() {
        let mut picture = Picture {
            size: [4, 4],
            rgba: vec![0; 64],
        };
        picture.fill([1.5, 1.0], [1.0, 1.0], [10, 20, 30]);
        assert_eq!(picture.rgba[4 * 5..4 * 5 + 4], [10, 20, 30, 128]);
        assert_eq!(picture.rgba[4 * 6..4 * 6 + 4], [10, 20, 30, 128]);
        assert_eq!(picture.rgba[4 * 4 + 3], 0);
    }
}
