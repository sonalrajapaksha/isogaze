use super::chrome::{panel_palette, ui_control};
use super::*;
use crate::design::{ControlKind, Metrics, emphasis_label};
use crate::notices::NoticeAction;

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
                for (index, notice) in notices.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    let (heading, message) = notice
                        .text
                        .strip_prefix('[')
                        .and_then(|text| text.split_once("] "))
                        .unwrap_or(("PROJECT NOTICE", &notice.text));
                    let shortened = if heading == "NOT SAVED" {
                        let full_path = clean(&notice.project.display().to_string());
                        message.strip_prefix(&full_path).map(|reason| {
                            format!(
                                "{}{reason}",
                                super::transport::short_project_path(&notice.project)
                            )
                        })
                    } else {
                        None
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            notice.tone.color_for(ui),
                            egui::RichText::new(heading).monospace().strong(),
                        );
                        let response = ui.label(shortened.as_deref().unwrap_or(message));
                        if shortened.is_some() {
                            ctx.accesskit_node_builder(response.id, |node| {
                                node.set_description(message);
                            });
                            response.on_hover_text(message);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for action in &notice.actions {
                            let kind = match action {
                                NoticeAction::StayOpen => ControlKind::Primary,
                                NoticeAction::CloseSaveProblem => ControlKind::Quiet,
                                _ => ControlKind::Secondary,
                            };
                            if ui_control(ui, action.label(), kind, true).clicked() {
                                chosen = Some((notice.project.clone(), *action));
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
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(tone.color_for(ui), clean(&message.text));
                        let dismiss = ui_control(ui, "Dismiss", ControlKind::Quiet, true);
                        ctx.accesskit_node_builder(dismiss.id, |node| {
                            node.set_label(format!("Dismiss message {}", index + 1));
                        });
                        if dismiss.clicked() {
                            dismissed = Some(index);
                        }
                    });
                }
            });
        if let Some((project, action)) = chosen {
            self.follow_notice(&project, action);
        }
        if let Some(index) = dismissed {
            self.messages.remove(index);
        }
    }

    pub(super) fn show_save_menu_item(&mut self, ui: &mut egui::Ui) {
        let shortcut = crate::design::display_shortcut(ui.ctx(), "Ctrl/Cmd+S");
        let reason = self.save_unavailable_reason();
        let response = ui_control(
            ui,
            &format!("Save ({shortcut})"),
            ControlKind::Quiet,
            reason.is_none(),
        );
        if response
            .on_disabled_hover_text(reason.unwrap_or_default())
            .clicked()
        {
            self.trigger_save_project();
            ui.close();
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
            let reason = self.save_unavailable_reason();
            if let Some(reason) = reason {
                ui.label(reason);
            }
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
                    let enabled = !matches!(option, UnsavedChoice::Save) || reason.is_none();
                    if ui_control(ui, label, kind, enabled).clicked() {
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
