use std::sync::{
    Weak,
    mpsc::{self, Receiver, TryRecvError},
};

use isogaze_core::{
    flow::{FlowFrame, Seeds, TemporalFlow, Trace, TraceDisplay, TraceOptions, trace_geometry_at},
    graph::CancellationToken,
    resources::{Lease, Resources},
};

use super::*;

struct Traces {
    by_release: Vec<Vec<Trace>>,
    _lease: Lease,
}

#[derive(Clone)]
pub(super) struct ShownFlow {
    traces: Arc<Traces>,
    generation: u64,
    time: f64,
    mode: TraceDisplay,
}

impl ShownFlow {
    pub(super) fn geometry(&self) -> Option<Dataset> {
        let geometry = trace_geometry_at(
            self.generation,
            &self.traces.by_release,
            self.time,
            self.mode,
        )
        .ok()?;
        (!geometry.cells.types.is_empty()).then_some(geometry)
    }
}

type TraceJob = (CancellationToken, Receiver<Result<Traces, String>>);

#[derive(Default)]
pub(super) struct FlowView {
    mode: TraceDisplay,
    series: Weak<TimeSeries>,
    velocity: Option<(Association, String)>,
    job: Option<TraceJob>,
    traces: Option<Arc<Traces>>,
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

    pub(super) fn shown_flow(
        &self,
        time: Option<f64>,
        series: Option<&Arc<TimeSeries>>,
        generation: u64,
    ) -> Option<ShownFlow> {
        let time = time?;
        let series = series?;
        if !Weak::ptr_eq(&self.series, &Arc::downgrade(series)) {
            return None;
        }
        Some(ShownFlow {
            traces: Arc::clone(self.traces.as_ref()?),
            generation,
            time,
            mode: self.mode,
        })
    }

    fn poll(&mut self) -> bool {
        if let Some((_, receiver)) = &self.job {
            match receiver.try_recv() {
                Ok(Ok(traces)) => {
                    self.traces = Some(Arc::new(traces));
                    self.job = None;
                    return true;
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
        false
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
        self.actions.rebuild_snapshot |= state.poll();
        ui.menu_button("Particle paths", |ui| {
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
            ui.radio_value(
                &mut state.mode,
                TraceDisplay::Particles,
                "Massless particles",
            );
            ui.radio_value(&mut state.mode, TraceDisplay::Pathlines, "Pathlines");
            ui.radio_value(&mut state.mode, TraceDisplay::Streaklines, "Streaklines");
            self.actions.rebuild_snapshot |= state.mode != prior_mode;
            if state.mode != prior_mode
                && (state.mode == TraceDisplay::Streaklines
                    || prior_mode == TraceDisplay::Streaklines)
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
                self.actions.rebuild_snapshot = true;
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
                        let release_count = if mode == TraceDisplay::Streaklines {
                            20
                        } else {
                            1
                        };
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
                        lease.mark_allocated();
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
                self.actions.rebuild_snapshot = true;
            }
            if !state.message.is_empty() {
                ui.label(&state.message);
            }
        });
    }
}
