use eframe::egui;
use isogaze_pipeline::{CapabilityStanding, ResultStanding, registry};

use crate::design::{CellKind, Column, Metrics, Palette, ReviewCell, emphasis_label, review_table};
use crate::review_text::{Tone, clean};

#[derive(Debug)]
pub struct CapabilityPanelState {
    capabilities: Vec<CapabilityStanding>,
    selected: usize,
}

impl Default for CapabilityPanelState {
    fn default() -> Self {
        Self {
            capabilities: registry(),
            selected: 0,
        }
    }
}

impl CapabilityPanelState {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        emphasis_label(ui, "Capabilities", Metrics::HEADING);
        ui.label("The level comes from stored test cases. Below level 2 a result is experimental.");
        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("capabilities_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let names: Vec<_> = self
                    .capabilities
                    .iter()
                    .map(|capability| format!("{}, {}", capability.title, capability.level_text))
                    .collect();
                let rows: Vec<_> = self
                    .capabilities
                    .iter()
                    .map(|capability| {
                        [
                            ReviewCell::text(&capability.title)
                                .detail(&capability.id)
                                .emphasis(),
                            ReviewCell::text(level_words(capability.level))
                                .detail(&capability.level_text)
                                .color(level_tone(capability.level).color_for(ui)),
                            ReviewCell::text(capability.engine.to_string())
                                .detail(&capability.engine.build),
                            ReviewCell::text(format!(
                                "{} passed, {} failed",
                                capability.passed_cases, capability.failed_cases
                            )),
                        ]
                    })
                    .collect();
                let columns = [
                    ("Capability", 2.0, CellKind::Label),
                    ("Level", 1.0, CellKind::Text),
                    ("Engine", 1.0, CellKind::Text),
                    ("Cases", 1.1, CellKind::Text),
                ]
                .map(|(label, fraction, kind)| Column {
                    label,
                    fraction,
                    kind,
                });
                if let Some(selected) =
                    review_table(ui, &columns, &rows, Some(&names), Some(self.selected))
                {
                    self.selected = selected;
                }
                if let Some(capability) = self.capabilities.get(self.selected) {
                    ui.separator();
                    draw_details(ui, capability);
                }
            });
    }
}

fn level_words(level: u8) -> String {
    match level {
        0 => "0 · Absent".into(),
        1 => "1 · Experimental".into(),
        level => format!("{level} · Verified"),
    }
}

fn level_tone(level: u8) -> Tone {
    match level {
        0 => Tone::Neutral,
        1 => Tone::Caution,
        _ => Tone::Good,
    }
}

fn draw_details(ui: &mut egui::Ui, capability: &CapabilityStanding) {
    emphasis_label(ui, &capability.title, Metrics::SECTION);
    ui.colored_label(
        level_tone(capability.level).color_for(ui),
        &capability.level_text,
    );
    for gap in &capability.gaps {
        ui.label(format!("Missing: {}", clean(gap)));
    }
    if !capability.quantities.is_empty() {
        ui.label(format!(
            "Proven quantities: {}",
            capability.quantities.join(", ")
        ));
    }
    if let Some(error) = capability.largest_error {
        ui.label(format!(
            "Largest error in the passing cases: {:.2}%",
            100. * error
        ));
    }
    for range in &capability.ranges {
        ui.add_space(Metrics::GAP);
        let setting: Vec<_> = range.setting.values().map(String::as_str).collect();
        ui.strong(format!("{} ({} cases)", setting.join(", "), range.cases));
        for gap in &range.gaps {
            ui.colored_label(Tone::Caution.color_for(ui), clean(gap));
        }
        for (name, bound) in &range.bounds {
            ui.horizontal(|ui| {
                ui.weak(name.replace('_', " "));
                ui.monospace(bound.to_string());
            });
        }
    }
}

pub(crate) fn draw_standing(ui: &mut egui::Ui, standing: &ResultStanding) {
    let palette = Palette::for_ui(ui);
    ui.colored_label(
        level_tone(standing.level).color_for(ui),
        &standing.level_text,
    );
    for reason in &standing.reasons {
        ui.label(
            egui::RichText::new(clean(reason))
                .small()
                .color(palette.secondary),
        );
    }
    if !standing.outputs.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for output in &standing.outputs {
                let text = format!("{}: {}", clean(&output.name), level_words(output.level));
                let detail = if output.reasons.is_empty() {
                    format!("{} · {}", clean(&output.kind), level_words(output.level))
                } else {
                    format!("{} · {}", clean(&output.kind), output.reasons.join("; "))
                };
                ui.colored_label(
                    level_tone(output.level).color_for(ui),
                    egui::RichText::new(text).small(),
                )
                .on_hover_text(detail);
            }
        });
    }
}
