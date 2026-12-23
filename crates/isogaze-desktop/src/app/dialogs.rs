use super::chrome::ui_control;
use super::*;
use crate::design::{ControlKind, Metrics, display_shortcut, field_label};

impl DesktopApp {
    pub(super) fn show_modals(&mut self, ctx: &egui::Context) {
        let colors = if ctx.theme() == egui::Theme::Dark {
            crate::design::Theme::Dark.palette()
        } else {
            crate::design::Theme::Light.palette()
        };
        if self.open_modal_open {
            let mut open = self.open_modal_open;
            let mut submit_path: Option<PathBuf> = None;
            let mut remove_recent: Option<PathBuf> = None;
            let mut trigger_native = false;

            egui::Window::new("Open Dataset")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(520.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("Drop a supported dataset (.vtu, .pvd, .vtm, .foam, .vtkhdf, .e) onto the window, pick via OS dialog, or enter a path:");
                    ui.horizontal(|ui| {
                        let lbl = field_label(ui, "Path:", egui::vec2(52.0, Metrics::CONTROL));
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.open_path_input)
                                    .desired_width(320.0),
                            )
                            .labelled_by(lbl.id);
                        ctx.accesskit_node_builder(resp.id, |node| {
                            node.set_label("Dataset file path");
                        });
                        if self.open_modal_needs_focus {
                            resp.request_focus();
                            self.open_modal_needs_focus = false;
                        }
                        let enter_submit =
                            resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if (ui_control(ui, "Open", ControlKind::Primary, true).clicked() || enter_submit)
                            && !self.open_path_input.trim().is_empty()
                        {
                            submit_path = Some(PathBuf::from(self.open_path_input.trim()));
                        }
                        if ui.button("OS Picker...").clicked() {
                            trigger_native = true;
                        }
                    });

                    if !self.open_path_input.trim().is_empty() {
                        match classify_source_path(Path::new(self.open_path_input.trim())) {
                            Ok(kind) => {
                                ui.colored_label(
                                    colors.pass,
                                    format!("Detected: {}", kind.label()),
                                );
                            }
                            Err(err) => {
                                ui.colored_label(colors.fault, err);
                            }
                        }
                    }

                    if !self.bundled_fixtures.is_empty() {
                        ui.separator();
                        ui.strong("Workspace fixtures");
                        egui::ScrollArea::vertical().id_salt("open_workspace_fixtures").max_height(145.0).show(ui, |ui| {
                        for path in &self.bundled_fixtures {
                            if ui.add(egui::Button::new(path.display().to_string()).frame(false).wrap()).clicked() {
                                submit_path = Some(path.clone());
                            }
                        }
                        });
                    }

                    if !self.recent_sources.entries().is_empty() {
                        ui.separator();
                        ui.strong("Recent Sources");
                        for path in self.recent_sources.entries() {
                            ui.horizontal(|ui| {
                                let exists = !self.watching.is_missing(path);
                                if exists {
                                    if ui.add(egui::Button::new(path.display().to_string()).frame(false).wrap()).clicked() {
                                        submit_path = Some(path.clone());
                                    }
                                } else {
                                    ui.colored_label(
                                        colors.fault,
                                        format!("Missing: {}", path.display()),
                                    );
                                    if ui.button("Locate...").clicked() {
                                        trigger_native = true;
                                    }
                                    if ui.button("Remove").clicked() {
                                        remove_recent = Some(path.clone());
                                    }
                                }
                            });
                        }
                    }
                });

            let closed_via_x = !open;
            self.open_modal_open = open;
            if let Some(rem) = remove_recent {
                self.recent_sources.remove(&rem);
            }
            if trigger_native {
                self.trigger_native_open();
            }
            if let Some(path) = submit_path {
                self.open_modal_open = false;
                self.open_modal_needs_focus = false;
                self.restore_modal_focus(ctx);
                self.request_open(path);
            } else if closed_via_x {
                self.open_modal_needs_focus = false;
                self.restore_modal_focus(ctx);
            }
        }

        if self.palette_open {
            let mut open = self.palette_open;
            let mut chosen: Option<PaletteCommand> = None;

            let shortcut = display_shortcut(ctx, "Ctrl/Cmd+K");
            egui::Window::new(format!("Command Palette [{shortcut}]"))
                .id(egui::Id::unique("Command Palette [Ctrl+K]"))
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 90.0))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(440.0)
                .show(ctx, |ui| {
                    let lbl = field_label(ui, "Command:", egui::vec2(84.0, Metrics::CONTROL));
                    let edit = ui
                        .text_edit_singleline(&mut self.palette_query)
                        .labelled_by(lbl.id);
                    ctx.accesskit_node_builder(edit.id, |node| {
                        node.set_label("Command palette search");
                    });
                    if self.palette_needs_focus {
                        edit.request_focus();
                        self.palette_needs_focus = false;
                    }

                    let matches = filter_palette_commands(&self.palette_query);
                    let save_unavailable = self.save_unavailable_reason();
                    let disabled_reason = |command| {
                        (command == PaletteCommand::SaveProject)
                            .then_some(save_unavailable)
                            .flatten()
                    };
                    if ui.input(|i| i.key_pressed(egui::Key::Enter))
                        && let Some(first) = matches.first()
                        && disabled_reason(first.command).is_none()
                    {
                        chosen = Some(first.command);
                    }

                    ui.separator();
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .show(ui, |ui| {
                            for entry in matches {
                                ui.horizontal(|ui| {
                                    let reason = disabled_reason(entry.command);
                                    if ui_control(
                                        ui,
                                        entry.label,
                                        ControlKind::Quiet,
                                        reason.is_none(),
                                    )
                                    .on_disabled_hover_text(reason.unwrap_or_default())
                                    .clicked()
                                    {
                                        chosen = Some(entry.command);
                                    }
                                    if !entry.shortcut.is_empty() {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.monospace(display_shortcut(
                                                    ui.ctx(),
                                                    entry.shortcut,
                                                ));
                                            },
                                        );
                                    }
                                });
                            }
                        });
                });

            let closed_via_x = !open;
            self.palette_open = open;
            if let Some(cmd) = chosen {
                self.palette_open = false;
                self.palette_needs_focus = false;
                self.palette_query.clear();
                self.execute_palette_command(cmd, ctx);
                if !self.open_modal_open {
                    self.restore_modal_focus(ctx);
                }
            } else if closed_via_x {
                self.palette_needs_focus = false;
                self.palette_query.clear();
                self.restore_modal_focus(ctx);
            }
        }
    }
}
