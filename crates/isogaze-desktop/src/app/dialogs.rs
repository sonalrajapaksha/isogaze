use super::chrome::ui_control;
use super::*;
use crate::design::{
    ControlKind, Icon, Metrics, Palette, display_shortcut, emphasis_label, field_label, focus_ring,
    icon_button,
};
use crate::native_open::{file_display_parts, is_project_file, opened_age_label};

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
                .title_bar(false)
                .collapsible(false)
                .resizable(true)
                .default_width(500.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        emphasis_label(ui, "Open", Metrics::SECTION);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, Icon::Close, "Close", colors, false).clicked() {
                                open = false;
                            }
                        });
                    });
                    ui.separator();
                    ui.label(
                        egui::RichText::new(
                            "Open a project or simulation result (VTK, OpenFOAM, Exodus, VTKHDF, CalculiX, or JSON), or drop a file on the window.",
                        )
                        .small()
                        .color(colors.secondary),
                    );
                    ui.add_space(Metrics::UNIT);
                    ui.horizontal(|ui| {
                        let lbl = field_label(ui, "Path", egui::vec2(40.0, Metrics::CONTROL));
                        let resp = ui
                            .add(
                                egui::TextEdit::singleline(&mut self.open_path_input)
                                    .desired_width(292.0)
                                    .hint_text("Enter a file path…"),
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
                        if (ui_control(ui, "Open", ControlKind::Primary, true).clicked()
                            || enter_submit)
                            && !self.open_path_input.trim().is_empty()
                        {
                            submit_path = Some(PathBuf::from(self.open_path_input.trim()));
                        }
                        if ui_control(ui, "Browse...", ControlKind::Secondary, true).clicked() {
                            trigger_native = true;
                        }
                    });

                    if !self.open_path_input.trim().is_empty() {
                        match classify_source_path(Path::new(self.open_path_input.trim())) {
                            Ok(kind) => {
                                let role = if is_project_file(Path::new(self.open_path_input.trim()))
                                {
                                    "Project"
                                } else {
                                    kind.label()
                                };
                                ui.colored_label(colors.pass, role);
                            }
                            Err(err) => {
                                ui.colored_label(colors.fault, err);
                            }
                        }
                    }

                    let recent_entries = self.recent_sources.entries_with_times();
                    if !recent_entries.is_empty() {
                        ui.separator();
                        emphasis_label(ui, "Recent", Metrics::BODY);
                        ui.add_space(Metrics::UNIT);
                        egui::ScrollArea::vertical()
                            .id_salt("open_recent_sources")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for (path, opened_at_ms) in recent_entries {
                                    let exists = !self.watching.is_missing(path);
                                    if exists {
                                        let age = opened_age_label(opened_at_ms);
                                        if open_file_row(ui, path, Some(&age), colors).clicked() {
                                            submit_path = Some(path.clone());
                                        }
                                    } else {
                                        let (name, folder) = file_display_parts(path);
                                        ui.horizontal(|ui| {
                                            ui.colored_label(colors.fault, format!("{name} · Missing"))
                                                .on_hover_text(path.display().to_string());
                                            if !folder.is_empty() {
                                                ui.label(
                                                    egui::RichText::new(folder)
                                                        .small()
                                                        .color(colors.secondary),
                                                );
                                            }
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui_control(
                                                        ui,
                                                        "Remove",
                                                        ControlKind::Quiet,
                                                        true,
                                                    )
                                                    .clicked()
                                                    {
                                                        remove_recent = Some(path.clone());
                                                    }
                                                    if ui_control(
                                                        ui,
                                                        "Find file...",
                                                        ControlKind::Secondary,
                                                        true,
                                                    )
                                                    .clicked()
                                                    {
                                                        trigger_native = true;
                                                    }
                                                },
                                            );
                                        });
                                    }
                                }
                            });
                    }

                    if cfg!(debug_assertions) && !self.bundled_fixtures.is_empty() {
                        ui.separator();
                        egui::CollapsingHeader::new("Sample files (dev)")
                            .id_salt("open_dev_samples")
                            .show(ui, |ui| {
                                egui::ScrollArea::vertical()
                                    .id_salt("open_workspace_fixtures")
                                    .max_height(145.0)
                                    .show(ui, |ui| {
                                        for path in &self.bundled_fixtures {
                                            if open_file_row(ui, path, None, colors).clicked() {
                                                submit_path = Some(path.clone());
                                            }
                                        }
                                    });
                            });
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

fn open_file_row(
    ui: &mut egui::Ui,
    path: &Path,
    opened_age: Option<&str>,
    colors: Palette,
) -> egui::Response {
    let (name, folder) = file_display_parts(path);
    let role = if is_project_file(path) {
        "Project"
    } else {
        "Result"
    };
    let avail_w = ui.available_width().max(200.0);
    let height = if folder.is_empty() { 28.0 } else { 42.0 };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(avail_w, height), egui::Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            path.display().to_string(),
        )
    });
    if resp.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, Metrics::CORNER, colors.pressed);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, Metrics::CORNER, colors.hover);
    }
    let body_font = egui::TextStyle::Body.resolve(ui.style());
    let small_font = egui::TextStyle::Small.resolve(ui.style());
    let age_text = opened_age.filter(|s| !s.is_empty());
    let right_text = match age_text {
        Some(age) => format!("{role} · {age}"),
        None => role.to_owned(),
    };
    let right_galley =
        ui.painter()
            .layout_no_wrap(right_text, small_font.clone(), colors.secondary);
    let top_y = if folder.is_empty() {
        rect.center().y - 7.0
    } else {
        rect.top() + 5.0
    };
    let name_max_w = (rect.width() - right_galley.size().x - 24.0).max(60.0);
    let name_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 8.0, top_y),
        egui::vec2(name_max_w, 18.0),
    );
    ui.painter_at(name_rect).text(
        name_rect.min,
        egui::Align2::LEFT_TOP,
        &name,
        body_font,
        colors.ink,
    );
    ui.painter().galley(
        egui::pos2(rect.right() - 8.0 - right_galley.size().x, top_y + 2.0),
        right_galley,
        colors.secondary,
    );
    if !folder.is_empty() {
        let folder_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 8.0, top_y + 18.0),
            egui::vec2((rect.width() - 16.0).max(40.0), 16.0),
        );
        ui.painter_at(folder_rect).text(
            folder_rect.min,
            egui::Align2::LEFT_TOP,
            &folder,
            small_font,
            colors.secondary,
        );
    }
    focus_ring(ui, &resp, colors);
    resp.clone().on_hover_text(path.display().to_string());
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_file_row_exposes_a_named_button() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            open_file_row(
                ui,
                Path::new("/runs/baseline/channel.vtu"),
                None,
                crate::design::Theme::Light.palette(),
            );
        });
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        assert!(tree.nodes.iter().any(|(_, node)| {
            node.role() == egui::accesskit::Role::Button
                && node.label().is_some_and(|label| {
                    label.contains("channel.vtu") && label.contains("baseline")
                })
        }));
    }
}
