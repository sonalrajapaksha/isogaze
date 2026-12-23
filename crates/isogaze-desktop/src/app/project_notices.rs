use super::chrome::{panel_palette, ui_control};
use super::*;
use crate::design::{ControlKind, Metrics, emphasis_label};

impl DesktopApp {
    pub(super) fn show_notices(&mut self, ui: &mut egui::Ui) {
        let notices = self.notices();
        if notices.is_empty() && self.messages.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        let mut chosen = None;
        let mut dismissed = None;
        let colors = panel_palette(ui);
        egui::Panel::top("isogaze_notices")
            .frame(
                egui::Frame::new()
                    .fill(colors.chassis)
                    .inner_margin(Metrics::PANEL_INSET),
            )
            .show(ui, |ui| {
                for notice in &notices {
                    ui.horizontal_wrapped(|ui| {
                        let message = notice
                            .text
                            .strip_prefix('[')
                            .and_then(|text| text.split_once("] "))
                            .map_or_else(
                                || notice.text.clone(),
                                |(title, text)| format!("{title} · {text}"),
                            );
                        ui.colored_label(notice.tone.color_for(ui), message);
                        for action in &notice.actions {
                            if ui_control(ui, action.label(), ControlKind::Secondary, true)
                                .clicked()
                            {
                                chosen = Some(*action);
                            }
                        }
                    });
                }
                for (index, message) in self.messages.iter().enumerate() {
                    let tone = if message.is_error {
                        Tone::Bad
                    } else {
                        Tone::Good
                    };
                    ui.colored_label(tone.color_for(ui), clean(&message.text));
                    let dismiss = ui_control(ui, "Dismiss", ControlKind::Quiet, true);
                    ctx.accesskit_node_builder(dismiss.id, |node| {
                        node.set_label(format!("Dismiss message {}", index + 1));
                    });
                    if dismiss.clicked() {
                        dismissed = Some(index);
                    }
                }
            });
        if let Some(action) = chosen {
            self.follow_notice(action);
        }
        if let Some(index) = dismissed {
            self.messages.remove(index);
        }
    }

    pub(super) fn show_unsaved_question(&mut self, ctx: &egui::Context) {
        let Some(leaving) = &self.session.question else {
            return;
        };
        let question = leaving.question();
        let mut choice = None;
        egui::Modal::new(egui::Id::unique("isogaze_unsaved_changes")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            emphasis_label(ui, "Unsaved changes", Metrics::HEADING);
            ui.label(question);
            ui.horizontal_wrapped(|ui| {
                for (label, option, kind) in [
                    ("Save changes", UnsavedChoice::Save, ControlKind::Primary),
                    (
                        "Discard changes",
                        UnsavedChoice::Discard,
                        ControlKind::Secondary,
                    ),
                    ("Cancel", UnsavedChoice::Cancel, ControlKind::Quiet),
                ] {
                    if ui_control(ui, label, kind, true).clicked() {
                        choice = Some(option);
                    }
                }
            });
        });
        if let Some(choice) = choice {
            self.answer(choice);
        }
    }
}
