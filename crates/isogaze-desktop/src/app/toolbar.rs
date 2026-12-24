use eframe::egui;

use super::chrome::{panel_palette, ui_control};
use super::wording;
use super::work_areas::{WorkArea, chart_split_open, toggle_chart_split};
use super::*;
use crate::design::{
    Control, ControlKind, ControlState, Icon, ViewportBackground, display_shortcut, icon_button,
    icon_label_button, menu_item, quiet_menu_button,
};

impl DesktopApp {
    pub(super) fn show_single_toolbar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let colors = panel_palette(ui);
        let avail_w = ui.available_width();
        let wide_field_controls = self
            .render_snapshot
            .as_ref()
            .map(|s| s.dataset.as_ref())
            .or(self.active_dataset.as_deref())
            .is_some_and(|ds| {
                self.active_field
                    .as_ref()
                    .and_then(|(a, n)| ds.field(*a, n))
                    .is_some_and(|f| f.components > 1)
            });
        let tight = avail_w < if wide_field_controls { 1420.0 } else { 1320.0 };
        let hide_secondary_filters = avail_w < 1140.0;

        egui::Panel::top("isogaze_top_bar")
            .frame(
                egui::Frame::new()
                    .fill(colors.chassis)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;

                    quiet_menu_button(ui, "File", |ui| {
                        ui.set_width(236.0);
                        let open = display_shortcut(&ctx, "Ctrl/Cmd+O");
                        if menu_item(ui, "Open…", &open, true, None).clicked() {
                            self.open_open_modal(&ctx);
                            ui.close();
                        }
                        if menu_item(ui, "Browse…", "", true, None).clicked() {
                            self.trigger_native_open();
                            ui.close();
                        }
                        ui.separator();
                        self.show_save_menu_item(ui);
                        for (label, enabled) in [
                            ("Reopen", self.hook_caps.project_save_reopen),
                            ("Export…", self.hook_caps.exact_export),
                        ] {
                            if menu_item(ui, label, "", enabled, None)
                                .on_disabled_hover_text("Unavailable for this workflow")
                                .clicked()
                            {
                                match label {
                                    "Reopen" => self.trigger_reopen_project(),
                                    _ => self.trigger_exact_export(),
                                }
                                ui.close();
                            }
                        }
                        ui.separator();
                        if menu_item(
                            ui,
                            "Save picture or video…",
                            "",
                            self.render_snapshot.is_some(),
                            None,
                        )
                        .clicked()
                        {
                            self.picture_export.is_open = true;
                            ui.close();
                        }
                        if menu_item(ui, "Macros…", "", true, None).clicked() {
                            self.toggle_macros();
                            ui.close();
                        }
                    });

                    let undo_tip = format!("Undo ({})", display_shortcut(&ctx, "Ctrl/Cmd+Z"));
                    if ui
                        .add_enabled_ui(self.can_undo(), |ui| {
                            icon_button(ui, Icon::Undo, &undo_tip, colors, false)
                        })
                        .inner
                        .clicked()
                    {
                        self.perform_undo();
                    }
                    if avail_w >= 1120.0 {
                        let redo_tip =
                            format!("Redo ({})", display_shortcut(&ctx, "Ctrl/Cmd+Shift+Z"));
                        if ui
                            .add_enabled_ui(self.outline.can_redo(), |ui| {
                                icon_button(ui, Icon::Redo, &redo_tip, colors, false)
                            })
                            .inner
                            .clicked()
                        {
                            self.perform_redo();
                        }
                    }

                    ui.separator();

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for area in WorkArea::ALL {
                            let state = if self.area_state.active == area {
                                ControlState::Selected
                            } else {
                                ControlState::Ready
                            };
                            if (Control {
                                label: area.label(),
                                state,
                            })
                            .show_kind(ui, colors, ControlKind::Segment)
                            .clicked()
                            {
                                self.area_state.active = area;
                            }
                        }
                    });

                    if self.area_state.active == WorkArea::Results {
                        self.show_results_toolbar_controls(ui, &ctx, tight, hide_secondary_filters);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;

                        let shortcut = display_shortcut(&ctx, "Ctrl/Cmd+K");
                        let cmd_label = if tight {
                            shortcut.to_string()
                        } else {
                            format!("Commands {shortcut}")
                        };
                        let cmd_resp = ui_control(ui, &cmd_label, ControlKind::Quiet, true)
                            .on_hover_text("Open command search");
                        label_accesskit_node(&ctx, cmd_resp.id, &format!("Commands ({shortcut})"));
                        if cmd_resp.clicked() {
                            self.toggle_command_palette(&ctx);
                        }

                        let panels = quiet_menu_button(ui, "Panels", |ui| {
                            for area in WorkArea::ALL {
                                if ui.button(format!("Area: {}", area.label())).clicked() {
                                    self.area_state.active = area;
                                    ui.close();
                                }
                            }
                            ui.separator();
                            for pane in DockPane::ALL {
                                if ui.button(pane.title()).clicked() {
                                    self.focus_dock_pane(pane);
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui
                                .button(format!("Layout: {} [D]", self.layout_preset.label()))
                                .clicked()
                            {
                                self.cycle_layout_preset();
                                ui.close();
                            }
                            if ui
                                .button(format!("Theme: {} [T]", self.theme.label()))
                                .clicked()
                            {
                                self.theme = self.theme.next();
                                ui.close();
                            }
                            if ui
                                .button(if self.tasks_drawer_open {
                                    "Hide Tasks [J]"
                                } else {
                                    "Show Tasks [J]"
                                })
                                .clicked()
                            {
                                self.tasks_drawer_open = !self.tasks_drawer_open;
                                ui.close();
                            }
                        });
                        self.a11y.dock_button_node =
                            describe_accesskit_node(&ctx, panels.response.id);
                        self.a11y.dock_button_id = Some(panels.response.id);

                        if self.area_state.active == WorkArea::Results {
                            let review_state = if self.area_state.right_drawer_open {
                                ControlState::Selected
                            } else {
                                ControlState::Ready
                            };
                            if (Control {
                                label: "Evidence",
                                state: review_state,
                            })
                            .show_kind(ui, colors, ControlKind::Segment)
                            .on_hover_text(
                                "Open verification, comparison and agent review on the right",
                            )
                            .clicked()
                            {
                                self.area_state.right_drawer_open =
                                    !self.area_state.right_drawer_open;
                            }

                            let charts_open = chart_split_open(&self.dock_state);
                            let chart_state = if charts_open {
                                ControlState::Selected
                            } else {
                                ControlState::Ready
                            };
                            if (Control {
                                label: "Charts",
                                state: chart_state,
                            })
                            .show_kind(ui, colors, ControlKind::Segment)
                            .on_hover_text("Show or hide charts split below the 3D view")
                            .clicked()
                            {
                                toggle_chart_split(&mut self.dock_state);
                            }
                        }
                    });
                });
            });
    }

    fn show_results_toolbar_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tight: bool,
        hide_secondary_filters: bool,
    ) {
        let colors = panel_palette(ui);
        let ready = self.active_dataset.is_some();
        let ready_state = if ready {
            ControlState::Ready
        } else {
            ControlState::Disabled
        };
        ui.separator();

        if icon_label_button(
            ui,
            Icon::Slice,
            "Slice",
            colors,
            ControlKind::Quiet,
            ready_state,
        )
        .on_hover_text("Cut through the middle of the model")
        .clicked()
        {
            self.add_default_filter("slice");
        }
        if !hide_secondary_filters
            && icon_label_button(
                ui,
                Icon::Clip,
                "Clip",
                colors,
                ControlKind::Quiet,
                ready_state,
            )
            .on_hover_text("Clip the model by a plane, box, or sphere")
            .clicked()
        {
            self.add_default_filter("clip");
        }

        let selected = self.outline.selected_node_ref();
        let rerun =
            selected.is_some_and(|node| matches!(node.operation, Operation::Streamlines { .. }));
        let can_trace = rerun || self.nearest_solid_velocity_input().is_some();

        if !hide_secondary_filters {
            let trace = if tight {
                ui.add_enabled_ui(can_trace, |ui| {
                    icon_button(ui, Icon::Streamlines, "Streamlines", colors, false)
                })
                .inner
            } else {
                icon_label_button(
                    ui,
                    Icon::Streamlines,
                    "Streamlines",
                    colors,
                    ControlKind::Quiet,
                    if can_trace {
                        ControlState::Ready
                    } else {
                        ControlState::Disabled
                    },
                )
            };
            if trace
                .on_hover_text("Trace flow streamlines from the inlet")
                .clicked()
            {
                if !rerun {
                    self.add_default_filter("streamlines");
                } else {
                    self.run_pipeline_with_options(
                        RenderQuality::Exact,
                        None,
                        Duration::ZERO,
                        "Run Streamlines".into(),
                    );
                }
            }
        }

        let bends = self
            .active_dataset
            .as_ref()
            .is_some_and(|mesh| super::filter_forms::displacement_field(mesh).is_some())
            && !self
                .outline
                .nodes()
                .iter()
                .any(|node| matches!(node.operation, Operation::Warp(_)));
        if bends
            && icon_label_button(
                ui,
                Icon::Warp,
                "Deformed",
                colors,
                ControlKind::Quiet,
                ControlState::Ready,
            )
            .on_hover_text("Show the deformed shape with the original outline")
            .clicked()
        {
            self.add_default_filter(super::filter_forms::DEFORMED_SHAPE);
        }

        quiet_menu_button(ui, "Filters", |ui| {
            ui.set_width(174.0);
            let mut group = None;
            for spec in FILTER_CATALOG {
                if group.is_some_and(|previous| previous != spec.group) {
                    ui.separator();
                }
                group = Some(spec.group);
                let enabled = if spec.id == "streamlines" {
                    can_trace
                } else {
                    ready
                };
                if menu_item(ui, spec.label, "", enabled, None)
                    .on_hover_text(spec.notes)
                    .clicked()
                {
                    self.add_default_filter(spec.id);
                    ui.close();
                }
            }
        });

        let shown = self
            .render_snapshot
            .as_ref()
            .map(|snapshot| Arc::clone(&snapshot.dataset))
            .or_else(|| self.active_dataset.clone());

        if let Some(ds) = shown.as_ref() {
            ui.separator();
            let current_label = self
                .active_field
                .as_ref()
                .map(|(_, n)| wording::field_display_name(n))
                .unwrap_or_else(|| "Field".to_owned());
            let mut chosen_field = None;
            let field_resp = egui::ComboBox::from_id_salt("viewport_field_combo")
                .width(if tight { 100.0 } else { 116.0 })
                .selected_text(current_label)
                .show_ui(ui, |ui| {
                    for f in ds.fields.iter() {
                        let label = wording::field_display_name(&f.name);
                        let is_selected = self
                            .active_field
                            .as_ref()
                            .is_some_and(|(a, n)| *a == f.association && n == &f.name);
                        if ui
                            .selectable_label(is_selected, label)
                            .on_hover_text(wording::field_tooltip(f))
                            .clicked()
                        {
                            chosen_field = Some((f.association, f.name.clone()));
                        }
                    }
                })
                .response;
            label_accesskit_node(ctx, field_resp.id, "Color field");
            self.a11y.field_combo_node = describe_accesskit_node(ctx, field_resp.id);
            if let Some(choice) = chosen_field {
                self.active_field = Some(choice);
                self.rebuild_render_snapshot();
            }

            let components = self
                .active_field
                .as_ref()
                .and_then(|(a, n)| ds.field(*a, n))
                .map_or(1, |f| f.components);
            let active_is_vector = matches!(components, 2 | 3);
            if active_is_vector {
                let mut changed = false;
                let short_comp = match self.vector_display {
                    VectorDisplay::Magnitude => "|v|",
                    VectorDisplay::X => "X",
                    VectorDisplay::Y => "Y",
                    VectorDisplay::Z => "Z",
                };
                let vec_resp = egui::ComboBox::from_id_salt("vector_display_combo")
                    .width(if tight { 46.0 } else { 56.0 })
                    .selected_text(short_comp)
                    .show_ui(ui, |ui| {
                        for mode in [
                            VectorDisplay::Magnitude,
                            VectorDisplay::X,
                            VectorDisplay::Y,
                            VectorDisplay::Z,
                        ]
                        .into_iter()
                        .filter(|mode| mode.fits(components))
                        {
                            if ui
                                .selectable_value(&mut self.vector_display, mode, mode.label())
                                .changed()
                            {
                                changed = true;
                            }
                        }
                    })
                    .response
                    .on_hover_text(format!("Vector component: {}", self.vector_display.label()));
                label_accesskit_node(ctx, vec_resp.id, "Vector component");
                if changed {
                    self.rebuild_render_snapshot();
                }
            }
        }

        let mut rep_changed = false;
        let rep_resp = egui::ComboBox::from_id_salt("rep_combo")
            .width(if tight { 96.0 } else { 112.0 })
            .selected_text(self.representation.label())
            .show_ui(ui, |ui| {
                for rep in [
                    RepresentationMode::Surface,
                    RepresentationMode::SurfaceWithEdges,
                    RepresentationMode::Wireframe,
                    RepresentationMode::Points,
                ] {
                    if ui
                        .selectable_value(&mut self.representation, rep, rep.label())
                        .changed()
                    {
                        rep_changed = true;
                    }
                }
            })
            .response;
        label_accesskit_node(ctx, rep_resp.id, "Representation");
        self.a11y.rep_combo_node = describe_accesskit_node(ctx, rep_resp.id);
        if rep_changed {
            self.render_dirty = true;
        }

        quiet_menu_button(ui, "View", |ui| {
            ui.set_width(244.0);
            if menu_item(ui, "Fit view", "R", true, None).clicked() {
                if let Some(snap) = &self.render_snapshot {
                    self.fit_camera_to_radius(snap.radius, true);
                    self.render_dirty = true;
                }
                ui.close();
            }
            for (label, yaw, pitch) in [
                ("Front (+X)", 0.0_f32, 0.0_f32),
                ("Side (+Y)", std::f32::consts::FRAC_PI_2, 0.0_f32),
                ("Top (+Z)", 0.0_f32, 1.44_f32),
                ("Isometric", 0.65_f32, 0.50_f32),
            ] {
                if menu_item(ui, label, "", true, None).clicked() {
                    self.camera.yaw = yaw;
                    self.camera.pitch = pitch;
                    self.render_dirty = true;
                    ui.close();
                }
            }
            ui.separator();
            if menu_item(
                ui,
                format!("Projection: {}", self.camera.mode.label()),
                "C",
                true,
                None,
            )
            .clicked()
            {
                self.camera.mode = match self.camera.mode {
                    CameraMode::Perspective => CameraMode::Orthographic,
                    CameraMode::Orthographic => CameraMode::Perspective,
                };
                self.render_dirty = true;
                ui.close();
            }
            if menu_item(ui, "Pick center", "P", true, None).clicked() {
                self.pick_viewport(ctx, [0.5, 0.5]);
                ui.close();
            }
            ui.separator();
            ui.weak("Background");
            for bg in ViewportBackground::ALL {
                let selected = self.viewport_background == bg;
                let resp = menu_item(ui, bg.label(), "", true, Some(selected));
                label_accesskit_node(ctx, resp.id, &format!("3D background: {}", bg.label()));
                if resp.clicked() {
                    self.viewport_background = bg;
                    bg.save();
                    self.render_dirty = true;
                }
            }
            ui.separator();
            let mut rebuild = false;
            for (label, shortcut, value) in [
                ("Velocity glyphs", "G", &mut self.show_velocity_glyphs),
                ("Cut open at slices", "", &mut self.cut_open),
                ("See contours inside", "", &mut self.contours_inside),
                ("See streamlines inside", "", &mut self.streamlines_inside),
            ] {
                if menu_item(ui, label, shortcut, true, Some(*value)).clicked() {
                    *value = !*value;
                    rebuild = true;
                }
            }
            if rebuild {
                self.rebuild_render_snapshot();
            }
            ui.separator();
            let quality_label = match self.committed_quality {
                RenderQuality::Exact => "Switch to preview quality",
                RenderQuality::Preview => "Switch to full quality",
            };
            if menu_item(ui, quality_label, "M", true, None).clicked() {
                self.execute_palette_command(PaletteCommand::ToggleQualityMode, ctx);
                ui.close();
            }
        });
    }
}
