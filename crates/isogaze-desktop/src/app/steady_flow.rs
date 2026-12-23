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
            ui.add(egui::Slider::new(time, first..=last).text("Integration time (s)"));
        }
        if playback.playing {
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
    }

    pub(super) fn paint_steady_particles(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        snapshot: &RenderSnapshot,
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
        let project =
            crate::render::world_projection(self.camera, snapshot, [rect.width(), rect.height()]);
        let palette = super::chrome::panel_palette(ui);
        let painter = ui.painter_at(rect);
        for [x, y] in track.positions(time).into_iter().filter_map(project) {
            let position = rect.min + egui::vec2(x, y);
            painter.circle_filled(position, 4.0, palette.caution);
            painter.circle_stroke(position, 4.0, (1.0, palette.ink));
        }
    }
}
