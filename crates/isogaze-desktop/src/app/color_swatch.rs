use eframe::egui;

use super::chrome::panel_palette;
use super::*;
use crate::design::{Metrics, Palette};
use crate::render::{ColorDomain, ColorMap, ColorTransfer, RangeMode};

const SWATCH_SEGMENTS: usize = 20;

pub(crate) fn paint_colormap_bar(
    painter: &egui::Painter,
    rect: egui::Rect,
    transfer: &ColorTransfer,
    override_preset: Option<ColorMap>,
    palette: Palette,
) {
    let preview = match override_preset {
        Some(preset) => {
            let mut preview = ColorTransfer::from(preset);
            preview.reversed = transfer.reversed;
            preview.steps = transfer.steps;
            preview
        }
        None => transfer.clone(),
    };
    let domain = ColorDomain {
        range: [0.0, 1.0],
        log: false,
        ends_hold: false,
        message: None,
    };
    let seg_w = rect.width() / SWATCH_SEGMENTS as f32;
    for i in 0..SWATCH_SEGMENTS {
        let t = i as f64 / (SWATCH_SEGMENTS - 1) as f64;
        let [r, g, b] = preview.lookup(t, domain);
        let x0 = rect.left() + seg_w * i as f32;
        let seg = egui::Rect::from_min_max(
            egui::pos2(x0, rect.top()),
            egui::pos2((x0 + seg_w + 0.5).min(rect.right()), rect.bottom()),
        );
        painter.rect_filled(seg, 0.0, egui::Color32::from_rgb(r, g, b));
    }
    painter.rect_stroke(rect, 2.0, (1.0, palette.divider), egui::StrokeKind::Inside);
}

fn short_preset_name(preset: ColorMap) -> &'static str {
    match preset {
        ColorMap::Viridis => "Viridis",
        ColorMap::Cividis => "Cividis",
        ColorMap::Coolwarm => "Coolwarm",
        ColorMap::Plasma => "Plasma",
        ColorMap::Inferno => "Inferno",
        ColorMap::Magma => "Magma",
        ColorMap::Gray => "Gray",
        ColorMap::Ocean => "Ocean",
        ColorMap::Terrain => "Terrain",
        ColorMap::BlueOrange => "Blue–orange",
        ColorMap::PurpleGreen => "Purple–green",
        ColorMap::OkabeIto => "Okabe–Ito",
        ColorMap::Tableau => "Tableau",
    }
}

fn preset_row(
    ui: &mut egui::Ui,
    selected: bool,
    preset: ColorMap,
    transfer: &ColorTransfer,
    palette: Palette,
) -> egui::Response {
    let desired = egui::vec2(ui.available_width().max(176.0), 24.0);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    let bg = if selected {
        palette.selected
    } else if response.hovered() {
        palette.hover
    } else {
        egui::Color32::TRANSPARENT
    };
    if bg != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, 3.0, bg);
    }
    if selected {
        let bar = egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
        ui.painter().rect_filled(bar, 0.0, palette.accent);
    }
    let swatch = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 8.0, rect.center().y - 5.0),
        egui::vec2(56.0, 10.0),
    );
    paint_colormap_bar(ui.painter(), swatch, transfer, Some(preset), palette);
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.painter().text(
        egui::pos2(swatch.right() + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        short_preset_name(preset),
        font,
        palette.ink,
    );
    response.on_hover_text(preset.label())
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_properties_color_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = panel_palette(ui);
        let before = self.colormap.clone();

        let current_name = if self.colormap.custom.is_some() {
            "Custom"
        } else {
            short_preset_name(self.colormap.preset)
        };

        super::model_tree::form_row(ui, "Map", |ui, field_w| {
            let combo = egui::ComboBox::from_id_salt("colormap_combo")
                .width(field_w)
                .selected_text(current_name)
                .show_ui(ui, |ui| {
                    for preset in ColorMap::ALL {
                        let is_selected =
                            self.colormap.custom.is_none() && self.colormap.preset == preset;
                        if preset_row(ui, is_selected, preset, self.colormap, palette).clicked() {
                            self.colormap.preset = preset;
                            self.colormap.custom = None;
                            ui.close();
                        }
                    }
                })
                .response;
            label_accesskit_node(ctx, combo.id, "Color map");
            self.a11y.colormap_combo_node = describe_accesskit_node(ctx, combo.id);
        });

        let bar_w = ui.available_width().max(80.0);
        let (bar_rect, _) = ui.allocate_exact_size(egui::vec2(bar_w, 10.0), egui::Sense::hover());
        paint_colormap_bar(ui.painter(), bar_rect, self.colormap, None, palette);

        ui.add_space(Metrics::UNIT);
        super::model_tree::form_row(ui, "Range", |ui, field_w| {
            let mut mode = self.colormap.range_mode;
            let range_combo = egui::ComboBox::from_id_salt("color_range_mode_combo")
                .width(field_w)
                .selected_text(mode.label())
                .show_ui(ui, |ui| {
                    for candidate in RangeMode::ALL {
                        ui.selectable_value(&mut mode, candidate, candidate.label());
                    }
                })
                .response;
            label_accesskit_node(ctx, range_combo.id, "Color range");
            if mode != self.colormap.range_mode {
                self.colormap.range_mode = mode;
                if mode == RangeMode::Custom
                    && let Some(snapshot) = self.render_snapshot
                {
                    self.colormap.custom_range = snapshot.color_domain.range;
                    self.color_editor
                        .set_range_inputs(snapshot.color_domain.range);
                }
            }
        });

        if self.colormap.range_mode == RangeMode::Custom {
            self.color_editor.ui_custom_range_inputs(ui, self.colormap);
        }

        ui.scope(|ui| {
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, palette.edge);
            ui.horizontal_wrapped(|ui| {
                ui.checkbox(&mut self.colormap.reversed, "Reverse");
                ui.checkbox(&mut self.colormap.log, "Log scale");
            });
        });

        super::model_tree::form_row(ui, "Steps", |ui, field_w| {
            super::model_tree::editable_number_scope(ui, |ui| {
                let steps_resp = ui
                    .add_sized(
                        [field_w, Metrics::CONTROL],
                        egui::DragValue::new(&mut self.colormap.steps)
                            .range(0..=256)
                            .custom_formatter(|v, _| {
                                if v == 0.0 {
                                    "Continuous".to_owned()
                                } else {
                                    format!("{}", v as u16)
                                }
                            }),
                    )
                    .on_hover_text("0 uses a continuous color scale");
                label_accesskit_node(ctx, steps_resp.id, "Color steps");
            });
        });

        if self.color_editor.all_time_pending() {
            ui.weak("Calculating all-time range…");
            ctx.request_repaint_after(Duration::from_millis(50));
        } else if let Some(message) = self
            .render_snapshot
            .and_then(|snap| snap.color_domain.message)
            && self
                .render_snapshot
                .is_some_and(|snap| snap.field_stats.is_some())
        {
            ui.colored_label(palette.fault, message);
        }

        ui.collapsing("More color options", |ui| {
            self.color_editor.ui_advanced_options(ui, self.colormap);
        });

        self.actions.rebuild_snapshot |= before != *self.colormap;
    }
}
