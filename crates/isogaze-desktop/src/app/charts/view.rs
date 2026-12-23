use eframe::egui;

use isogaze_core::chart::{Chart, ChartSample};

#[derive(Clone, Copy)]
pub(super) struct ChartView {
    centre: [f64; 2],
    scale: f64,
    pub(super) selection: Option<ChartSample>,
}

impl Default for ChartView {
    fn default() -> Self {
        Self {
            centre: [0.5; 2],
            scale: 1.0,
            selection: None,
        }
    }
}

impl ChartView {
    pub(super) fn controls(&mut self, ui: &mut egui::Ui, chart: &Chart) -> Option<ChartSample> {
        let mut marked = None;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Zoom in").clicked() {
                self.zoom(1.5);
            }
            if ui.button("Zoom out").clicked() {
                self.zoom(1.0 / 1.5);
            }
            for (name, offset) in [
                ("Pan left", [-0.2, 0.0]),
                ("Pan right", [0.2, 0.0]),
                ("Pan down", [0.0, -0.2]),
                ("Pan up", [0.0, 0.2]),
            ] {
                if ui.button(name).clicked() {
                    self.pan(offset);
                }
            }
            if ui.button("Reset chart view").clicked() {
                self.reset();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (previous, label) in [
                (true, "Previous chart sample"),
                (false, "Next chart sample"),
            ] {
                if ui.button(label).clicked() {
                    self.move_selection(chart, previous);
                }
            }
            if let Some(sample) = self.selection {
                ui.label(format!(
                    "{} = {} · {} = {}",
                    chart.x_label, sample.x, chart.y_label, sample.y
                ));
                let label = if sample.time.is_some() {
                    "Seek to chart sample"
                } else {
                    "Mark chart sample in 3D"
                };
                if ui
                    .add_enabled(
                        sample.position.is_some() || sample.time.is_some(),
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    marked = Some(sample);
                }
            }
        });
        marked
    }

    pub(super) fn project(self, fractions: [f64; 2], area: egui::Rect) -> egui::Pos2 {
        let [x, y] =
            std::array::from_fn(|axis| 0.5 + (fractions[axis] - self.centre[axis]) * self.scale);
        egui::pos2(
            area.left() + x as f32 * area.width(),
            area.bottom() - y as f32 * area.height(),
        )
    }

    pub(super) fn fraction(self, axis: usize, screen_fraction: f64) -> f64 {
        self.centre[axis] + (screen_fraction - 0.5) / self.scale
    }

    pub(super) fn zoom(&mut self, factor: f64) {
        self.scale = (self.scale * factor).clamp(1.0, 128.0);
        self.pan([0.0; 2]);
    }

    pub(super) fn pan(&mut self, offset: [f64; 2]) {
        let half = 0.5 / self.scale;
        for (centre, step) in self.centre.iter_mut().zip(offset) {
            *centre = (*centre + step / self.scale).clamp(half, 1.0 - half);
        }
    }

    pub(super) fn reset(&mut self) {
        self.centre = [0.5; 2];
        self.scale = 1.0;
    }

    fn move_selection(&mut self, chart: &Chart, previous: bool) {
        let samples = || {
            chart
                .series
                .iter()
                .flat_map(|series| &series.samples)
                .filter(|sample| sample.x.is_finite() && sample.y.is_finite())
        };
        let Some(picked) = self.selection else {
            self.selection = samples().next().copied();
            return;
        };
        let next = if previous {
            samples()
                .rev()
                .skip_while(|sample| **sample != picked)
                .nth(1)
        } else {
            samples().skip_while(|sample| **sample != picked).nth(1)
        };
        self.selection = next.copied().or(self.selection);
    }
}

pub(super) fn nearest_pick(
    chart: &Chart,
    position: [f64; 3],
    time: Option<f64>,
) -> Option<ChartSample> {
    let distance = |point: [f64; 3]| {
        point
            .into_iter()
            .zip(position)
            .fold(0.0_f64, |sum, (a, b)| sum.hypot(a - b))
    };
    let time_distance =
        |sample: &ChartSample| sample.time.zip(time).map_or(0.0, |(a, b)| (a - b).abs());
    chart
        .series
        .iter()
        .flat_map(|series| &series.samples)
        .filter(|sample| sample.x.is_finite() && sample.y.is_finite())
        .filter_map(|sample| Some((distance(sample.position?), sample)))
        .min_by(|(a, sample_a), (b, sample_b)| {
            a.total_cmp(b)
                .then_with(|| time_distance(sample_a).total_cmp(&time_distance(sample_b)))
        })
        .map(|(_, sample)| *sample)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_pan_and_reset_preserve_a_bounded_chart_view() {
        let mut view = ChartView::default();
        view.zoom(2.0);
        assert_eq!(view.fraction(0, 0.0), 0.25);
        view.pan([2.0, -2.0]);
        assert_eq!(view.fraction(0, 1.0), 1.0);
        assert_eq!(view.fraction(1, 0.0), 0.0);
        view.reset();
        assert_eq!(view.fraction(0, 0.0), 0.0);
        assert_eq!(view.fraction(1, 1.0), 1.0);
    }
}
