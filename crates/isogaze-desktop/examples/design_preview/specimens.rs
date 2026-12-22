use eframe::egui::{self, RichText, Ui, style::WidgetVisuals};
use isogaze_desktop::design::{
    Control, ControlState, Metrics, Notice, Palette, Theme, Verdict, focus_ring, measurement,
    section, time_index,
};

use super::{field, group};

#[derive(Clone, Copy)]
enum Sample {
    Rest,
    Hover,
    Pressed,
    Focus,
    Selected,
    Disabled,
    Loading,
    Error,
}

impl Sample {
    const ALL: [Self; 8] = [
        Self::Rest,
        Self::Hover,
        Self::Pressed,
        Self::Focus,
        Self::Selected,
        Self::Disabled,
        Self::Loading,
        Self::Error,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Rest => "Rest",
            Self::Hover => "Hover",
            Self::Pressed => "Pressed",
            Self::Focus => "Focus",
            Self::Selected => "Selected",
            Self::Disabled => "Disabled",
            Self::Loading => "Loading",
            Self::Error => "Error",
        }
    }

    fn control(self) -> ControlState {
        match self {
            Self::Selected => ControlState::Selected,
            Self::Disabled => ControlState::Disabled,
            Self::Loading => ControlState::Loading,
            Self::Error => ControlState::Error,
            _ => ControlState::Ready,
        }
    }

    fn apply(self, ui: &mut Ui, colors: Palette) {
        let visuals = &mut ui.visuals_mut().widgets;
        let current = visuals.inactive;
        let applied = match self {
            Self::Hover => visuals.hovered,
            Self::Pressed => visuals.active,
            Self::Focus => WidgetVisuals {
                bg_stroke: egui::Stroke::new(Metrics::FOCUS, colors.accent),
                ..current
            },
            Self::Selected => visuals.open,
            Self::Error => WidgetVisuals {
                bg_stroke: egui::Stroke::new(1.0, colors.fault),
                ..current
            },
            _ => current,
        };
        visuals.inactive = applied;
        visuals.noninteractive = applied;
    }
}

pub fn gallery(ui: &mut Ui, p: Palette, theme: Theme, compact: bool) {
    section(
        ui,
        if theme == Theme::Light {
            "Component Gallery · Light"
        } else {
            "Component Gallery · Dark"
        },
    );
    egui::ScrollArea::vertical().show(ui, |ui| {
        let count = if compact { 4 } else { 8 };
        for (group_index, states) in Sample::ALL.chunks(count).enumerate() {
            ui.push_id(group_index, |ui| {
                ui.columns(count, |columns| {
                    for (ui, sample) in columns.iter_mut().zip(states) {
                        ui.strong(sample.label());
                        ui.separator();
                        sample.apply(ui, p);
                        let response = Control {
                            label: "Run",
                            state: sample.control(),
                        }
                        .show(ui, p);
                        let tab = Control {
                            label: "Pipeline",
                            state: sample.control(),
                        }
                        .show(ui, p);
                        let mut checked = matches!(sample, Sample::Selected);
                        let enabled = !matches!(sample, Sample::Disabled | Sample::Loading);
                        let (checkbox, value) = ui
                            .horizontal(|ui| {
                                let checkbox = ui.add_enabled(
                                    enabled,
                                    egui::Checkbox::new(&mut checked, "Loop"),
                                );
                                let mut offset = "0.420".to_owned();
                                let value = ui.add_enabled(
                                    enabled,
                                    egui::TextEdit::singleline(&mut offset)
                                        .desired_width(62.0)
                                        .font(egui::TextStyle::Monospace),
                                );
                                (checkbox, value)
                            })
                            .inner;
                        let mut step = 23;
                        let slider = isogaze_desktop::design::time_slider(
                            ui,
                            p,
                            egui::Slider::new(&mut step, 0..=50).show_value(false),
                            enabled,
                        );
                        let combo = ui
                            .add_enabled_ui(enabled, |ui| {
                                egui::ComboBox::from_id_salt(("color", sample.label()))
                                    .width(74.0)
                                    .selected_text("Pressure")
                                    .show_ui(ui, |ui| {
                                        ui.label("Velocity");
                                    })
                                    .response
                            })
                            .inner;
                        if matches!(sample, Sample::Focus) {
                            response.request_focus();
                            for item in [tab, checkbox, value, slider, combo] {
                                ui.painter().rect_stroke(
                                    item.rect,
                                    Metrics::CORNER,
                                    egui::Stroke::new(Metrics::FOCUS, p.accent),
                                    egui::StrokeKind::Inside,
                                );
                                focus_ring(ui, &item, p);
                            }
                        }
                        if matches!(sample, Sample::Error) {
                            ui.label(RichText::new("Enter a valid value").color(p.fault));
                        }
                    }
                });
            });
            ui.add_space(Metrics::GAP);
        }
        group(ui, "Status and verdicts", |ui| {
            let notices = [
                Notice::Current(Verdict::Pass),
                Notice::Current(Verdict::Fail),
                Notice::Current(Verdict::Inconclusive),
                Notice::OutOfDate("Input changed"),
                Notice::Unknown("Stage store unavailable"),
                Notice::NoPipeline("Standalone report"),
                Notice::Loading("Reading verification report"),
                Notice::Empty("Open a dataset"),
                Notice::Error("Could not read result"),
            ];
            let count = 3;
            for row in notices.chunks(count) {
                ui.columns(count, |columns| {
                    for (ui, notice) in columns.iter_mut().zip(row) {
                        notice.show(ui, p);
                    }
                });
            }
        });
        group(ui, "Scientific readouts", |ui| {
            ui.horizontal_wrapped(|ui| {
                measurement(ui, "Pressure", "101824.204", "Pa");
                ui.separator();
                time_index(ui, p, 24, 51, "0.460", "s");
            });
            field(ui, "Physical time", "0.460", 116.0);
        });
    });
}
