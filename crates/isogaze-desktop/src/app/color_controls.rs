use std::io::{Read, Write};

use super::*;
use crate::render::{ColorMap, ColorStop, RangeMode, default_field_choice};

type AllTimeRange = (
    std::sync::Weak<TimeSeries>,
    (Association, String),
    VectorDisplay,
    Option<[f64; 2]>,
);

#[derive(Default)]
pub(super) struct ColorEditor {
    file: String,
    json: String,
    message: String,
    all_time_cache: Option<AllTimeRange>,
}

impl DesktopApp {
    pub(super) fn resolved_color_transfer(&mut self, mesh: &Dataset) -> ColorTransfer {
        let mut transfer = self.colormap.clone();
        if transfer.range_mode != RangeMode::AllTime {
            return transfer;
        }
        let Some(series) = self.time.series() else {
            return transfer;
        };
        let Some(key) = self
            .active_field
            .clone()
            .filter(|(association, name)| mesh.field(*association, name).is_some())
            .or_else(|| default_field_choice(mesh))
        else {
            return transfer;
        };
        let display = self.vector_display;
        if let Some((cached, cached_key, cached_display, range)) = &self.color_editor.all_time_cache
            && std::sync::Weak::ptr_eq(cached, &Arc::downgrade(series))
            && cached_key == &key
            && *cached_display == display
        {
            transfer.all_time_range = *range;
            return transfer;
        }
        let range = series
            .frames
            .iter()
            .filter_map(|frame| frame.dataset.field(key.0, &key.1))
            .map(|field| field_stats(field, display))
            .filter(|stats| stats.finite_count > 0)
            .map(|stats| [stats.min, stats.max])
            .reduce(|[lo, hi], [min, max]| [lo.min(min), hi.max(max)]);
        transfer.all_time_range = range;
        self.color_editor.all_time_cache = Some((Arc::downgrade(series), key, display, range));
        transfer
    }
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_color_controls(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let response = egui::ComboBox::from_id_salt("colormap_combo")
            .selected_text(if self.colormap.custom.is_some() {
                "Custom map"
            } else {
                self.colormap.preset.label()
            })
            .show_ui(ui, |ui| {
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
                        self.actions.rebuild_snapshot = true;
                    }
                }
            })
            .response;
        label_accesskit_node(ctx, response.id, "Color map");
        self.a11y.colormap_combo_node = describe_accesskit_node(ctx, response.id);
        ui.menu_button("Color settings", |ui| {
            let before = self.colormap.clone();
            egui::ComboBox::from_label("Color range")
                .selected_text(self.colormap.range_mode.label())
                .show_ui(ui, |ui| {
                    for mode in RangeMode::ALL {
                        if ui
                            .selectable_value(&mut self.colormap.range_mode, mode, mode.label())
                            .changed()
                            && mode == RangeMode::Custom
                            && let Some(snapshot) = self.render_snapshot
                        {
                            self.colormap.custom_range = snapshot.color_domain.range;
                        }
                    }
                });
            if self.colormap.range_mode == RangeMode::Custom {
                for (label, bound) in ["Minimum", "Maximum"]
                    .into_iter()
                    .zip(&mut self.colormap.custom_range)
                {
                    ui.horizontal(|ui| {
                        let label = ui.label(label);
                        ui.add(egui::DragValue::new(bound).speed(0.01))
                            .labelled_by(label.id);
                    });
                }
            }
            ui.checkbox(&mut self.colormap.reversed, "Reverse map");
            ui.checkbox(&mut self.colormap.log, "Log scale");
            ui.horizontal(|ui| {
                let label = ui.label("Steps (0 for continuous)");
                ui.add(egui::DragValue::new(&mut self.colormap.steps).range(0..=256))
                    .labelled_by(label.id);
            });
            for (label, color) in [
                ("Missing value", &mut self.colormap.missing),
                ("Below range", &mut self.colormap.below),
                ("Above range", &mut self.colormap.above),
            ] {
                ui.horizontal(|ui| {
                    let label = ui.label(label);
                    ui.color_edit_button_srgb(color).labelled_by(label.id);
                });
            }
            ui.collapsing("Color points", |ui| {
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
            self.actions.rebuild_snapshot |= before != *self.colormap;
        });
        if let Some(message) = self
            .render_snapshot
            .and_then(|snap| snap.color_domain.message)
            && self
                .render_snapshot
                .is_some_and(|snap| snap.field_stats.is_some())
        {
            ui.colored_label(super::chrome::panel_palette(ui).fault, message);
        }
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
