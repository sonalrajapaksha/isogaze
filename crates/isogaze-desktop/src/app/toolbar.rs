use eframe::egui;

use super::chrome::{panel_palette, ui_control};
use super::wording;
use super::work_areas::{WorkArea, chart_split_open, toggle_chart_split};
use super::*;
use crate::design::{
    Control, ControlKind, ControlState, Icon, Metrics, ViewportBackground, display_shortcut,
    icon_button, icon_label_button, menu_item, quiet_menu_button,
};

const MIN_FIELD_BOX_W: f32 = 104.0;
const MAX_FIELD_BOX_W: f32 = 168.0;
const MIN_REP_BOX_W: f32 = 92.0;
const MAX_REP_BOX_W: f32 = 144.0;
const TOOLBAR_ITEM_SPACING: f32 = 6.0;
const TOOLBAR_RIGHT_SPACING: f32 = 4.0;
const TOOLBAR_GROUP_GAP: f32 = 8.0;

struct ToolbarBoxLayout {
    field_max_w: f32,
    rep_max_w: f32,
    panels_in_menu: bool,
}

fn measure_button_width(ui: &egui::Ui, label: &str, min_w: f32) -> f32 {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    let text_w = ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(label.to_owned(), font_id, egui::Color32::WHITE)
            .size()
            .x
    });
    (text_w + ui.spacing().button_padding.x * 2.0 + 2.0).max(min_w)
}

fn elide_text_to_width(ui: &egui::Ui, text: &str, max_text_w: f32) -> String {
    let font_id = egui::TextStyle::Button.resolve(ui.style());
    ui.fonts_mut(|fonts| {
        let mut width_of = |s: &str| {
            fonts
                .layout_no_wrap(s.to_owned(), font_id.clone(), egui::Color32::WHITE)
                .size()
                .x
        };
        if width_of(text) <= max_text_w {
            return text.to_owned();
        }
        if width_of("…") >= max_text_w {
            return "…".to_owned();
        }
        let boundaries: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
        let mut lo = 0usize;
        let mut hi = boundaries.len();
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let end = if mid == boundaries.len() {
                text.len()
            } else {
                boundaries[mid]
            };
            let candidate = format!("{}…", text[..end].trim_end());
            if width_of(&candidate) <= max_text_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        if lo == 0 {
            return "…".to_owned();
        }
        let end = if lo == boundaries.len() {
            text.len()
        } else {
            boundaries[lo]
        };
        format!("{}…", text[..end].trim_end())
    })
}

fn compute_toolbar_box_layout(
    remaining_w: f32,
    has_field: bool,
    vec_combo_w: f32,
    view_w: f32,
    right_base_w: f32,
    right_panels_w: f32,
) -> ToolbarBoxLayout {
    let fixed_left = view_w
        + TOOLBAR_ITEM_SPACING
        + if has_field {
            TOOLBAR_ITEM_SPACING
                + if vec_combo_w > 0.0 {
                    vec_combo_w + TOOLBAR_ITEM_SPACING
                } else {
                    0.0
                }
        } else {
            0.0
        };
    let free_with_panels = remaining_w - fixed_left - right_base_w - right_panels_w;
    let free_without_panels = remaining_w - fixed_left - right_base_w;
    let min_needed = if has_field {
        MIN_FIELD_BOX_W + MIN_REP_BOX_W
    } else {
        MIN_REP_BOX_W
    };
    let panels_in_menu = free_with_panels < min_needed;
    let budget = if panels_in_menu {
        free_without_panels
    } else {
        free_with_panels
    }
    .max(0.0);

    if !has_field {
        return ToolbarBoxLayout {
            field_max_w: 0.0,
            rep_max_w: budget.min(MAX_REP_BOX_W).floor(),
            panels_in_menu,
        };
    }

    let (field_max_w, rep_max_w) = if budget >= MAX_FIELD_BOX_W + MAX_REP_BOX_W {
        (MAX_FIELD_BOX_W, MAX_REP_BOX_W)
    } else if budget >= MIN_FIELD_BOX_W + MIN_REP_BOX_W {
        let rep = (budget * 0.44).clamp(MIN_REP_BOX_W, MAX_REP_BOX_W).floor();
        let field = (budget - rep)
            .clamp(MIN_FIELD_BOX_W, MAX_FIELD_BOX_W)
            .floor();
        let rep = (budget - field).clamp(MIN_REP_BOX_W, MAX_REP_BOX_W).floor();
        (field, rep)
    } else {
        let field = (budget * 0.54).floor().clamp(0.0, budget);
        let rep = (budget - field).floor().max(0.0);
        (field, rep)
    };

    ToolbarBoxLayout {
        field_max_w,
        rep_max_w,
        panels_in_menu,
    }
}

fn record_rect(rects: &mut Option<&mut Vec<(String, egui::Rect)>>, name: &str, rect: egui::Rect) {
    if let Some(list) = rects.as_deref_mut() {
        list.push((name.to_owned(), rect));
    }
}

impl DesktopApp {
    pub(super) fn show_single_toolbar(&mut self, ui: &mut egui::Ui) {
        self.show_single_toolbar_inner(ui, None);
    }

    fn show_single_toolbar_inner(
        &mut self,
        ui: &mut egui::Ui,
        mut rects: Option<&mut Vec<(String, egui::Rect)>>,
    ) {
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
        let tight = avail_w < if wide_field_controls { 1420.0 } else { 1220.0 };
        let icon_only_filters = avail_w < if wide_field_controls { 1240.0 } else { 1140.0 };

        egui::Panel::top("isogaze_top_bar")
            .frame(
                egui::Frame::new()
                    .fill(colors.chassis)
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = TOOLBAR_ITEM_SPACING;

                    let shortcut = display_shortcut(&ctx, "Ctrl/Cmd+K");
                    let cmd_label = if tight {
                        shortcut.to_string()
                    } else {
                        format!("Commands {shortcut}")
                    };
                    let right_base_w = measure_button_width(ui, &cmd_label, Metrics::CONTROL)
                        + measure_button_width(ui, "Panels  ▾", 0.0)
                        + TOOLBAR_RIGHT_SPACING
                        + TOOLBAR_GROUP_GAP;
                    let right_panels_w = measure_button_width(ui, "Evidence", Metrics::CONTROL)
                        + measure_button_width(ui, "Charts", Metrics::CONTROL)
                        + TOOLBAR_RIGHT_SPACING * 2.0;

                    let file_menu = quiet_menu_button(ui, "File", |ui| {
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
                    record_rect(&mut rects, "File", file_menu.response.rect);

                    let undo_tip = format!("Undo ({})", display_shortcut(&ctx, "Ctrl/Cmd+Z"));
                    let undo_resp = ui
                        .add_enabled_ui(self.can_undo(), |ui| {
                            icon_button(ui, Icon::Undo, &undo_tip, colors, false)
                        })
                        .inner;
                    record_rect(&mut rects, "Undo", undo_resp.rect);
                    if undo_resp.clicked() {
                        self.perform_undo();
                    }
                    let redo_tip = format!("Redo ({})", display_shortcut(&ctx, "Ctrl/Cmd+Shift+Z"));
                    let redo_resp = ui
                        .add_enabled_ui(self.outline.can_redo(), |ui| {
                            icon_button(ui, Icon::Redo, &redo_tip, colors, false)
                        })
                        .inner;
                    record_rect(&mut rects, "Redo", redo_resp.rect);
                    if redo_resp.clicked() {
                        self.perform_redo();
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
                            let resp = (Control {
                                label: area.label(),
                                state,
                            })
                            .show_kind(
                                ui,
                                colors,
                                ControlKind::Segment,
                            );
                            record_rect(&mut rects, area.label(), resp.rect);
                            if resp.clicked() {
                                self.area_state.active = area;
                            }
                        }
                    });

                    let panels_in_menu = if self.area_state.active == WorkArea::Results {
                        self.show_results_toolbar_controls(
                            ui,
                            &ctx,
                            tight,
                            icon_only_filters,
                            right_base_w,
                            right_panels_w,
                            &mut rects,
                        )
                    } else {
                        false
                    };

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = TOOLBAR_RIGHT_SPACING;

                        let cmd_resp = ui_control(ui, &cmd_label, ControlKind::Quiet, true)
                            .on_hover_text("Open command search");
                        record_rect(&mut rects, "Commands", cmd_resp.rect);
                        label_accesskit_node(&ctx, cmd_resp.id, &format!("Commands ({shortcut})"));
                        if cmd_resp.clicked() {
                            self.toggle_command_palette(&ctx);
                        }

                        let panels = quiet_menu_button(ui, "Panels", |ui| {
                            if panels_in_menu && self.area_state.active == WorkArea::Results {
                                let charts_open = chart_split_open(&self.dock_state);
                                if menu_item(ui, "Charts", "", true, Some(charts_open))
                                    .on_hover_text("Show or hide charts split below the 3D view")
                                    .clicked()
                                {
                                    toggle_chart_split(&mut self.dock_state);
                                    ui.close();
                                }
                                if menu_item(
                                    ui,
                                    "Evidence",
                                    "",
                                    true,
                                    Some(self.area_state.right_drawer_open),
                                )
                                .on_hover_text(
                                    "Open verification, comparison and agent review on the right",
                                )
                                .clicked()
                                {
                                    self.area_state.right_drawer_open =
                                        !self.area_state.right_drawer_open;
                                    ui.close();
                                }
                                ui.separator();
                            }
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
                        record_rect(&mut rects, "Panels", panels.response.rect);
                        self.a11y.dock_button_node =
                            describe_accesskit_node(&ctx, panels.response.id);
                        self.a11y.dock_button_id = Some(panels.response.id);

                        if self.area_state.active == WorkArea::Results && !panels_in_menu {
                            let review_state = if self.area_state.right_drawer_open {
                                ControlState::Selected
                            } else {
                                ControlState::Ready
                            };
                            let evidence_resp = (Control {
                                label: "Evidence",
                                state: review_state,
                            })
                            .show_kind(ui, colors, ControlKind::Segment)
                            .on_hover_text(
                                "Open verification, comparison and agent review on the right",
                            );
                            record_rect(&mut rects, "Evidence", evidence_resp.rect);
                            if evidence_resp.clicked() {
                                self.area_state.right_drawer_open =
                                    !self.area_state.right_drawer_open;
                            }

                            let charts_open = chart_split_open(&self.dock_state);
                            let chart_state = if charts_open {
                                ControlState::Selected
                            } else {
                                ControlState::Ready
                            };
                            let charts_resp = (Control {
                                label: "Charts",
                                state: chart_state,
                            })
                            .show_kind(ui, colors, ControlKind::Segment)
                            .on_hover_text("Show or hide charts split below the 3D view");
                            record_rect(&mut rects, "Charts", charts_resp.rect);
                            if charts_resp.clicked() {
                                toggle_chart_split(&mut self.dock_state);
                            }
                        }
                    });
                });
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn show_results_toolbar_controls(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        tight: bool,
        icon_only_filters: bool,
        right_base_w: f32,
        right_panels_w: f32,
        rects: &mut Option<&mut Vec<(String, egui::Rect)>>,
    ) -> bool {
        let colors = panel_palette(ui);
        let ready = self.active_dataset.is_some();
        let ready_state = if ready {
            ControlState::Ready
        } else {
            ControlState::Disabled
        };
        ui.separator();

        let filter_btn = |ui: &mut egui::Ui, icon: Icon, label: &str, tip: &str, enabled: bool| {
            if icon_only_filters {
                ui.add_enabled_ui(enabled, |ui| icon_button(ui, icon, tip, colors, false))
                    .inner
            } else {
                let state = if enabled {
                    ControlState::Ready
                } else {
                    ControlState::Disabled
                };
                icon_label_button(ui, icon, label, colors, ControlKind::Quiet, state)
                    .on_hover_text(tip)
            }
        };

        let slice_resp = filter_btn(
            ui,
            Icon::Slice,
            "Slice",
            "Slice — Cut through the middle of the model",
            ready,
        );
        record_rect(rects, "Slice", slice_resp.rect);
        if slice_resp.clicked() {
            self.add_default_filter("slice");
        }
        let clip_resp = filter_btn(
            ui,
            Icon::Clip,
            "Clip",
            "Clip — Clip the model by a plane, box, or sphere",
            ready,
        );
        record_rect(rects, "Clip", clip_resp.rect);
        if clip_resp.clicked() {
            self.add_default_filter("clip");
        }

        let selected = self.outline.selected_node_ref();
        let rerun =
            selected.is_some_and(|node| matches!(node.operation, Operation::Streamlines { .. }));
        let can_trace = rerun || self.nearest_solid_velocity_input().is_some();

        let stream_resp = filter_btn(
            ui,
            Icon::Streamlines,
            "Streamlines",
            "Streamlines — Trace flow streamlines from the inlet",
            can_trace,
        );
        record_rect(rects, "Streamlines", stream_resp.rect);
        if stream_resp.clicked() {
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
        let _ = ready_state;

        let bends = self
            .active_dataset
            .as_ref()
            .is_some_and(|mesh| super::filter_forms::displacement_field(mesh).is_some())
            && !self
                .outline
                .nodes()
                .iter()
                .any(|node| matches!(node.operation, Operation::Warp(_)));
        if bends {
            let deformed_resp = filter_btn(
                ui,
                Icon::Warp,
                "Deformed",
                "Deformed — Show the deformed shape with the original outline",
                true,
            );
            record_rect(rects, "Deformed", deformed_resp.rect);
            if deformed_resp.clicked() {
                self.add_default_filter(super::filter_forms::DEFORMED_SHAPE);
            }
        }

        let filters_menu = quiet_menu_button(ui, "Filters", |ui| {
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
        record_rect(rects, "Filters", filters_menu.response.rect);

        let shown = self
            .render_snapshot
            .as_ref()
            .map(|snapshot| Arc::clone(&snapshot.dataset))
            .or_else(|| self.active_dataset.clone());

        let components = shown
            .as_ref()
            .and_then(|ds| {
                self.active_field
                    .as_ref()
                    .and_then(|(a, n)| ds.field(*a, n))
            })
            .map_or(1, |f| f.components);
        let active_is_vector = shown.is_some() && matches!(components, 2 | 3);

        if shown.is_some() {
            ui.separator();
        }

        let combo_chrome_w = ui.spacing().button_padding.x * 2.0
            + ui.spacing().item_spacing.x
            + ui.spacing().icon_width
            + 8.0;
        let vec_w = if active_is_vector {
            (if tight { 46.0_f32 } else { 56.0_f32 })
                .max(measure_button_width(ui, "|v|", 0.0) + ui.spacing().icon_width + 6.0)
        } else {
            0.0
        };
        let view_w = measure_button_width(ui, "View  ▾", 0.0);
        let layout = compute_toolbar_box_layout(
            ui.available_width(),
            shown.is_some(),
            vec_w,
            view_w,
            right_base_w,
            right_panels_w,
        );

        if let Some(ds) = shown.as_ref() {
            let current_label = self
                .active_field
                .as_ref()
                .map(|(a, n)| wording::field_display_label(ds, *a, n))
                .unwrap_or_else(|| "Field".to_owned());
            let shown_field = elide_text_to_width(
                ui,
                &current_label,
                (layout.field_max_w - combo_chrome_w).max(8.0),
            );
            let mut chosen_field = None;
            let field_resp = egui::ComboBox::from_id_salt("viewport_field_combo")
                .width(layout.field_max_w)
                .truncate()
                .selected_text(shown_field)
                .show_ui(ui, |ui| {
                    for f in ds.fields.iter() {
                        let label = wording::field_display_label(ds, f.association, &f.name);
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
                .response
                .on_hover_text(&current_label);
            record_rect(rects, "Field", field_resp.rect);
            label_accesskit_node(ctx, field_resp.id, &format!("Color field: {current_label}"));
            self.a11y.field_combo_node = describe_accesskit_node(ctx, field_resp.id);
            if let Some(choice) = chosen_field {
                self.active_field = Some(choice);
                self.rebuild_render_snapshot();
            }

            if active_is_vector {
                let mut changed = false;
                let short_comp = match self.vector_display {
                    VectorDisplay::Magnitude => "|v|",
                    VectorDisplay::X => "X",
                    VectorDisplay::Y => "Y",
                    VectorDisplay::Z => "Z",
                };
                let vec_resp = egui::ComboBox::from_id_salt("vector_display_combo")
                    .width(vec_w)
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
                record_rect(rects, "Vector", vec_resp.rect);
                label_accesskit_node(ctx, vec_resp.id, "Vector component");
                if changed {
                    self.rebuild_render_snapshot();
                }
            }
        }

        let mut rep_changed = false;
        let rep_label = self.representation.label();
        let shown_rep =
            elide_text_to_width(ui, rep_label, (layout.rep_max_w - combo_chrome_w).max(8.0));
        let rep_resp = egui::ComboBox::from_id_salt("rep_combo")
            .width(layout.rep_max_w)
            .truncate()
            .selected_text(shown_rep)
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
            .response
            .on_hover_text(rep_label);
        record_rect(rects, "Representation", rep_resp.rect);
        label_accesskit_node(ctx, rep_resp.id, &format!("Representation: {rep_label}"));
        self.a11y.rep_combo_node = describe_accesskit_node(ctx, rep_resp.id);
        if rep_changed {
            self.render_dirty = true;
        }

        let view_menu = quiet_menu_button(ui, "View", |ui| {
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
        record_rect(rects, "View", view_menu.response.rect);

        layout.panels_in_menu
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{Association, CellBlock, Dataset, Field, NumericBuffer};

    fn long_vector_dataset() -> Arc<Dataset> {
        Arc::new(Dataset {
            schema_version: 1,
            source_generation: 1,
            points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
            cells: CellBlock {
                types: vec![5].into(),
                offsets: vec![3].into(),
                connectivity: vec![0, 1, 2].into(),
            },
            fields: vec![
                Field {
                    name: "velocity_m_s".into(),
                    association: Association::Point,
                    components: 3,
                    values: NumericBuffer::F64(
                        vec![1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0].into(),
                    ),
                },
                Field {
                    name: "velocity_m_s".into(),
                    association: Association::Cell,
                    components: 3,
                    values: NumericBuffer::F64(vec![1.0, 0.0, 0.0].into()),
                },
            ]
            .into(),
        })
    }

    #[test]
    fn toolbar_controls_do_not_overlap_and_stay_inside_window() {
        let ds = long_vector_dataset();
        for width in [1024.0_f32, 1100.0, 1280.0] {
            let mut app = DesktopApp::new_internal(
                DesktopConfig::default(),
                Box::new(crate::CoreWorkflowHooks::default()),
                false,
                "test".into(),
                false,
            );
            app.area_state.active = WorkArea::Results;
            app.active_dataset = Some(Arc::clone(&ds));
            app.active_field = Some((Association::Point, "velocity_m_s".into()));
            app.representation = RepresentationMode::SurfaceWithEdges;

            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            let screen = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(width, 720.0));
            let mut rects = Vec::new();
            for _ in 0..2 {
                rects.clear();
                let raw = egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    app.show_single_toolbar_inner(ui, Some(&mut rects));
                });
                out.textures_delta.clear();
            }

            assert!(
                rects.iter().any(|(name, _)| name == "Field"),
                "width={width} missing Field control"
            );
            assert!(
                rects.iter().any(|(name, _)| name == "Vector"),
                "width={width} missing Vector control"
            );
            assert!(
                rects.iter().any(|(name, _)| name == "Representation"),
                "width={width} missing Representation control"
            );
            assert!(
                rects.iter().any(|(name, _)| name == "View"),
                "width={width} missing View control"
            );

            for (name, rect) in &rects {
                assert!(
                    rect.min.x >= screen.min.x - 0.5
                        && rect.max.x <= screen.max.x + 0.5
                        && rect.min.y >= screen.min.y - 0.5
                        && rect.max.y <= screen.max.y + 0.5,
                    "width={width}: control {name:?} rect {rect:?} outside {screen:?}"
                );
            }

            for i in 0..rects.len() {
                for j in (i + 1)..rects.len() {
                    let (a_name, a) = &rects[i];
                    let (b_name, b) = &rects[j];
                    let overlap_x = a.min.x < b.max.x - 0.5 && b.min.x < a.max.x - 0.5;
                    let overlap_y = a.min.y < b.max.y - 0.5 && b.min.y < a.max.y - 0.5;
                    assert!(
                        !(overlap_x && overlap_y),
                        "width={width}: {a_name:?} ({a:?}) overlaps {b_name:?} ({b:?})"
                    );
                }
            }

            assert!(
                app.a11y.field_combo_node.contains("Velocity (m/s), points"),
                "width={width}: field accessible name missing full label: {}",
                app.a11y.field_combo_node
            );
            assert!(
                app.a11y.rep_combo_node.contains("Surface + Edges"),
                "width={width}: rep accessible name missing full label: {}",
                app.a11y.rep_combo_node
            );
        }
    }
}
