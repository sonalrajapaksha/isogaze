use super::chrome::panel_palette;
use super::*;
use crate::render::{MOST_SAMPLES, Opacities, OpacityCurve, VolumeRequest};
use crate::view_jobs::SampledVolume;
use isogaze_core::graph::CancellationToken;
use std::sync::Weak;

const LEAST_SAMPLES: usize = 16;
const USUAL_SAMPLES: usize = 96;

struct VolumeKey {
    dataset: Weak<Dataset>,
    request: VolumeRequest,
}

impl VolumeKey {
    fn is_for(&self, dataset: &Arc<Dataset>, request: &VolumeRequest) -> bool {
        std::ptr::eq(self.dataset.as_ptr(), Arc::as_ptr(dataset)) && self.request == *request
    }
}

struct Sampling {
    key: VolumeKey,
    job_id: u64,
    cancellation: CancellationToken,
}

pub(super) struct InsideView {
    pub(super) whole: f32,
    pub(super) opacities: Opacities,
    pub(super) shows_volume: bool,
    pub(super) samples: usize,
    pub(super) curve: OpacityCurve,
    ready: Option<(VolumeKey, SampledVolume)>,
    sampling: Option<Sampling>,
    refused: Option<(VolumeKey, String)>,
}

impl Default for InsideView {
    fn default() -> Self {
        Self {
            whole: 1.0,
            opacities: Opacities::default(),
            shows_volume: false,
            samples: USUAL_SAMPLES,
            curve: OpacityCurve::default(),
            ready: None,
            sampling: None,
            refused: None,
        }
    }
}

impl InsideView {
    pub(super) fn status(&self) -> Option<(String, bool)> {
        if !self.shows_volume {
            return None;
        }
        if self.sampling.is_some() {
            return Some(("Sampling the volume…".into(), false));
        }
        if let Some((_, reason)) = &self.refused {
            return Some((reason.clone(), true));
        }
        self.ready
            .as_ref()
            .map(|(_, volume)| (volume.grid.label(), false))
    }

    fn show_volume(&mut self, shows: bool) {
        self.shows_volume = shows;
        if shows && self.opacities.source == 1.0 {
            self.opacities.source = 0.0;
        } else if !shows && self.opacities.source == 0.0 {
            self.opacities.source = 1.0;
        }
        self.refused = None;
    }

    fn stop_sampling(&mut self) {
        if let Some(sampling) = self.sampling.take() {
            sampling.cancellation.cancel();
        }
    }
}

impl DesktopApp {
    pub(super) fn show_inside(&mut self, snapshot: Arc<RenderSnapshot>) -> Arc<RenderSnapshot> {
        let snapshot = if self.inside.opacities.source == 0.0 {
            snapshot.with_model_outline(&mut self.outline_cache)
        } else {
            snapshot
        };
        if !self.inside.shows_volume {
            self.inside.stop_sampling();
            self.inside.ready = None;
            return snapshot;
        }
        let Some((association, name)) = snapshot.active_field.clone() else {
            return snapshot;
        };
        let request = VolumeRequest {
            association,
            name,
            display: snapshot.vector_display,
            samples: self.inside.samples,
        };
        let dataset = &snapshot.dataset;
        if let Some((key, volume)) = &self.inside.ready
            && key.is_for(dataset, &request)
        {
            let grid = Arc::clone(&volume.grid);
            return snapshot.with_volume(grid, &self.inside.curve);
        }
        let is_known = [
            self.inside.sampling.as_ref().map(|sampling| &sampling.key),
            self.inside.refused.as_ref().map(|(key, _)| key),
        ]
        .into_iter()
        .flatten()
        .any(|key| key.is_for(dataset, &request));
        if !is_known {
            self.sample_volume(Arc::clone(dataset), request);
        }
        snapshot
    }

    fn sample_volume(&mut self, dataset: Arc<Dataset>, request: VolumeRequest) {
        self.inside.stop_sampling();
        self.inside.ready = None;
        self.inside.refused = None;
        let key = VolumeKey {
            dataset: Arc::downgrade(&dataset),
            request: request.clone(),
        };
        match self.jobs.submit_volume(dataset, request) {
            Ok((job_id, cancellation)) => {
                self.inside.sampling = Some(Sampling {
                    key,
                    job_id,
                    cancellation,
                });
            }
            Err(reason) => self.inside.refused = Some((key, reason)),
        }
    }

    pub(super) fn receive_volume(&mut self, job_id: u64, result: Result<SampledVolume, String>) {
        let Some(sampling) = self
            .inside
            .sampling
            .take_if(|sampling| sampling.job_id == job_id)
        else {
            return;
        };
        match result {
            Ok(volume) => self.inside.ready = Some((sampling.key, volume)),
            Err(reason) => self.inside.refused = Some((sampling.key, reason)),
        }
        self.rebuild_render_snapshot();
    }

    pub(super) fn settle_volume(&mut self) {
        let stopped = self
            .inside
            .sampling
            .take_if(|sampling| !self.jobs.is_active(sampling.job_id));
        if let Some(sampling) = stopped {
            self.inside.refused = Some((sampling.key, "The volume was not sampled".into()));
        }
    }
}

pub(super) fn settings_menu(ui: &mut egui::Ui, title: &str, contents: impl FnOnce(&mut egui::Ui)) {
    egui::containers::menu::MenuButton::new(title)
        .config(
            egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside),
        )
        .ui(ui, contents);
}

fn percent(ui: &mut egui::Ui, name: &str, share: &mut f32) -> bool {
    let mut shown = *share * 100.0;
    let changed = ui
        .horizontal(|ui| {
            let slider = egui::Slider::new(&mut shown, 0.0..=100.0)
                .suffix(" %")
                .max_decimals(0);
            let response = ui.add(slider);
            label_accesskit_node(ui.ctx(), response.id, name);
            ui.label(name);
            response.changed()
        })
        .inner;
    if changed {
        *share = shown / 100.0;
    }
    changed
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_inside(&mut self, ui: &mut egui::Ui) {
        settings_menu(ui, "Inside", |ui| {
            ui.set_min_width(300.0);
            ui.strong("Opacity");
            if percent(ui, "Everything", &mut self.inside.whole) {
                self.actions.mark_render_dirty = true;
            }
            let mut rebuilds = percent(ui, "Model surface", &mut self.inside.opacities.source);
            if let Some(outputs) = self.committed_outputs {
                for (&node, output) in outputs.output.iter() {
                    let is_layer = !matches!(output, ExecutionOutput::Source(_))
                        && output.kind() != "streamlines"
                        && output.dataset().is_some();
                    if !is_layer {
                        continue;
                    }
                    let share = self.inside.opacities.nodes.entry(node).or_insert(1.0);
                    rebuilds |= percent(ui, &format!("#{} {}", node.0, output.kind()), share);
                }
            }
            ui.weak(
                "Up to 8 see-through layers are sorted for each pixel. A result at 0 % is hidden.",
            );
            ui.separator();
            let mut shows = self.inside.shows_volume;
            if ui
                .checkbox(&mut shows, "Show the field as a volume")
                .changed()
            {
                self.inside.show_volume(shows);
                rebuilds = true;
            }
            if shows {
                rebuilds |= self.volume_settings(ui);
            }
            self.actions.rebuild_snapshot |= rebuilds;
        });
        if let Some((message, is_error)) = self.inside.status() {
            let palette = panel_palette(ui);
            let color = if is_error {
                palette.fault
            } else {
                palette.secondary
            };
            ui.colored_label(color, message).on_hover_text(
                "The volume is an approximation. It is drawn from values on a regular grid, not from the cells.",
            );
        }
    }

    fn volume_settings(&mut self, ui: &mut egui::Ui) -> bool {
        let mut samples = self.inside.samples;
        let response = ui
            .horizontal(|ui| {
                let label = ui.label("Samples along the long side");
                ui.add(
                    egui::DragValue::new(&mut samples)
                        .range(LEAST_SAMPLES..=MOST_SAMPLES)
                        .update_while_editing(false),
                )
                .labelled_by(label.id)
            })
            .inner;
        let mut changed = false;
        if samples != self.inside.samples && !response.dragged() {
            self.inside.samples = samples;
            changed = true;
        }
        ui.label("Opacity along the color range");
        let mut points = self.inside.curve.points().to_vec();
        let mut edited = false;
        let mut removed = None;
        let count = points.len();
        for (index, [position, opacity]) in points.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                for (name, share) in [("At", position), ("opacity", opacity)] {
                    let label = ui.label(name);
                    let mut shown = *share * 100.0;
                    let response = ui.add(
                        egui::DragValue::new(&mut shown)
                            .range(0.0..=100.0)
                            .max_decimals(0)
                            .suffix(" %"),
                    );
                    label_accesskit_node(
                        ui.ctx(),
                        response.id,
                        &format!("Point {} {}", index + 1, name.to_lowercase()),
                    );
                    if response.labelled_by(label.id).changed() {
                        *share = shown / 100.0;
                        edited = true;
                    }
                }
                if ui
                    .add_enabled(count > 2, egui::Button::new("Remove"))
                    .clicked()
                {
                    removed = Some(index);
                }
            });
        }
        if let Some(index) = removed {
            points.remove(index);
            edited = true;
        }
        if ui
            .add_enabled(count < 16, egui::Button::new("Add opacity point"))
            .clicked()
            && let Some(widest) = points
                .windows(2)
                .max_by(|a, b| (a[1][0] - a[0][0]).total_cmp(&(b[1][0] - b[0][0])))
        {
            let middle = std::array::from_fn(|part| 0.5 * (widest[0][part] + widest[1][part]));
            points.push(middle);
            edited = true;
        }
        if edited && let Some(curve) = OpacityCurve::new(points) {
            self.inside.curve = curve;
            changed = true;
        }
        changed
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::app::tests::wait_desktop_idle;

    pub(in crate::app) fn opened(fixture: &str) -> DesktopApp {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02")
            .join(fixture);
        assert!(app.load_source(path, Duration::ZERO, None));
        wait_desktop_idle(&mut app, 20);
        app
    }

    #[test]
    fn the_volume_is_sampled_in_the_worker_and_its_grid_is_named() {
        let mut app = opened("f-mesh.vtu");
        app.inside.show_volume(true);
        app.rebuild_render_snapshot();
        assert_eq!(app.inside.opacities.source, 0.0);
        assert!(app.render_snapshot.as_ref().unwrap().volume.is_none());
        assert_eq!(
            app.inside.status(),
            Some(("Sampling the volume…".into(), false))
        );
        wait_desktop_idle(&mut app, 20);
        assert!(app.render_snapshot.as_ref().unwrap().volume.is_some());
        let (label, is_error) = app.inside.status().unwrap();
        assert!(label.contains("96") && !is_error, "{label}");
        app.inside.show_volume(false);
        app.rebuild_render_snapshot();
        assert!(app.render_snapshot.as_ref().unwrap().volume.is_none());
        assert_eq!(app.inside.opacities.source, 1.0);
        assert_eq!(app.inside.status(), None);
    }

    #[test]
    fn a_stopped_volume_says_so_and_does_not_start_again() {
        let mut app = opened("f-mesh.vtu");
        app.inside.show_volume(true);
        app.rebuild_render_snapshot();
        assert!(app.jobs.request_cancel());
        wait_desktop_idle(&mut app, 20);
        let (_, is_error) = app.inside.status().unwrap();
        let has_volume = app.render_snapshot.as_ref().unwrap().volume.is_some();
        assert!(is_error != has_volume);
        assert!(!app.jobs.has_active_job());
    }
}
