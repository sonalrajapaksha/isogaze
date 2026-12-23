use eframe::egui::{self, Align2, FontId, Painter, Rect, Stroke, pos2, vec2};

use super::Palette;

#[derive(Clone, Copy, Debug)]
pub struct Calibration {
    divisions: u8,
    minor: u8,
    value: f32,
    draw_rail: bool,
}

impl Calibration {
    pub fn new(divisions: u8, minor: u8, value: f32) -> Self {
        Self {
            divisions: divisions.max(1),
            minor: minor.max(1),
            value: value.clamp(0.0, 1.0),
            draw_rail: true,
        }
    }

    pub fn on_slider(mut self) -> Self {
        self.draw_rail = false;
        self
    }

    pub fn marker_x(self, rect: Rect) -> f32 {
        rect.left() + self.value * rect.width()
    }

    pub fn paint(
        self,
        painter: &Painter,
        rect: Rect,
        p: Palette,
        labels: &[&str],
        mut font: FontId,
    ) {
        font.size = 11.0;
        let ticks = u16::from(self.divisions) * u16::from(self.minor);
        if self.draw_rail {
            painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.divider));
        }
        for tick in 0..=ticks {
            let x = rect.left() + rect.width() * f32::from(tick) / f32::from(ticks);
            let major = tick % u16::from(self.minor) == 0;
            let length = if major { 5.0 } else { 3.0 };
            painter.vline(
                x,
                rect.top()..=rect.top() + length,
                Stroke::new(1.0, if major { p.edge } else { p.divider }),
            );
            if major && let Some(label) = labels.get(usize::from(tick / u16::from(self.minor))) {
                let align = if tick == 0 {
                    Align2::LEFT_TOP
                } else if tick == ticks {
                    Align2::RIGHT_TOP
                } else {
                    Align2::CENTER_TOP
                };
                painter.text(
                    pos2(x, rect.top() + 8.0),
                    align,
                    label,
                    font.clone(),
                    p.secondary,
                );
            }
        }
        if !self.value.is_finite() {
            return;
        }
        let x = self.marker_x(rect);
        let tip = pos2(x, rect.top() + 7.0);
        painter.add(egui::Shape::convex_polygon(
            vec![tip, tip + vec2(-4.0, -12.0), tip + vec2(4.0, -12.0)],
            p.accent,
            Stroke::NONE,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_uses_the_same_range_for_pointer_and_ticks() {
        let rect = Rect::from_x_y_ranges(20.0..=220.0, 0.0..=32.0);
        assert_eq!(Calibration::new(4, 5, 0.25).marker_x(rect), 70.0);
        assert_eq!(Calibration::new(4, 5, 2.0).marker_x(rect), 220.0);
    }
}
