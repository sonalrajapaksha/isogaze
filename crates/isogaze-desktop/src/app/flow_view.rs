use std::sync::{
    Weak,
    mpsc::{self, Receiver, TryRecvError},
};

use isogaze_core::{
    flow::{FlowFrame, Seeds, TemporalFlow, Trace, TraceOptions},
    graph::CancellationToken,
    resources::{Lease, Resources},
};

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Display {
    #[default]
    Particles,
    Pathlines,
    Streaklines,
}

struct Traces {
    by_release: Vec<Vec<Trace>>,
    _lease: Lease,
}

type TraceJob = (CancellationToken, Receiver<Result<Traces, String>>);

#[derive(Default)]
pub(super) struct FlowView {
    mode: Display,
    series: Weak<TimeSeries>,
    velocity: Option<(Association, String)>,
    job: Option<TraceJob>,
    traces: Option<Traces>,
    message: String,
}

impl Drop for FlowView {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl FlowView {
    fn cancel(&mut self) {
        if let Some((token, _)) = self.job.take() {
            token.cancel();
        }
    }

    fn poll(&mut self) {
        if let Some((_, receiver)) = &self.job {
            match receiver.try_recv() {
                Ok(Ok(traces)) => {
                    self.traces = Some(traces);
                    self.job = None;
                }
                Ok(Err(error)) => {
                    self.message = error;
                    self.job = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.message = "Particle calculation ended without a result.".into();
                    self.job = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
    }
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_temporal_flow(&mut self, ui: &mut egui::Ui) {
        let Some(series) = self.time_series.filter(|series| series.frames.len() > 1) else {
            self.flow_view.cancel();
            self.flow_view.traces = None;
            return;
        };
        let state = &mut *self.flow_view;
        let series_key = Arc::downgrade(series);
        if !Weak::ptr_eq(&state.series, &series_key) {
            state.cancel();
            state.traces = None;
            state.velocity = None;
            state.series = series_key;
        }
        state.poll();
        ui.menu_button("Temporal flow", |ui| {
            let velocity_fields = &series.frames[0].dataset.fields;
            let choices = velocity_fields.iter().filter(|field| field.components == 3);
            if state.velocity.is_none() {
                state.velocity = choices
                    .clone()
                    .find(|field| field.name == "velocity_m_s")
                    .or_else(|| choices.clone().next())
                    .map(|field| (field.association, field.name.clone()));
            }
            egui::ComboBox::from_label("Particle velocity")
                .selected_text(
                    state
                        .velocity
                        .as_ref()
                        .map_or("Select a vector field", |field| field.1.as_str()),
                )
                .show_ui(ui, |ui| {
                    for field in choices {
                        ui.selectable_value(
                            &mut state.velocity,
                            Some((field.association, field.name.clone())),
                            format!("{} ({:?})", field.name, field.association),
                        );
                    }
                });
            let prior_mode = state.mode;
            ui.radio_value(&mut state.mode, Display::Particles, "Massless particles");
            ui.radio_value(&mut state.mode, Display::Pathlines, "Pathlines");
            ui.radio_value(&mut state.mode, Display::Streaklines, "Streaklines");
            if state.mode != prior_mode
                && (state.mode == Display::Streaklines || prior_mode == Display::Streaklines)
            {
                state.cancel();
                state.traces = None;
            }
            if state.job.is_some() {
                ui.spinner();
                if ui.button("Cancel particle calculation").clicked() {
                    state.cancel();
                }
            } else if ui
                .add_enabled(
                    state.velocity.is_some(),
                    egui::Button::new("Release from inlet"),
                )
                .clicked()
                && let Some((association, field)) = state.velocity.clone()
            {
                state.message.clear();
                state.traces = None;
                let (tx, rx) = mpsc::channel();
                let token = CancellationToken::default();
                let cancelled = token.clone();
                state.job = Some((token, rx));
                let series = Arc::clone(series);
                let budget = self.budgets.clone();
                let context = ui.ctx().clone();
                let mode = state.mode;
                std::thread::spawn(move || {
                    let result = (|| {
                        let budget = budget?;
                        let frames: Vec<_> = series
                            .frames
                            .iter()
                            .map(|frame| FlowFrame {
                                time: frame.time,
                                dataset: &frame.dataset,
                            })
                            .collect();
                        let locator_memory = frames
                            .iter()
                            .map(|frame| frame.dataset.cells.types.len() as u64)
                            .sum::<u64>()
                            .saturating_mul(256);
                        let _locator = budget
                            .reserve(
                                Resources {
                                    memory: locator_memory,
                                    ..Default::default()
                                },
                                "temporal flow cell locators",
                            )
                            .map_err(|e| e.to_string())?;
                        let release_count = if mode == Display::Streaklines { 20 } else { 1 };
                        let options = TraceOptions::default();
                        let memory = 36
                            * release_count as u64
                            * options.max_steps as u64
                            * std::mem::size_of::<isogaze_core::flow::TracePoint>() as u64
                            * 2;
                        let lease = budget
                            .reserve(
                                Resources {
                                    memory,
                                    ..Default::default()
                                },
                                "particle trajectories",
                            )
                            .map_err(|e| e.to_string())?;
                        let flow = TemporalFlow::new(&frames, association, &field, || {
                            cancelled.is_cancelled()
                        })
                        .map_err(|e| e.to_string())?;
                        let start = frames[0].time;
                        let end = frames[frames.len() - 1].time;
                        let seeds = flow
                            .seeds_at(Seeds::default(), start, || cancelled.is_cancelled())
                            .map_err(|e| e.to_string())?;
                        let by_release = (0..release_count)
                            .map(|i| {
                                let release =
                                    start + (end - start) * i as f64 / release_count as f64;
                                seeds
                                    .iter()
                                    .map(|&seed| {
                                        let mut traces = flow.pathlines(
                                            Seeds::Point(seed),
                                            release,
                                            end,
                                            options,
                                            || cancelled.is_cancelled(),
                                        )?;
                                        Ok(traces.remove(0))
                                    })
                                    .collect::<Result<Vec<_>, isogaze_core::flow::FlowError>>()
                            })
                            .collect::<Result<Vec<_>, _>>()
                            .map_err(|e| e.to_string())?;
                        Ok(Traces {
                            by_release,
                            _lease: lease,
                        })
                    })();
                    let _ = tx.send(result);
                    context.request_repaint();
                });
            }
            if state.traces.is_some() && ui.button("Clear particles").clicked() {
                state.traces = None;
            }
            if !state.message.is_empty() {
                ui.label(&state.message);
            }
        });
    }

    pub(super) fn paint_temporal_flow(
        &self,
        ui: &egui::Ui,
        rect: egui::Rect,
        snapshot: &RenderSnapshot,
    ) {
        let state = &*self.flow_view;
        let (Some(traces), Some(time)) = (&state.traces, self.time_display.displayed_time) else {
            return;
        };
        let project = crate::render::world_projection(
            self.camera,
            snapshot.origin_f64,
            [rect.width(), rect.height()],
        );
        let screen = |point| project(point).map(|[x, y]| rect.min + egui::vec2(x, y));
        let painter = ui.painter_at(rect);
        let palette = super::chrome::panel_palette(ui);
        let color = palette.accent;
        match state.mode {
            Display::Particles | Display::Pathlines => {
                for trace in &traces.by_release[0] {
                    let position = trace.position_at(time).and_then(screen);
                    if state.mode == Display::Pathlines {
                        let mut last = None;
                        for point in trace.points.iter().take_while(|point| point.time <= time) {
                            let next = screen(point.position);
                            if let (Some(a), Some(b)) = (last, next) {
                                painter.line_segment([a, b], (1.5, color));
                            }
                            last = next;
                        }
                        if let (Some(a), Some(b)) = (last, position) {
                            painter.line_segment([a, b], (1.5, color));
                        }
                    }
                    if let Some(position) = position {
                        painter.circle_filled(position, 3.0, color);
                    }
                }
            }
            Display::Streaklines => {
                for seed in 0..traces.by_release[0].len() {
                    let mut last = None;
                    for release in &traces.by_release {
                        let next = release[seed].position_at(time).and_then(screen);
                        if let Some(b) = next {
                            if let Some(a) = last {
                                painter.line_segment([a, b], (1.5, color));
                            }
                            painter.circle_filled(b, 2.0, color);
                        }
                        last = next;
                    }
                }
            }
        }
    }
}
