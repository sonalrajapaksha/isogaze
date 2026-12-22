use eframe::egui::{self, Frame, RichText, Stroke, StrokeKind, Ui, vec2};
use isogaze_desktop::design::{
    Control, ControlKind, ControlPhase, ControlState, Metrics, Notice, Palette, Theme, Verdict,
    section,
};

use super::{Screen, group, review, select_screen, workspace};

#[derive(Clone, Copy)]
struct Sample(&'static str, ControlPhase, ControlState);

const STATES: [Sample; 8] = [
    Sample("Rest", ControlPhase::Rest, ControlState::Ready),
    Sample("Hover", ControlPhase::Hover, ControlState::Ready),
    Sample("Pressed", ControlPhase::Pressed, ControlState::Ready),
    Sample("Focus", ControlPhase::Focus, ControlState::Ready),
    Sample("Selected", ControlPhase::Rest, ControlState::Selected),
    Sample("Disabled", ControlPhase::Rest, ControlState::Disabled),
    Sample("Loading", ControlPhase::Rest, ControlState::Loading),
    Sample("Error", ControlPhase::Rest, ControlState::Error),
];

pub fn gallery(ui: &mut Ui, p: Palette, theme: Theme, compact: bool) {
    section(
        ui,
        if theme == Theme::Light {
            "Component Gallery · Light"
        } else {
            "Component Gallery · Dark"
        },
    );
    if ui.link("Structure specimens").clicked() {
        select_screen(ui, Screen::GallerySurfaces);
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        for states in STATES.chunks(if compact { 4 } else { 8 }) {
            ui.columns(states.len(), |cols| {
                for (ui, &sample) in cols.iter_mut().zip(states) {
                    ui.push_id(sample.0, |ui| sample_column(ui, p, sample));
                }
            });
            ui.add_space(12.0);
        }
        if !compact {
            group(ui, "Continuous controls", |ui| {
                workspace::frame_fader(ui, p, &mut 24, ui.available_width().min(520.0), compact);
            });
        }
    });
}

fn sample_column(ui: &mut Ui, p: Palette, sample: Sample) {
    let Sample(name, phase, state) = sample;
    ui.strong(name);
    ui.separator();
    ui.spacing_mut().item_spacing.y = 2.0;
    let kind_labels = [
        (ControlKind::Primary, "Run"),
        (ControlKind::Quiet, "Refresh"),
        (ControlKind::Key, "Play"),
        (ControlKind::Tab, "Pipeline"),
        (ControlKind::Segment, "Exact"),
        (ControlKind::Tree, "Slice Plane"),
    ];
    for (kind, label) in kind_labels {
        Control { label, state }.show_phase(ui, p, kind, phase);
    }
    let enabled = !matches!(state, ControlState::Disabled | ControlState::Loading);
    let focus = phase == ControlPhase::Focus;
    let fg = if state == ControlState::Error {
        p.fault
    } else {
        p.edge
    };
    let widgets = &mut ui.visuals_mut().widgets;
    if state == ControlState::Error {
        widgets.inactive.bg_stroke = Stroke::new(1.0, fg);
    }
    if phase == ControlPhase::Hover {
        widgets.inactive.bg_fill = p.hover;
        widgets.inactive.weak_bg_fill = p.hover;
    }
    if phase == ControlPhase::Pressed {
        widgets.inactive.bg_fill = p.pressed;
        widgets.inactive.weak_bg_fill = p.pressed;
    }
    ui.add_space(3.0);
    let (check, edit) = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let check = ui.add_enabled(
                enabled,
                egui::Checkbox::new(&mut (state == ControlState::Selected), "Loop"),
            );
            let edit = ui.add_enabled(
                enabled,
                egui::TextEdit::singleline(&mut "0.420".to_owned())
                    .desired_width(68.0)
                    .font(egui::TextStyle::Monospace),
            );
            (check, edit)
        })
        .inner;
    ui.add_space(3.0);
    let combo = ui
        .add_enabled_ui(enabled, |ui| {
            egui::ComboBox::from_id_salt("field")
                .width(82.0)
                .selected_text("Pressure")
                .show_ui(ui, |ui| {
                    ui.label("Velocity");
                })
                .response
        })
        .inner;
    if focus {
        for response in [check, edit, combo] {
            ui.painter().rect_stroke(
                response.rect.expand2(vec2(3.0, 2.0)),
                Metrics::CORNER,
                Stroke::new(2.0, p.accent),
                StrokeKind::Inside,
            );
        }
    }
}

pub fn surfaces(ui: &mut Ui, p: Palette, compact: bool) {
    section(ui, "Component Gallery · Structures");
    if ui.link("Control states").clicked() {
        select_screen(ui, Screen::Gallery);
    }
    egui::ScrollArea::vertical().show(ui, |ui| {
        group(ui, "Evidence table", |ui| review::specimen_table(ui, p));
        ui.columns(2, |cols| {
            group(&mut cols[0], "Dock tabs and tree", |ui| {
                ui.horizontal(|ui| {
                    Control {
                        label: "Pipeline",
                        state: ControlState::Selected,
                    }
                    .show_kind(ui, p, ControlKind::Tab);
                    Control {
                        label: "Probe",
                        state: ControlState::Ready,
                    }
                    .show_kind(ui, p, ControlKind::Tab);
                });
                workspace::tree_row(ui, p, "frames.pvd", "Current", false, false);
                workspace::tree_row(ui, p, "Slice Plane", "Draft", true, true);
            });
            group(&mut cols[1], "Dialog and notification", |ui| {
                Frame::new()
                    .fill(p.chassis)
                    .inner_margin(12.0)
                    .stroke(Stroke::new(1.0, p.edge))
                    .show(ui, |ui| {
                        ui.strong("Run exact pipeline?");
                        ui.label("The current view stays available.");
                        ui.horizontal_wrapped(|ui| {
                            Control {
                                label: "Run Exact",
                                state: ControlState::Ready,
                            }
                            .show_kind(ui, p, ControlKind::Primary);
                            Control {
                                label: "Cancel",
                                state: ControlState::Ready,
                            }
                            .show(ui, p);
                        });
                    });
                ui.add_space(8.0);
                Frame::new()
                    .fill(p.selected)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new("Run complete · rev 012 · 6.24 s").monospace());
                    });
            });
        });
        group(ui, "Calibrated time control", |ui| {
            workspace::frame_fader(ui, p, &mut 24, ui.available_width().min(520.0), compact);
        });
        group(ui, "Empty, busy and result states", |ui| {
            for row in [
                [
                    Notice::Empty("Open a dataset"),
                    Notice::Loading("Reading report"),
                    Notice::Error("Could not read result"),
                ],
                [
                    Notice::Current(Verdict::Pass),
                    Notice::Current(Verdict::Fail),
                    Notice::Current(Verdict::Inconclusive),
                ],
                [
                    Notice::OutOfDate("Input changed"),
                    Notice::Unknown("Stage store unavailable"),
                    Notice::NoPipeline("Standalone report"),
                ],
            ] {
                ui.columns(3, |cols| {
                    for (ui, notice) in cols.iter_mut().zip(row) {
                        notice.show(ui, p);
                    }
                });
            }
        });
        if !compact {
            ui.add_space(8.0);
            ui.weak("Notifications summarize the outcome. Tasks retains the full event.");
        }
    });
}
