use super::*;
use crate::design::{
    Control, ControlKind, ControlState, FontSet, Metrics, Palette, Theme, display_shortcut,
    emphasis_label,
};

pub(super) fn panel_palette(ui: &egui::Ui) -> Palette {
    Palette::for_ui(ui)
}

pub(super) fn ui_control(
    ui: &mut egui::Ui,
    label: &str,
    kind: ControlKind,
    enabled: bool,
) -> egui::Response {
    let colors = panel_palette(ui);
    Control {
        label,
        state: if enabled {
            ControlState::Ready
        } else {
            ControlState::Disabled
        },
    }
    .show_kind(ui, colors, kind)
}

impl DesktopApp {
    pub(super) fn apply_theme(&self, ctx: &egui::Context) {
        for (target, theme) in [
            (egui::Theme::Light, Theme::Light),
            (egui::Theme::Dark, Theme::Dark),
        ] {
            if ctx.style_of(target).visuals.panel_fill != theme.palette().panel {
                ctx.set_style_of(target, theme.style(&FontSet::default()));
            }
        }
        ctx.set_theme(match self.theme {
            ThemePreference::Light => egui::ThemePreference::Light,
            ThemePreference::Dark => egui::ThemePreference::Dark,
            ThemePreference::System => egui::ThemePreference::System,
        });
    }

    fn workstation_bay(&self) -> Option<egui_dock::NodePath> {
        if self.layout_preset != LayoutPreset::Workstation {
            return None;
        }
        let path = self.dock_state.find_tab(&DockPane::Pipeline)?.node_path();
        let root = egui_dock::NodePath::MAIN_ROOT;
        if path.surface == root.surface && path.node.parent() == Some(root.node) {
            let leaf = self.dock_state[path].get_leaf()?;
            if leaf.tabs.len() == 2 && leaf.tabs.contains(&DockPane::Catalog) {
                return Some(path);
            }
        }
        None
    }

    fn set_review_bay(&mut self, collapsed: bool) {
        if let Some(path) = self.workstation_bay() {
            self.dock_state[path].set_collapsed(collapsed);
            self.dock_state[path].set_tab_bar_hidden(collapsed);
            let root = &mut self.dock_state[egui_dock::NodePath::MAIN_ROOT];
            root.set_collapsed_leaf_count(i32::from(collapsed));
            if let egui_dock::Node::Horizontal(split) = root {
                if collapsed {
                    self.review_sidebar_fraction.get_or_insert(split.fraction);
                    split.fraction = 0.018;
                } else if let Some(width) = self.review_sidebar_fraction.take() {
                    split.fraction = width;
                }
            }
        }
    }

    pub(super) fn update_review_sidebar(&mut self) {
        let Some(path) = self.workstation_bay() else {
            self.review_sidebar_auto = false;
            self.review_sidebar_active = false;
            return;
        };
        let reviewing = self.dock_state.iter_all_nodes().any(|(node_path, node)| {
            node_path != path
                && node_path.surface == path.surface
                && node
                    .get_leaf()
                    .and_then(|leaf| leaf.tabs.get(leaf.active.0))
                    .is_some_and(|tab| {
                        matches!(
                            tab,
                            DockPane::PipelineStatus
                                | DockPane::VerificationReport
                                | DockPane::IterationComparison
                                | DockPane::AgentReview
                        )
                    })
        });
        if reviewing && self.review_sidebar_auto && !self.dock_state[path].is_collapsed() {
            self.set_review_bay(false);
            self.review_sidebar_auto = false;
        }
        if reviewing != self.review_sidebar_active {
            if reviewing
                && !self.dock_state[path].is_collapsed()
                && !self.dock_state[path].is_tab_bar_hidden()
            {
                self.set_review_bay(true);
                self.review_sidebar_auto = true;
            } else if !reviewing && self.review_sidebar_auto {
                self.set_review_bay(false);
                self.review_sidebar_auto = false;
            }
            self.review_sidebar_active = reviewing;
        }
    }

    pub(super) fn reveal_active_dock_tabs(
        &mut self,
        ui: &egui::Ui,
        tab_height: f32,
        close_all: bool,
    ) {
        let font = egui::TextStyle::Button.resolve(ui.style());
        for (path, node) in self.dock_state.iter_all_nodes_mut() {
            let Some(leaf) = node.get_leaf_mut().filter(|leaf| !leaf.collapsed) else {
                continue;
            };
            let Some(active) = leaf.tabs.get(leaf.active.0).copied() else {
                continue;
            };
            let bar_width = leaf.rect.width() - if close_all { 48.0 } else { 24.0 };
            if bar_width <= 0.0 {
                continue;
            }
            let id = ui.scope_id().with(("dock_tab_reveal", path));
            let current = (active, leaf.active.0, bar_width);
            let reveal = ui.data_mut(|data| {
                let changed = data.get_temp(id) != Some(current);
                data.insert_temp(id, current);
                changed
            });
            if !reveal {
                continue;
            }
            let mut left = 0.0;
            let mut right = 0.0;
            for (index, pane) in leaf.tabs.iter().enumerate().take(leaf.active.0 + 1) {
                let label_width = ui
                    .painter()
                    .layout_no_wrap(pane.title().to_owned(), font.clone(), egui::Color32::WHITE)
                    .size()
                    .x;
                right += label_width + 16.0 + 24.0_f32.min(tab_height);
                if index < leaf.active.0 {
                    left = right;
                }
            }
            let offset = -leaf.scroll;
            let next = if left < offset || right - left > bar_width {
                left
            } else {
                offset.max(right - bar_width)
            };
            if (offset - next).abs() > 0.5 {
                leaf.scroll = -next;
                ui.ctx().request_repaint();
            }
        }
    }

    pub(super) fn show_top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let colors = panel_palette(ui);
        egui::Panel::top("isogaze_top_bar")
            .frame(
                egui::Frame::new()
                    .fill(colors.chassis)
                    .inner_margin(egui::Margin::symmetric(12, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    emphasis_label(ui, "Isogaze", 20.0);
                    ui.separator();
                    let title = if self.project_name == "Isogaze Preview" {
                        self.active_review_project
                            .as_deref()
                            .or(self.source_path.as_deref())
                            .and_then(Path::file_name)
                            .map_or_else(|| "No project".into(), |name| name.to_string_lossy())
                    } else {
                        self.project_name.as_str().into()
                    };
                    ui.add_sized(
                        [108.0, Metrics::CONTROL],
                        egui::Label::new(title.as_ref()).truncate(),
                    )
                    .on_hover_text(title.as_ref());
                    ui.menu_button("File", |ui| {
                        let shortcut = display_shortcut(&ctx, "Ctrl/Cmd+O");
                        if ui.button(format!("Open… [{shortcut}]")).clicked() {
                            self.open_open_modal(&ctx);
                            ui.close();
                        }
                        if ui.button("Native Picker").clicked() {
                            self.trigger_native_open();
                            ui.close();
                        }
                        for (label, enabled) in [
                            ("Save", self.hook_caps.project_save_reopen),
                            ("Reopen", self.hook_caps.project_save_reopen),
                            ("Export", self.hook_caps.exact_export),
                        ] {
                            if ui_control(ui, label, ControlKind::Quiet, enabled)
                                .on_disabled_hover_text("Unavailable for this workflow")
                                .clicked()
                            {
                                match label {
                                    "Save" => self.trigger_save_project(),
                                    "Reopen" => self.trigger_reopen_project(),
                                    _ => self.trigger_exact_export(),
                                }
                                ui.close();
                            }
                        }
                    });
                    let panels = ui.menu_button("Panels", |ui| {
                        for pane in DockPane::ALL {
                            if ui.button(pane.title()).clicked() {
                                if self.dock_state.find_tab(&pane).is_none() {
                                    self.dock_state.push_to_focused_leaf(pane);
                                }
                                self.focus_dock_pane(pane);
                                if matches!(pane, DockPane::Pipeline | DockPane::Catalog) {
                                    self.set_review_bay(false);
                                    self.review_sidebar_auto = false;
                                }
                                ui.close();
                            }
                        }
                        ui.separator();
                        let dock_btn =
                            ui.button(format!("Layout: {} [D]", self.layout_preset.label()));
                        if dock_btn.clicked() {
                            self.cycle_layout_preset();
                        }
                        if ui
                            .button(format!("Theme: {} [T]", self.theme.label()))
                            .clicked()
                        {
                            self.theme = self.theme.next();
                        }
                    });
                    self.a11y.dock_button_node = describe_accesskit_node(&ctx, panels.response.id);
                    self.a11y.dock_button_id = Some(panels.response.id);
                    ui.menu_button("Edit", |ui| {
                        if ui_control(ui, "Redo", ControlKind::Quiet, self.outline.can_redo())
                            .clicked()
                        {
                            self.outline.redo();
                        }
                        ui.separator();
                        ui.strong("Add Filter");
                        for spec in FILTER_CATALOG {
                            if ui
                                .button(format!("{} ({})", spec.label, spec.cost_class))
                                .clicked()
                            {
                                self.add_default_filter(spec.id);
                                ui.close();
                            }
                        }
                    });
                    if ui_control(ui, "Undo", ControlKind::Key, self.outline.can_undo())
                        .on_hover_text(display_shortcut(&ctx, "Ctrl/Cmd+Z"))
                        .clicked()
                    {
                        self.outline.undo();
                    }
                    if ui_control(
                        ui,
                        "Save",
                        ControlKind::Key,
                        self.hook_caps.project_save_reopen,
                    )
                    .clicked()
                    {
                        self.trigger_save_project();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let shortcut = display_shortcut(&ctx, "Ctrl/Cmd+K");
                        if ui_control(
                            ui,
                            &format!("Commands {shortcut}"),
                            ControlKind::Quiet,
                            true,
                        )
                        .clicked()
                        {
                            self.toggle_command_palette(&ctx);
                        }
                        if self
                            .workstation_bay()
                            .is_some_and(|path| self.dock_state[path].is_collapsed())
                            && ui_control(ui, "Show pipeline", ControlKind::Quiet, true).clicked()
                        {
                            self.set_review_bay(false);
                            self.review_sidebar_auto = false;
                        }
                        ui.separator();
                        let toggle_label = if self.tasks_drawer_open {
                            "Close Tasks Drawer [J]"
                        } else {
                            "Open Tasks Drawer [J]"
                        };
                        let tasks = ui_control(ui, "Tasks [J]", ControlKind::Quiet, true);
                        label_accesskit_node(&ctx, tasks.id, toggle_label);
                        if tasks.clicked() {
                            self.tasks_drawer_open = !self.tasks_drawer_open;
                        }
                        if let Some((message, false)) = &self.status_banner
                            && ui.available_width() >= 120.0
                        {
                            ui.weak("Ready").on_hover_text(message);
                        }
                    });
                });
            });
    }
}
