use std::io::{Read, Write};

use super::{
    scene::{FiltersShown, SceneLook},
    *,
};
use crate::render::{ColorMap, ColorStop, RangeMode, default_field_choice};

type Range = Option<[f64; 2]>;

#[allow(dead_code)]
#[derive(Default)]
pub(super) struct ColorEditor {
    file: String,
    json: String,
    message: String,
    settings_open: bool,
    range_inputs: [String; 2],
    range_error: bool,
    all_time: Option<AllTimeRange>,
}

struct AllTimeRange {
    series: std::sync::Weak<TimeSeries>,
    association: Association,
    name: String,
    display: VectorDisplay,
    filters: FiltersShown,
    result: Range,
    pending: Option<std::sync::mpsc::Receiver<Result<Range, String>>>,
    cancel: isogaze_core::graph::CancellationToken,
}

impl Drop for AllTimeRange {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl DesktopApp {
    pub(super) fn resolved_color_transfer(
        &mut self,
        mesh: &Dataset,
        look: &SceneLook,
    ) -> ColorTransfer {
        let mut transfer = self.colormap.clone().with_visible_cut(self.cut_open);
        if transfer.range_mode != RangeMode::AllTime {
            self.color_editor.all_time = None;
            return transfer;
        }
        let Some(series) = self.time.series() else {
            self.color_editor.all_time = None;
            return transfer;
        };
        let Some((association, name)) = self
            .active_field
            .clone()
            .filter(|(association, name)| mesh.field(*association, name).is_some())
            .or_else(|| default_field_choice(mesh))
        else {
            self.color_editor.all_time = None;
            return transfer;
        };
        let display = self.vector_display;
        let filters = look.filters_shown();
        let series_key = Arc::downgrade(series);
        if let Some(cache) = &self.color_editor.all_time
            && std::sync::Weak::ptr_eq(&cache.series, &series_key)
            && cache.association == association
            && cache.name == name
            && cache.display == display
            && cache.filters == filters
        {
            transfer.all_time_range = cache.result;
            return transfer;
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let cancel = isogaze_core::graph::CancellationToken::default();
        let token = cancel.clone();
        let field = name.clone();
        let steps = self.time_steps();
        let budgets = self.jobs.budgets_result();
        let look = look.clone();
        std::thread::spawn(move || {
            let range = budgets.and_then(|budgets| {
                look.whole_range(&steps, association, &field, &budgets, &token)
            });
            let _ = sender.send(range);
        });
        self.color_editor.all_time = Some(AllTimeRange {
            series: series_key,
            association,
            name,
            display,
            filters,
            result: None,
            pending: Some(receiver),
            cancel,
        });
        transfer
    }

    pub(super) fn poll_color_range(&mut self, ctx: &egui::Context) {
        let Some(cache) = &mut self.color_editor.all_time else {
            return;
        };
        let Some(job) = &cache.pending else { return };
        match job.try_recv() {
            Ok(range) => {
                cache.pending = None;
                match range {
                    Ok(range) => cache.result = range,
                    Err(error) => {
                        self.status_banner = Some((
                            format!("The color range for all time steps was not found: {error}"),
                            true,
                        ));
                    }
                }
                self.rebuild_render_snapshot();
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50))
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => cache.pending = None,
        }
    }
}

#[allow(dead_code)]
impl DesktopTabViewer<'_> {
    pub(super) fn ui_color_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let response = egui::ComboBox::from_id_salt("colormap_combo")
            .selected_text(if self.colormap.custom.is_some() {
                "Custom map"
            } else {
                self.colormap.preset.label()
            })
            .show_ui(ui, |ui| {
                let palette = super::chrome::panel_palette(ui);
                for preset in ColorMap::ALL {
                    let selected = self.colormap.custom.is_none() && self.colormap.preset == preset;
                    ui.horizontal(|ui| {
                        paint_colormap_swatch(ui, preset, palette);
                        if ui.selectable_label(selected, preset.label()).clicked() {
                            self.colormap.preset = preset;
                            self.colormap.custom = None;
                            self.actions.rebuild_snapshot = true;
                        }
                    });
                }
            })
            .response;
        label_accesskit_node(ctx, response.id, "Color map");
        self.a11y.colormap_combo_node = describe_accesskit_node(ctx, response.id);
        if ui
            .toggle_value(&mut self.color_editor.settings_open, "Colors")
            .on_hover_text("Color map and range settings")
            .changed()
            && self.color_editor.settings_open
        {
            self.color_editor.range_inputs =
                self.colormap.custom_range.map(|value| value.to_string());
            self.color_editor.range_error = false;
        }
        if self
            .color_editor
            .all_time
            .as_ref()
            .is_some_and(|cache| cache.pending.is_some())
        {
            ui.label("Calculating the all-time range…");
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if let Some(message) = self
            .render_snapshot
            .and_then(|snap| snap.color_domain.message)
            && self
                .render_snapshot
                .is_some_and(|snap| snap.field_stats.is_some())
        {
            ui.colored_label(super::chrome::panel_palette(ui).fault, message);
        }
    }
    pub(super) fn ui_color_settings(&mut self, ui: &mut egui::Ui) {
        if !self.color_editor.settings_open {
            return;
        }
        let before = self.colormap.clone();
        egui::Frame::group(ui.style()).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for preset in ColorMap::ALL {
                    if ui
                        .selectable_label(
                            self.colormap.custom.is_none() && self.colormap.preset == preset,
                            preset.label(),
                        )
                        .clicked()
                    {
                        self.colormap.preset = preset;
                        self.colormap.custom = None;
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.label("Range");
                for mode in RangeMode::ALL {
                    if ui
                        .selectable_value(&mut self.colormap.range_mode, mode, mode.label())
                        .changed()
                        && mode == RangeMode::Custom
                        && let Some(snapshot) = self.render_snapshot
                    {
                        self.colormap.custom_range = snapshot.color_domain.range;
                        self.color_editor.range_inputs =
                            self.colormap.custom_range.map(|value| value.to_string());
                        self.color_editor.range_error = false;
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.colormap.reversed, "Reverse map");
                ui.checkbox(&mut self.colormap.log, "Log scale");
                let label = ui.label("Color steps");
                ui.add(egui::DragValue::new(&mut self.colormap.steps).range(0..=256))
                    .labelled_by(label.id)
                    .on_hover_text("Use zero steps for a continuous scale");
            });
            if self.colormap.range_mode == RangeMode::Visible {
                ui.weak("Primary shown mesh, including occluded samples. Hidden nodes are excluded. Slice cutaways apply at full resolution.");
            }
            if self.colormap.range_mode == RangeMode::Custom {
                ui.horizontal_wrapped(|ui| {
                    let mut submit = false;
                    for (label, bound) in ["Minimum", "Maximum"]
                        .into_iter()
                        .zip(&mut self.color_editor.range_inputs)
                    {
                        let label = ui.label(label);
                        let response = ui
                            .add(egui::TextEdit::singleline(bound).desired_width(110.0))
                            .labelled_by(label.id);
                        submit |= response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                    }
                    if ui.button("Apply range").clicked() || submit {
                        let valid = match self
                            .color_editor
                            .range_inputs
                            .each_ref()
                            .map(|input| input.trim().parse::<f64>())
                        {
                            [Ok(lo), Ok(hi)] if lo.is_finite() && hi.is_finite() && lo <= hi => {
                                Some([lo, hi])
                            }
                            _ => None,
                        };
                        self.color_editor.range_error = valid.is_none();
                        if let Some(range) = valid {
                            self.colormap.custom_range = range;
                        }
                    }
                    if self.color_editor.range_error {
                        ui.colored_label(
                            super::chrome::panel_palette(ui).fault,
                            "Enter finite bounds with minimum at or below maximum.",
                        );
                    }
                });
            }
            ui.collapsing("Color points and special colors", |ui| {
                ui.horizontal_wrapped(|ui| {
                    for (label, color) in [
                        ("Missing value", &mut self.colormap.missing),
                        ("Below range", &mut self.colormap.below),
                        ("Above range", &mut self.colormap.above),
                    ] {
                        let label = ui.label(label);
                        ui.color_edit_button_srgb(color).labelled_by(label.id);
                    }
                });
                if self.colormap.custom.is_none() && ui.button("Edit preset color points").clicked()
                {
                    self.colormap.edit_stops();
                }
                if self.colormap.custom.is_some() {
                    edit_points(ui, self.colormap.edit_stops());
                }
            });
            ui.collapsing("Share color map JSON", |ui| {
                self.color_editor.share(ui, self.colormap)
            });
        });
        self.actions.rebuild_snapshot |= before != *self.colormap;
    }
}

fn edit_points(ui: &mut egui::Ui, stops: &mut Vec<ColorStop>) {
    let mut remove = None;
    for index in 0..stops.len() {
        let lo = stops
            .get(index.wrapping_sub(1))
            .map_or(0.0, |stop| stop.position + 1e-7);
        let hi = stops
            .get(index + 1)
            .map_or(1.0, |stop| stop.position - 1e-7);
        let can_remove = stops.len() > 2;
        let stop = &mut stops[index];
        ui.push_id(index, |ui| {
            ui.horizontal(|ui| {
                let position = ui.label(format!("Position {}", index + 1));
                ui.add_enabled(
                    lo <= hi,
                    egui::DragValue::new(&mut stop.position)
                        .range(lo..=hi)
                        .speed(0.002),
                )
                .labelled_by(position.id);
                let response = ui.color_edit_button_srgb(&mut stop.rgb);
                label_accesskit_node(ui.ctx(), response.id, &format!("Color point {}", index + 1));
                if ui
                    .add_enabled(can_remove, egui::Button::new("Remove"))
                    .clicked()
                {
                    remove = Some(index);
                }
            });
        });
    }
    if let Some(index) = remove {
        stops.remove(index);
    }
    if ui
        .add_enabled(stops.len() < 256, egui::Button::new("Add color point"))
        .clicked()
        && let Some((index, pair)) = stops.windows(2).enumerate().max_by(|(_, a), (_, b)| {
            (a[1].position - a[0].position).total_cmp(&(b[1].position - b[0].position))
        })
    {
        let position = pair[0].position.midpoint(pair[1].position);
        let rgb = std::array::from_fn(|i| pair[0].rgb[i].midpoint(pair[1].rgb[i]));
        if position > pair[0].position && position < pair[1].position {
            stops.insert(index + 1, ColorStop { position, rgb });
        }
    }
}

impl ColorEditor {
    pub(super) fn set_range_inputs(&mut self, range: [f64; 2]) {
        self.range_inputs = range.map(|value| value.to_string());
        self.range_error = false;
    }

    pub(super) fn all_time_pending(&self) -> bool {
        self.all_time
            .as_ref()
            .is_some_and(|cache| cache.pending.is_some())
    }

    pub(super) fn ui_custom_range_inputs(
        &mut self,
        ui: &mut egui::Ui,
        colormap: &mut ColorTransfer,
    ) {
        let mut submit = false;
        ui.horizontal(|ui| {
            for (label, bound) in ["Min", "Max"].into_iter().zip(&mut self.range_inputs) {
                let lbl = ui.label(label);
                let response = ui
                    .add(egui::TextEdit::singleline(bound).desired_width(72.0))
                    .labelled_by(lbl.id);
                submit |=
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            }
            if ui.button("Apply").clicked() || submit {
                let valid = match self
                    .range_inputs
                    .each_ref()
                    .map(|input| input.trim().parse::<f64>())
                {
                    [Ok(lo), Ok(hi)] if lo.is_finite() && hi.is_finite() && lo <= hi => {
                        Some([lo, hi])
                    }
                    _ => None,
                };
                self.range_error = valid.is_none();
                if let Some(range) = valid {
                    colormap.custom_range = range;
                }
            }
        });
        if self.range_error {
            ui.colored_label(
                super::chrome::panel_palette(ui).fault,
                "Enter finite bounds with min at or below max.",
            );
        }
    }

    pub(super) fn ui_advanced_options(&mut self, ui: &mut egui::Ui, colormap: &mut ColorTransfer) {
        ui.horizontal_wrapped(|ui| {
            for (label, color) in [
                ("Missing", &mut colormap.missing),
                ("Below", &mut colormap.below),
                ("Above", &mut colormap.above),
            ] {
                let label = ui.label(label);
                ui.color_edit_button_srgb(color).labelled_by(label.id);
            }
        });
        if colormap.custom.is_none() && ui.button("Edit color points").clicked() {
            colormap.edit_stops();
        }
        if colormap.custom.is_some() {
            edit_points(ui, colormap.edit_stops());
        }
        ui.collapsing("Share JSON", |ui| self.share(ui, colormap));
    }

    fn share(&mut self, ui: &mut egui::Ui, transfer: &mut ColorTransfer) {
        ui.horizontal(|ui| {
            let label = ui.label("JSON file");
            ui.text_edit_singleline(&mut self.file)
                .labelled_by(label.id);
        });
        ui.horizontal(|ui| {
            if ui.button("Save map").clicked() {
                let result = std::fs::File::options()
                    .write(true)
                    .create_new(true)
                    .open(self.file.trim())
                    .and_then(|mut file| file.write_all(transfer.json().as_bytes()));
                self.message =
                    result.map_or_else(|error| error.to_string(), |()| "Color map saved.".into());
            }
            if ui.button("Load map").clicked() {
                let result = (|| {
                    let mut contents = String::new();
                    std::fs::File::open(self.file.trim())
                        .map_err(|error| error.to_string())?
                        .take(65_537)
                        .read_to_string(&mut contents)
                        .map_err(|error| error.to_string())?;
                    transfer.load_json(&contents).map_err(str::to_owned)
                })();
                self.message = result.map_or_else(|error| error, |()| "Color map loaded.".into());
            }
            if ui.button("Copy JSON").clicked() {
                self.json = transfer.json();
                ui.ctx().copy_text(self.json.clone());
            }
        });
        let label = ui.label("Color map JSON");
        ui.text_edit_multiline(&mut self.json).labelled_by(label.id);
        if ui.button("Apply pasted JSON").clicked() {
            self.message = transfer
                .load_json(&self.json)
                .map_or_else(str::to_owned, |()| "Color map loaded.".into());
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }
}

fn paint_colormap_swatch(ui: &mut egui::Ui, preset: ColorMap, palette: crate::design::Palette) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 10.0), egui::Sense::hover());
    let painter = ui.painter();
    let mut transfer = ColorTransfer::default();
    transfer.preset = preset;
    let domain = transfer.domain(Some([0.0, 1.0]), None);
    let steps = 12;
    for i in 0..steps {
        let t = i as f64 / (steps - 1) as f64;
        let rgb = transfer.lookup(t, domain);
        let x0 = rect.left() + rect.width() * i as f32 / steps as f32;
        let w = rect.width() / steps as f32 + 0.5;
        painter.rect_filled(
            egui::Rect::from_min_size(egui::pos2(x0, rect.top()), egui::vec2(w, rect.height())),
            0,
            egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
        );
    }
    painter.rect_stroke(
        rect,
        0,
        egui::Stroke::new(1.0, palette.divider),
        egui::StrokeKind::Inside,
    );
}
