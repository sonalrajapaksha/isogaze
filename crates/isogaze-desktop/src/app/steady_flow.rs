use std::sync::Weak;

use isogaze_core::flow::SteadyParticleTrack;

use super::*;

#[derive(Default)]
pub(super) struct SteadyPlayback {
    geometry: Weak<Dataset>,
    time: Option<f64>,
    playing: bool,
    last_tick: Option<f64>,
}

impl SteadyPlayback {
    fn tick(&mut self, now: f64, [first, last]: [f64; 2]) {
        let clock = self.last_tick.replace(now);
        if !self.playing {
            return;
        }
        let elapsed = clock.map_or(0.0, |previous| (now - previous).clamp(0.0, 0.1));
        let speed = (last - first) / 8.0;
        let time = self.time.unwrap_or(0.0);
        self.time = Some(if last <= 0.0 {
            let next = time - elapsed * speed;
            if next < first { last } else { next }
        } else {
            let next = time + elapsed * speed;
            if next > last {
                0.0_f64.max(first)
            } else {
                next
            }
        });
    }
}

impl DesktopTabViewer<'_> {
    fn latest_streamlines(&self) -> Option<Arc<Dataset>> {
        let outputs = &self.committed_outputs?.output;
        self.outline
            .rows()
            .into_iter()
            .rev()
            .filter(|row| row.visible)
            .find_map(|row| match outputs.get(&row.node.id) {
                Some(ExecutionOutput::Filtered(filter))
                    if filter.filter == "streamlines" && !filter.dataset.cells.types.is_empty() =>
                {
                    Some(Arc::clone(&filter.dataset))
                }
                _ => None,
            })
    }

    pub(super) fn ui_steady_playback(&mut self, ui: &mut egui::Ui) {
        if self.time_series.is_some() {
            return;
        }
        let Some(geometry) = self.latest_streamlines() else {
            *self.steady_playback = SteadyPlayback::default();
            return;
        };
        let Some(track) = SteadyParticleTrack::new(&geometry) else {
            return;
        };
        let playback = &mut *self.steady_playback;
        let key = Arc::downgrade(&geometry);
        if !Weak::ptr_eq(&key, &playback.geometry) {
            *playback = SteadyPlayback {
                geometry: key,
                ..Default::default()
            };
        }
        let [first, last] = track.interval();
        let clock = ui.input(|input| input.time);
        playback.tick(clock, [first, last]);
        let label = if playback.playing {
            "Pause particles"
        } else {
            "Play particles"
        };
        if ui.button(label).clicked() {
            playback.playing = !playback.playing;
            playback.time.get_or_insert(0.0_f64.clamp(first, last));
        }
        if let Some(time) = &mut playback.time {
            time_row(ui, time, first..=last);
        }
        if playback.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(super) fn paint_steady_particles(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        project: impl Fn([f64; 3]) -> Option<egui::Pos2>,
    ) {
        if self.time_series.is_some() {
            return;
        }
        let Some(time) = self.steady_playback.time else {
            return;
        };
        let Some(mesh) = self.steady_playback.geometry.upgrade() else {
            return;
        };
        let Some(track) = SteadyParticleTrack::new(&mesh) else {
            return;
        };
        let palette = super::chrome::panel_palette(ui);
        let painter = ui.painter_at(rect);
        for position in track.positions(time).into_iter().filter_map(project) {
            painter.circle_filled(position, 4.0, palette.caution);
            painter.circle_stroke(position, 4.0, (1.0, palette.ink));
        }
    }
}

fn time_row(ui: &mut egui::Ui, time: &mut f64, range: std::ops::RangeInclusive<f64>) {
    let label = ui.label("Integration time (s)").id;
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    let from_the_right = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(size, from_the_right, |ui| {
        ui.add(
            egui::DragValue::new(time)
                .range(range.clone())
                .speed((range.end() - range.start()) / 200.0)
                .max_decimals(3),
        )
        .labelled_by(label);
        ui.spacing_mut().slider_width = ui.available_width().max(24.0);
        ui.add(egui::Slider::new(time, range).show_value(false))
            .labelled_by(label);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_row_stays_inside_a_narrow_panel() {
        for width in [180.0, 214.0, 252.0] {
            for last in [0.002, 25.71, 123_456.789] {
                let context = egui::Context::default();
                let mut time = last;
                let mut used = 0.0;
                let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                    ui.set_max_width(width);
                    used = ui
                        .scope(|ui| time_row(ui, &mut time, -last..=last))
                        .response
                        .rect
                        .width();
                });
                output.textures_delta.clear();
                assert!(used <= width + 0.5, "{width} {last}: {used}");
            }
        }
    }
}
