use eframe::egui;
use isogaze_core::graph::{Node, NodeId, Operation};

use super::chrome::{panel_palette, ui_control};
use super::*;
use super::{key_answers, wording};
use crate::design::{
    Calibration, Control, ControlKind, ControlState, Icon, Metrics, Palette, emphasis_label,
    paint_icon, quiet_menu_button, segmented_control,
};
use crate::render::field_unit;

const DRAG_STEPS: f64 = 200.0;
pub(crate) const FORM_LABEL_W: f32 = 76.0;

pub(crate) fn form_row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui, f32)) {
    ui.horizontal(|ui| {
        let label_w = FORM_LABEL_W.min((ui.available_width() * 0.36).max(58.0));
        ui.allocate_ui_with_layout(
            egui::vec2(label_w, Metrics::CONTROL),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(egui::Label::new(label).truncate());
            },
        );
        let field_w = (ui.available_width() - 2.0).max(72.0);
        add(ui, field_w);
    });
}

pub(crate) fn editable_number_scope<R>(
    ui: &mut egui::Ui,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let palette = panel_palette(ui);
    ui.scope(|ui| {
        let inactive = &mut ui.visuals_mut().widgets.inactive;
        inactive.weak_bg_fill = palette.field;
        inactive.bg_fill = palette.field;
        inactive.bg_stroke = egui::Stroke::new(1.0, palette.divider);
        add(ui)
    })
}

fn settings_input<'a>(
    input: Option<NodeId>,
    source_node: Option<NodeId>,
    outputs: Option<&'a GraphOutputs>,
    source: Option<&'a Arc<Dataset>>,
) -> Option<&'a Dataset> {
    let id = input?;
    if Some(id) == source_node {
        return source.map(Arc::as_ref);
    }
    outputs?.get(&id)?.dataset().map(Arc::as_ref)
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_model_tree_and_properties(&mut self, ui: &mut egui::Ui) {
        let palette = panel_palette(ui);
        let ctx = ui.ctx().clone();

        let source_name = self
            .source_path
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .map(|s| s.to_owned());

        let ready = self.active_dataset.is_some();
        let dirty = self.outline.is_draft_dirty();

        ui.horizontal(|ui| {
            emphasis_label(ui, "Model", Metrics::SECTION);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let running = self.outline.is_running();
                let needs_run = self.outline.nodes().iter().any(|node| {
                    !matches!(self.outline.node_status(node.id), NodeStatus::Committed)
                });
                let (run_label, run_kind) = if running {
                    ("Updating", ControlKind::Quiet)
                } else if dirty || needs_run {
                    ("Run", ControlKind::Primary)
                } else {
                    ("Up to date", ControlKind::Quiet)
                };
                if ui_control(ui, run_label, run_kind, ready && !running)
                    .on_hover_text(format!(
                        "{} ({})",
                        if running {
                            "Updating filters"
                        } else if dirty || needs_run {
                            "Run updated filters"
                        } else {
                            "Pipeline is up to date — click to run again"
                        },
                        crate::design::display_shortcut(&ctx, "Ctrl/Cmd+Enter")
                    ))
                    .clicked()
                {
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
                quiet_menu_button(ui, "Filter", |ui| {
                    let label = ui.label("Search filters");
                    ui.text_edit_singleline(self.filter_search)
                        .labelled_by(label.id);
                    for spec in search_filters(self.filter_search) {
                        if ui_control(ui, spec.label, ControlKind::Quiet, ready)
                            .on_hover_text(format!("{}\nInput: {}", spec.notes, spec.allowed_input))
                            .clicked()
                        {
                            self.actions.add_filter = Some(spec.id);
                            ui.close();
                        }
                    }
                });
            });
        });

        if let Some(error) = self.outline.last_validation_error() {
            ui.colored_label(palette.fault, error);
        }

        let outline_rows = self.outline.rows();
        let nodes_snapshot: Vec<Node> = outline_rows.iter().map(|row| row.node.clone()).collect();
        let selected = self.outline.selected_node();
        let mut to_select = None;
        let mut to_remove = None;
        let mut to_reorder: Option<(NodeId, isize)> = None;
        let mut to_show: Option<(NodeId, bool)> = None;

        let tree_max_h = (ui.available_height() * 0.34).clamp(96.0, 240.0);
        egui::ScrollArea::vertical()
            .id_salt("model_tree_scroll")
            .max_height(tree_max_h)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if outline_rows.is_empty() || self.active_dataset.is_none() {
                    ui.add_space(4.0);
                    ui.weak("No model open. Use File → Open to load a result.");
                    return;
                }
                for row in &outline_rows {
                    let is_selected = Some(row.node.id) == selected;
                    let is_source = row.node.inputs.is_empty();
                    let status = self.outline.node_status(row.node.id);
                    let failed = matches!(status, NodeStatus::Failed | NodeStatus::Skipped);
                    let drawn = gives_dataset(&row.node.operation) && !failed;
                    let title = wording::clean_node_label(
                        &row.node,
                        &nodes_snapshot,
                        source_name.as_deref(),
                    );
                    let failure = self
                        .committed_outputs
                        .and_then(|snapshot| snapshot.output.get(&row.node.id))
                        .and_then(ExecutionOutput::failure)
                        .filter(|_| failed);
                    let tooltip = failure.map_or_else(
                        || {
                            wording::clean_node_tooltip(
                                &row.node,
                                self.active_dataset.map(Arc::as_ref),
                            )
                        },
                        |failure| failure.reason.clone(),
                    );
                    let siblings: Vec<NodeId> = nodes_snapshot
                        .iter()
                        .filter(|node| node.inputs == row.node.inputs)
                        .map(|node| node.id)
                        .collect();
                    let can_up = !is_source && siblings.first() != Some(&row.node.id);
                    let can_down = !is_source && siblings.last() != Some(&row.node.id);

                    let row_h = 26.0;
                    let avail_w = ui.available_width().max(120.0);
                    let (rect, row_resp) =
                        ui.allocate_exact_size(egui::vec2(avail_w, row_h), egui::Sense::click());

                    let eye_rect = egui::Rect::from_min_size(
                        egui::pos2(rect.left() + 4.0, rect.top() + 3.0),
                        egui::vec2(20.0, 20.0),
                    );
                    let eye_id = ui.scope_id().with(("tree_eye", row.node.id.0));
                    let eye_resp = ui.interact(
                        eye_rect,
                        eye_id,
                        if drawn {
                            egui::Sense::click()
                        } else {
                            egui::Sense::hover()
                        },
                    );

                    let bg = if is_selected {
                        palette.selected
                    } else if row_resp.hovered() || eye_resp.hovered() {
                        palette.hover
                    } else {
                        egui::Color32::TRANSPARENT
                    };
                    if bg != egui::Color32::TRANSPARENT {
                        ui.painter().rect_filled(rect, 3.0, bg);
                    }
                    if is_selected {
                        let bar =
                            egui::Rect::from_min_size(rect.min, egui::vec2(2.0, rect.height()));
                        ui.painter().rect_filled(bar, 0.0, palette.accent);
                    }

                    let mut eye_clicked = false;
                    if drawn {
                        let eye_color = if row.visible {
                            palette.ink
                        } else {
                            palette.secondary
                        };
                        paint_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(eye_rect.center(), egui::vec2(14.0, 14.0)),
                            if row.visible {
                                Icon::EyeOpen
                            } else {
                                Icon::EyeClosed
                            },
                            eye_color,
                        );
                        let eye_label = if row.visible {
                            format!("Hide {title}")
                        } else {
                            format!("Show {title}")
                        };
                        eye_resp.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &eye_label)
                        });
                        label_accesskit_node(&ctx, eye_resp.id, &eye_label);
                        if eye_resp.on_hover_text(&eye_label).clicked() {
                            to_show = Some((row.node.id, !row.visible));
                            eye_clicked = true;
                        }
                    }

                    let menu_w = if !is_source { 22.0 } else { 0.0 };
                    let indent = (row.depth.min(4) as f32) * 14.0;
                    let text_left = eye_rect.right() + 6.0 + indent;
                    let status_text = match status {
                        NodeStatus::Committed => None,
                        _ => Some(wording::node_status_label(status)),
                    };
                    let status_w = if status_text.is_some() { 72.0 } else { 0.0 };
                    let text_color = if !drawn || row.visible {
                        palette.ink
                    } else {
                        palette.secondary
                    };
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let max_text_w = (rect.right() - menu_w - status_w - text_left - 6.0).max(24.0);
                    let clipped = ui
                        .painter()
                        .layout(title.clone(), font, text_color, max_text_w);
                    ui.painter().galley(
                        egui::pos2(text_left, rect.center().y - clipped.size().y * 0.5),
                        clipped,
                        text_color,
                    );

                    if let Some(badge) = status_text {
                        let badge_color = match status {
                            NodeStatus::Dirty | NodeStatus::Stale => palette.accent,
                            NodeStatus::Running | NodeStatus::Skipped => palette.secondary,
                            NodeStatus::Failed => palette.fault,
                            NodeStatus::Committed => palette.pass,
                        };
                        let small_font = egui::TextStyle::Small.resolve(ui.style());
                        ui.painter().text(
                            egui::pos2(rect.right() - menu_w - 6.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            badge,
                            small_font,
                            badge_color,
                        );
                    }

                    let mut menu_clicked = false;
                    if !is_source {
                        let menu_rect = egui::Rect::from_min_size(
                            egui::pos2(rect.right() - 22.0, rect.top() + 3.0),
                            egui::vec2(20.0, 20.0),
                        );
                        let mut child =
                            ui.new_child(egui::UiBuilder::new().max_rect(menu_rect).layout(
                                egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
                            ));
                        child.spacing_mut().interact_size = egui::vec2(20.0, 20.0);
                        child.spacing_mut().button_padding = egui::vec2(2.0, 0.0);
                        let widgets = &mut child.visuals_mut().widgets;
                        widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
                        widgets.inactive.bg_stroke = egui::Stroke::NONE;
                        widgets.hovered.bg_stroke = egui::Stroke::new(1.0, palette.divider);
                        let menu_resp = child
                            .menu_button("…", |ui| {
                                let inner = &mut ui.visuals_mut().widgets;
                                inner.inactive.weak_bg_fill = palette.field;
                                inner.inactive.bg_stroke = egui::Stroke::new(1.0, palette.edge);
                                if ui
                                    .add_enabled(can_up, egui::Button::new("Move up"))
                                    .clicked()
                                {
                                    to_reorder = Some((row.node.id, -1));
                                    ui.close();
                                }
                                if ui
                                    .add_enabled(can_down, egui::Button::new("Move down"))
                                    .clicked()
                                {
                                    to_reorder = Some((row.node.id, 1));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Remove").clicked() {
                                    to_remove = Some(row.node.id);
                                    ui.close();
                                }
                            })
                            .response;
                        label_accesskit_node(&ctx, menu_resp.id, &format!("Actions for {title}"));
                        menu_clicked = menu_resp.clicked();
                    }

                    let _ = row_resp.context_menu(|ui| {
                        if drawn {
                            let label = if row.visible { "Hide" } else { "Show" };
                            if ui.button(label).clicked() {
                                to_show = Some((row.node.id, !row.visible));
                                ui.close();
                            }
                        }
                        if !is_source {
                            if ui
                                .add_enabled(can_up, egui::Button::new("Move up"))
                                .clicked()
                            {
                                to_reorder = Some((row.node.id, -1));
                                ui.close();
                            }
                            if ui
                                .add_enabled(can_down, egui::Button::new("Move down"))
                                .clicked()
                            {
                                to_reorder = Some((row.node.id, 1));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Remove").clicked() {
                                to_remove = Some(row.node.id);
                                ui.close();
                            }
                        }
                    });

                    let label = status_text
                        .map_or_else(|| title.clone(), |status| format!("{title}, {status}"));
                    row_resp.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, is_selected, &label)
                    });
                    label_accesskit_node(&ctx, row_resp.id, &label);
                    if row_resp.on_hover_text(tooltip).clicked() && !eye_clicked && !menu_clicked {
                        to_select = Some(row.node.id);
                    }
                }
            });

        if let Some(id) = to_select {
            self.outline.select_node(id);
            if let Some(node) = self.outline.nodes().iter().find(|n| n.id == id)
                && let Some(field) =
                    super::filter_chain::produced_field(&node.operation, self.active_field.as_ref())
            {
                *self.active_field = Some(field);
                self.actions.rebuild_snapshot = true;
            }
        }
        if let Some((id, delta)) = to_reorder {
            let _ = self.outline.reorder_node(id, delta);
        }
        if let Some(id) = to_remove {
            filter_chain::remove_filter(self.outline, &mut self.inside.opacities, self.actions, id);
        }
        if let Some((id, visible)) = to_show {
            self.outline.set_visible(id, visible);
            self.actions.rebuild_snapshot = true;
        }

        ui.separator();

        let selected_label = self
            .outline
            .selected_node_ref()
            .map(|n| wording::clean_node_label(n, &nodes_snapshot, source_name.as_deref()))
            .unwrap_or_else(|| "Properties".to_owned());

        ui.horizontal(|ui| {
            let max_title = (ui.available_width() - 124.0).max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(max_title, Metrics::CONTROL),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(&selected_label)
                                .size(Metrics::SECTION)
                                .color(palette.ink),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&selected_label);
                },
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                segmented_control(
                    ui,
                    palette,
                    self.inspector_tab,
                    &[
                        (InspectorTab::Parameters, "Settings"),
                        (InspectorTab::Data, "Details"),
                    ],
                );
            });
        });

        if let Some(node) = self.outline.selected_node_ref()
            && matches!(
                self.outline.node_status(node.id),
                NodeStatus::Failed | NodeStatus::Skipped
            )
            && let Some(failure) = self
                .committed_outputs
                .and_then(|snapshot| snapshot.output.get(&node.id))
                .and_then(ExecutionOutput::failure)
        {
            ui.label(&failure.reason);
        }
        ui.add_space(Metrics::UNIT);

        egui::ScrollArea::vertical()
            .id_salt("selected_properties_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match *self.inspector_tab {
                InspectorTab::Parameters => {
                    self.ui_selected_settings(ui, &ctx, &nodes_snapshot, source_name.as_deref())
                }
                InspectorTab::Data => {
                    self.ui_selected_details(ui, &nodes_snapshot, source_name.as_deref())
                }
            });
    }

    fn ui_selected_settings(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        all_nodes: &[Node],
        source_name: Option<&str>,
    ) {
        let palette = panel_palette(ui);
        let Some(selected_node) = self.outline.selected_node_ref().cloned() else {
            ui.weak("Select an item in the model tree to see its settings.");
            return;
        };

        let mut edited = selected_node.clone();
        if !selected_node.inputs.is_empty() {
            self.ui_clean_filter_input(ui, selected_node.id, all_nodes, source_name);
            edited.inputs = self
                .outline
                .input_of(selected_node.id)
                .into_iter()
                .collect();
        }

        let is_source = matches!(edited.operation, Operation::Source { .. });
        let input = settings_input(
            edited.inputs.first().copied(),
            self.outline.source_node_id(),
            self.committed_outputs
                .map(|snapshot| snapshot.output.as_ref()),
            self.active_dataset,
        );
        match &mut edited.operation {
            Operation::Source { .. } => {
                self.ui_key_answers_block(ui, palette);
                ui.add_space(Metrics::GAP);
                emphasis_label(ui, "Color", Metrics::BODY);
                ui.add_space(Metrics::UNIT);
                self.ui_properties_color_section(ui, ctx);
                ui.add_space(Metrics::GAP);
                ui.collapsing("Appearance", |ui| {
                    self.ui_properties_appearance(ui, selected_node.id, true);
                });
            }
            Operation::Surface => {
                ui.weak("Outer boundary faces of the solid model, with total area.");
            }
            Operation::Slice {
                field,
                normal,
                offset,
            } => {
                ui_scalar_field_picker(
                    ui,
                    "slice_field_combo",
                    "Field",
                    field,
                    input,
                    Association::Point,
                    true,
                );
                form_row(ui, "Axis", |ui, _| {
                    for (label, axis) in [
                        ("X", [1.0, 0.0, 0.0]),
                        ("Y", [0.0, 1.0, 0.0]),
                        ("Z", [0.0, 0.0, 1.0]),
                    ] {
                        let active = (normal[0] - axis[0]).abs() < 1e-3
                            && (normal[1] - axis[1]).abs() < 1e-3
                            && (normal[2] - axis[2]).abs() < 1e-3;
                        let state = if active {
                            ControlState::Selected
                        } else {
                            ControlState::Ready
                        };
                        if (Control { label, state })
                            .show_kind(ui, palette, ControlKind::Segment)
                            .clicked()
                        {
                            *normal = axis;
                            if let Some(bounds) = input.and_then(dataset_bounds) {
                                *offset = bounds.centroid[0] * axis[0]
                                    + bounds.centroid[1] * axis[1]
                                    + bounds.centroid[2] * axis[2];
                            }
                        }
                    }
                });
                form_row(ui, "Offset (m)", |ui, field_w| {
                    let size = input
                        .and_then(dataset_bounds)
                        .map_or(10.0, |bounds| f64::from(bounds.radius));
                    editable_number_scope(ui, |ui| {
                        ui.add_sized(
                            [field_w, Metrics::CONTROL],
                            egui::DragValue::new(offset).speed(size / DRAG_STEPS),
                        );
                    });
                });
                ui.collapsing("Plane normal", |ui| {
                    editable_number_scope(ui, |ui| {
                        ui.horizontal(|ui| {
                            let each_w = ((ui.available_width() - 12.0) / 3.0).max(52.0);
                            ui.add_sized(
                                [each_w, Metrics::CONTROL],
                                egui::DragValue::new(&mut normal[0])
                                    .speed(0.05)
                                    .prefix("X "),
                            );
                            ui.add_sized(
                                [each_w, Metrics::CONTROL],
                                egui::DragValue::new(&mut normal[1])
                                    .speed(0.05)
                                    .prefix("Y "),
                            );
                            ui.add_sized(
                                [each_w, Metrics::CONTROL],
                                egui::DragValue::new(&mut normal[2])
                                    .speed(0.05)
                                    .prefix("Z "),
                            );
                        });
                    });
                });
                ui.scope(|ui| {
                    ui.visuals_mut().widgets.inactive.bg_stroke =
                        egui::Stroke::new(1.0, palette.edge);
                    if ui
                        .checkbox(self.cut_open, "Cut open model at slice")
                        .changed()
                    {
                        self.actions.rebuild_snapshot = true;
                    }
                });
                ui.weak("Drag the arrow handle in the 3D view to slide the plane.");
            }
            Operation::Contour { field, value } => {
                ui_scalar_field_picker(
                    ui,
                    "contour_field_combo",
                    "Field",
                    field,
                    input,
                    Association::Point,
                    false,
                );
                let range = input
                    .and_then(|d| d.field(Association::Point, field))
                    .map(|f| {
                        let st = field_stats(f, VectorDisplay::Magnitude);
                        [st.min, st.max]
                    })
                    .filter(|[lo, hi]| lo.is_finite() && hi.is_finite() && hi > lo);
                let unit = field_unit(field);
                let iso_label = match unit {
                    Some(u) => format!("Value ({u})"),
                    None => "Value".to_owned(),
                };
                form_row(ui, &iso_label, |ui, field_w| {
                    let step = range.map_or(value.abs(), |[low, high]| high - low) / DRAG_STEPS;
                    editable_number_scope(ui, |ui| {
                        ui.add_sized(
                            [field_w, Metrics::CONTROL],
                            egui::DragValue::new(value).speed(if step > 0.0 { step } else { 0.5 }),
                        );
                    });
                });
                if let Some([low, high]) = range {
                    ui.weak(format!(
                        "Range: {} to {}",
                        wording::format_with_unit(low, unit),
                        wording::format_with_unit(high, unit)
                    ));
                }
            }
            Operation::Threshold {
                field,
                minimum,
                maximum,
            } => {
                ui_scalar_field_picker(
                    ui,
                    "threshold_field_combo",
                    "Field",
                    field,
                    input,
                    Association::Cell,
                    false,
                );
                let unit = field_unit(field);
                let min_label = match unit {
                    Some(u) => format!("Min ({u})"),
                    None => "Min".to_owned(),
                };
                let max_label = match unit {
                    Some(u) => format!("Max ({u})"),
                    None => "Max".to_owned(),
                };
                form_row(ui, &min_label, |ui, field_w| {
                    editable_number_scope(ui, |ui| {
                        ui.add_sized(
                            [field_w, Metrics::CONTROL],
                            egui::DragValue::new(minimum).speed(0.5),
                        );
                    });
                });
                form_row(ui, &max_label, |ui, field_w| {
                    editable_number_scope(ui, |ui| {
                        ui.add_sized(
                            [field_w, Metrics::CONTROL],
                            egui::DragValue::new(maximum).speed(0.5),
                        );
                    });
                });
            }
            Operation::Streamlines {
                field,
                association,
                seeds,
                options,
            } => {
                super::streamlines::settings(ui, input, association, field, seeds, options);
                ui.add_space(Metrics::UNIT);
                self.ui_steady_playback(ui);
                self.ui_temporal_flow(ui);
            }
            Operation::Probe { point } => {
                ui.label("Position (m)");
                editable_number_scope(ui, |ui| {
                    ui.horizontal(|ui| {
                        let each_w = ((ui.available_width() - 12.0) / 3.0).max(52.0);
                        ui.add_sized(
                            [each_w, Metrics::CONTROL],
                            egui::DragValue::new(&mut point[0]).speed(0.05).prefix("X "),
                        );
                        ui.add_sized(
                            [each_w, Metrics::CONTROL],
                            egui::DragValue::new(&mut point[1]).speed(0.05).prefix("Y "),
                        );
                        ui.add_sized(
                            [each_w, Metrics::CONTROL],
                            egui::DragValue::new(&mut point[2]).speed(0.05).prefix("Z "),
                        );
                    });
                });
                if let Some(pick) = self.last_pick.as_ref()
                    && ui_control(ui, "Use picked point", ControlKind::Quiet, true).clicked()
                {
                    *point = pick.world_centroid_f64;
                }
            }
            other => {
                super::filter_forms::settings(
                    ui,
                    other,
                    &super::filter_forms::FormContext { input },
                );
                if matches!(
                    other,
                    Operation::Clip(isogaze_core::operators::Clip {
                        shape: isogaze_core::operators::ClipShape::Plane { .. },
                        ..
                    })
                ) {
                    ui.weak("Drag the arrow handle in the 3D view to slide the clip plane.");
                }
            }
        }

        if edited != selected_node {
            self.actions.derivative_field =
                super::filter_chain::update_filter_settings(self.outline, edited);
        }

        if let Some(snapshot) = self.committed_outputs {
            if let Some(warning) = super::filter_forms::results_of_a_bent_shape(
                self.outline,
                &snapshot.output,
                &selected_node,
            ) {
                ui.colored_label(palette.accent, warning);
            }
            if self.outline.node_status(selected_node.id) == NodeStatus::Committed
                && let Some(output) = snapshot.output.get(&selected_node.id)
            {
                super::filter_forms::results(ui, output);
            }
        }

        if !is_source {
            ui.add_space(Metrics::GAP);
            ui.collapsing("Color", |ui| {
                self.ui_properties_color_section(ui, ctx);
            });
            ui.collapsing("Appearance", |ui| {
                self.ui_properties_appearance(ui, selected_node.id, false);
            });
        }
    }

    fn ui_properties_appearance(&mut self, ui: &mut egui::Ui, node_id: NodeId, is_source: bool) {
        let palette = panel_palette(ui);
        let mut rebuilds = false;
        let mut dirty = false;

        let share = if is_source {
            &mut self.inside.opacities.source
        } else {
            self.inside.opacities.nodes.entry(node_id).or_insert(1.0)
        };
        let mut pct = *share * 100.0;
        form_row(ui, "Opacity", |ui, field_w| {
            ui.spacing_mut().slider_width = (field_w - 48.0).max(60.0);
            let resp = ui.add(
                egui::Slider::new(&mut pct, 0.0..=100.0)
                    .suffix(" %")
                    .max_decimals(0),
            );
            label_accesskit_node(ui.ctx(), resp.id, "Opacity");
            if resp.changed() {
                *share = pct / 100.0;
                rebuilds = true;
            }
        });

        if is_source {
            let mut whole_pct = self.inside.whole * 100.0;
            form_row(ui, "Overall", |ui, field_w| {
                ui.spacing_mut().slider_width = (field_w - 48.0).max(60.0);
                let resp = ui.add(
                    egui::Slider::new(&mut whole_pct, 0.0..=100.0)
                        .suffix(" %")
                        .max_decimals(0),
                );
                label_accesskit_node(ui.ctx(), resp.id, "Overall opacity");
                if resp.changed() {
                    self.inside.whole = whole_pct / 100.0;
                    dirty = true;
                }
            });

            ui.scope(|ui| {
                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, palette.edge);
                let mut shows = self.inside.shows_volume;
                if ui.checkbox(&mut shows, "Show as volume").changed() {
                    self.inside.set_show_volume(shows);
                    rebuilds = true;
                }
            });
            if self.inside.shows_volume {
                let mut samples = self.inside.samples;
                form_row(ui, "Samples", |ui, field_w| {
                    editable_number_scope(ui, |ui| {
                        let resp = ui.add_sized(
                            [field_w, Metrics::CONTROL],
                            egui::DragValue::new(&mut samples)
                                .range(16..=crate::render::MOST_SAMPLES)
                                .update_while_editing(false),
                        );
                        if samples != self.inside.samples && !resp.dragged() {
                            self.inside.samples = samples;
                            rebuilds = true;
                        }
                    });
                });
            }
        }

        ui.add_space(Metrics::UNIT);
        ui.scope(|ui| {
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, palette.edge);
            if ui
                .checkbox(&mut self.picture_view.is_smooth, "Smooth shading")
                .on_hover_text("Rounds light across faces meeting under 35°; values do not change.")
                .changed()
            {
                rebuilds = true;
            }
            let lighting = &mut self.picture_view.lighting;
            dirty |= ui
                .checkbox(&mut lighting.occlusion, "Darken corners")
                .on_hover_text("Ambient occlusion for depth cues.")
                .changed();
            dirty |= ui.checkbox(&mut lighting.shadows, "Soft shadows").changed();
            dirty |= ui
                .checkbox(
                    &mut self.picture_view.is_traced,
                    "Ray trace when view rests",
                )
                .changed();
        });

        self.actions.rebuild_snapshot |= rebuilds;
        self.actions.mark_render_dirty |= dirty;
    }

    fn ui_key_answers_block(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let Some(ds) = self.active_dataset else {
            ui.weak("Open a result to see key measurements.");
            return;
        };
        let shown_frame = self
            .time_series
            .zip(self.time_display.displayed_index)
            .and_then(|(series, index)| series.frames.get(index));
        let ds = shown_frame.map_or(ds, |frame| &frame.dataset);
        let requested = self
            .requested
            .map(|evidence| key_answers::requested_answers(evidence, self.active_field.as_ref()))
            .unwrap_or_default();
        let answers = self.key_answers_cache.answers(
            ds,
            self.active_field.as_ref(),
            self.boundary_flow,
            self.source_kind,
        );
        if self.key_answers_cache.is_pending() {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
        if answers.is_empty() && requested.is_empty() {
            return;
        }
        emphasis_label(ui, "Key results", Metrics::BODY);
        ui.add_space(Metrics::UNIT);
        for answer in requested.iter().chain(answers.iter()) {
            let interactive = answer.field_binding.is_some() || answer.location.is_some();
            let avail_w = ui.available_width().max(120.0);
            let sense = if interactive {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            };
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(avail_w, 24.0), sense);
            let marked = self.focus_marker.as_ref().is_some_and(|m| {
                answer.location.is_some()
                    && Some(m.position) == answer.location
                    && m.label.starts_with(&answer.label)
            });
            if marked {
                ui.painter().rect_filled(rect, 3.0, palette.selected);
            } else if interactive && resp.hovered() {
                ui.painter().rect_filled(rect, 3.0, palette.hover);
            }
            let body_font = egui::TextStyle::Body.resolve(ui.style());
            let mono_font = egui::TextStyle::Monospace.resolve(ui.style());
            let val_galley = ui.painter().layout_no_wrap(
                answer.value_text.clone(),
                mono_font,
                if marked { palette.accent } else { palette.ink },
            );
            let label_max_w = (rect.width() - val_galley.size().x - 16.0).max(36.0);
            let label_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 4.0, rect.top()),
                egui::pos2(rect.left() + 4.0 + label_max_w, rect.bottom()),
            );
            ui.painter_at(label_rect).text(
                egui::pos2(label_rect.left(), label_rect.center().y),
                egui::Align2::LEFT_CENTER,
                &answer.label,
                body_font,
                palette.secondary,
            );
            ui.painter().galley(
                egui::pos2(
                    rect.right() - 4.0 - val_galley.size().x,
                    rect.center().y - val_galley.size().y * 0.5,
                ),
                val_galley,
                if marked { palette.accent } else { palette.ink },
            );
            let key_label = format!("{}: {}", answer.label, answer.value_text);
            resp.widget_info(|| {
                if interactive {
                    egui::WidgetInfo::selected(egui::Role::Button, true, marked, &key_label)
                } else {
                    egui::WidgetInfo::labeled(egui::Role::Label, true, &key_label)
                }
            });
            let resp = resp.on_hover_text(&answer.exact_tooltip);
            if interactive && resp.clicked() {
                if let Some(pos) = answer.location {
                    *self.focus_marker = Some(key_answers::FocusMarker {
                        position: pos,
                        label: format!("{}: {}", answer.label, answer.value_text),
                    });
                    self.actions.focus_world_point = Some(pos);
                }
                if let Some(binding) = &answer.field_binding
                    && self.active_field.as_ref() != Some(binding)
                {
                    *self.active_field = Some(binding.clone());
                    self.actions.rebuild_snapshot = true;
                }
            }
        }
        if let Some(evidence) = self.requested {
            ui.add_space(Metrics::GAP);
            let standings =
                super::viewport::verification_for_view(self.verification_panel, self.shown_project)
                    .and_then(|shown| shown.report.as_ref().ok())
                    .map(|report| isogaze_pipeline::ResultStanding::of_report(report).outputs)
                    .unwrap_or_default();
            match crate::structural_outputs::draw_compact_summary(
                ui,
                evidence,
                &standings,
                self.active_field.as_ref(),
            ) {
                crate::structural_outputs::StructuralOutputAction::None => {}
                crate::structural_outputs::StructuralOutputAction::LocatePoint {
                    position,
                    label,
                } => {
                    *self.focus_marker = Some(key_answers::FocusMarker { position, label });
                    self.actions.focus_world_point = Some(position);
                }
                crate::structural_outputs::StructuralOutputAction::SelectField(assoc, name) => {
                    if ds.field(assoc, &name).is_some() {
                        *self.active_field = Some((assoc, name));
                        self.actions.rebuild_snapshot = true;
                    }
                }
            }
        }
    }

    fn ui_clean_filter_input(
        &mut self,
        ui: &mut egui::Ui,
        id: NodeId,
        all_nodes: &[Node],
        source_name: Option<&str>,
    ) {
        let Some(current) = self.outline.input_of(id) else {
            return;
        };
        let choices: Vec<(NodeId, String)> = self
            .outline
            .possible_inputs(id)
            .into_iter()
            .map(|node| {
                (
                    node.id,
                    wording::clean_node_label(node, all_nodes, source_name),
                )
            })
            .collect();
        let shown = choices
            .iter()
            .find(|(choice, _)| *choice == current)
            .map_or_else(|| "Missing".to_owned(), |(_, name)| name.clone());
        let mut chosen = current;
        form_row(ui, "Input", |ui, field_w| {
            let resp = egui::ComboBox::from_id_salt("filter_input")
                .width(field_w)
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (choice, name) in &choices {
                        ui.selectable_value(&mut chosen, *choice, name);
                    }
                })
                .response;
            label_accesskit_node(ui.ctx(), resp.id, "Input");
        });
        if chosen != current
            && let Err(error) = self.outline.set_input(id, chosen)
        {
            self.actions.hook_actions.push(HookAction::Notify {
                message: error.to_string(),
                is_error: true,
            });
        }
    }

    fn ui_selected_details(
        &mut self,
        ui: &mut egui::Ui,
        all_nodes: &[Node],
        source_name: Option<&str>,
    ) {
        let palette = panel_palette(ui);
        emphasis_label(ui, "Picked point", Metrics::BODY);
        match self.last_pick {
            Some(p) => {
                if let Some(name) = &p.field_name {
                    let unit = field_unit(name);
                    ui.label(wording::field_display_name(name))
                        .on_hover_text(name.as_str());
                    if let Some(value) = p.field_value_f64 {
                        let shown = wording::format_with_unit(value, unit);
                        let exact = wording::format_exact_with_unit(value, unit);
                        ui.add(
                            egui::Label::new(egui::RichText::new(shown).monospace().size(20.0))
                                .wrap(),
                        )
                        .on_hover_text(exact);
                        if let Some(stats) = self
                            .render_snapshot
                            .and_then(|render| render.field_stats.as_ref())
                            && stats.field_name == *name
                            && p.field_association == Some(stats.association)
                            && stats.min.is_finite()
                            && stats.max.is_finite()
                            && stats.max > stats.min
                        {
                            let (axis, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), 24.0),
                                egui::Sense::hover(),
                            );
                            let limits = [
                                wording::format_number(stats.min),
                                wording::format_number(stats.max),
                            ];
                            let fraction = ((value - stats.min) / (stats.max - stats.min)) as f32;
                            Calibration::new(1, 10, fraction).paint(
                                ui.painter(),
                                axis.shrink2(egui::vec2(4.0, 0.0)),
                                palette,
                                &[&limits[0], &limits[1]],
                                egui::TextStyle::Monospace.resolve(ui.style()),
                            );
                        }
                    }
                }
                ui.monospace(format!(
                    "({}, {}, {}) m",
                    wording::format_number(p.world_centroid_f64[0]),
                    wording::format_number(p.world_centroid_f64[1]),
                    wording::format_number(p.world_centroid_f64[2]),
                ));
                ui.weak(format!(
                    "Cell {}{}{} · {}",
                    p.cell_id,
                    p.piece_of.map_or_else(String::new, |cell| format!(
                        " (piece of curved cell {cell})"
                    )),
                    p.node
                        .map_or_else(String::new, |node| format!(" · node {}", node.label())),
                    if p.from_preview { "Preview" } else { "Exact" }
                ));
            }
            None => {
                ui.weak("Click the model or press P to inspect a point.");
            }
        }

        ui.separator();
        emphasis_label(ui, "Model summary", Metrics::BODY);
        if let Some(ds) = self.active_dataset {
            ui.monospace(format!(
                "{} points · {} cells",
                ds.points.len(),
                ds.cells.types.len()
            ));
            if let Some(b) = self.dataset_facts.and_then(|facts| facts.bounds) {
                ui.monospace(format!(
                    "Size: {} × {} × {} m",
                    wording::format_number(b.max[0] - b.min[0]),
                    wording::format_number(b.max[1] - b.min[1]),
                    wording::format_number(b.max[2] - b.min[2]),
                ))
                .on_hover_text(format!(
                    "X: [{:.6}, {:.6}] m\nY: [{:.6}, {:.6}] m\nZ: [{:.6}, {:.6}] m",
                    b.min[0], b.max[0], b.min[1], b.max[1], b.min[2], b.max[2]
                ));
            }
            ui.add_space(Metrics::UNIT);
            let stats = self.dataset_facts.iter().flat_map(|facts| &facts.fields);
            for (field, st) in ds.fields.iter().zip(stats) {
                let unit = field_unit(&field.name);
                ui.horizontal(|ui| {
                    ui.label(wording::field_display_name(&field.name))
                        .on_hover_text(wording::field_tooltip(field));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.monospace(format!(
                            "{} .. {}",
                            wording::format_number(st.min),
                            wording::format_with_unit(st.max, unit)
                        ));
                    });
                });
            }
        } else {
            ui.weak("No dataset loaded.");
        }

        if let Some(snap) = self.committed_outputs {
            ui.separator();
            emphasis_label(ui, "Filter outputs", Metrics::BODY);
            for (node_id, output) in snap.output.iter() {
                let name = wording::node_label_by_id(*node_id, all_nodes, source_name);
                match output {
                    ExecutionOutput::Failed(failure) => {
                        let status = if failure.upstream.is_some() {
                            "Skipped"
                        } else {
                            "Failed"
                        };
                        let color = if failure.upstream.is_some() {
                            palette.secondary
                        } else {
                            palette.fault
                        };
                        ui.colored_label(color, format!("{name} · {status} · {}", failure.reason));
                    }
                    ExecutionOutput::Source(ds) => {
                        ui.weak(format!("{name}: {} cells", ds.cells.types.len()));
                    }
                    ExecutionOutput::Surface(s) => {
                        ui.weak(format!(
                            "{name}: {} faces, area {}",
                            s.faces.len(),
                            wording::format_with_unit(s.total_area, Some("m²"))
                        ));
                    }
                    ExecutionOutput::Slice(s) => {
                        ui.weak(format!(
                            "{name}: area {}",
                            wording::format_with_unit(s.area, Some("m²"))
                        ));
                    }
                    ExecutionOutput::Contour(c) => {
                        ui.weak(format!(
                            "{name}: area {}",
                            wording::format_with_unit(c.area, Some("m²"))
                        ));
                    }
                    ExecutionOutput::Threshold(t) => {
                        ui.weak(format!(
                            "{name}: {} cells kept",
                            t.selected_cell_indices.len()
                        ));
                    }
                    ExecutionOutput::Filtered(f) => {
                        ui.weak(format!(
                            "{name}: {} points, {} cells",
                            f.dataset.points.len(),
                            f.dataset.cells.types.len()
                        ));
                    }
                    ExecutionOutput::Probe(p) => {
                        ui.weak(format!("{name}: {} fields sampled", p.fields.len()));
                    }
                }
            }
        }
    }
}

fn ui_scalar_field_picker(
    ui: &mut egui::Ui,
    id_salt: &str,
    label_text: &str,
    field: &mut String,
    dataset: Option<&Dataset>,
    association: Association,
    can_show_geometry: bool,
) {
    let candidates: Vec<&isogaze_core::Field> = dataset
        .map(|ds| {
            ds.fields
                .iter()
                .filter(|f| f.association == association && f.components == 1)
                .collect()
        })
        .unwrap_or_default();
    form_row(ui, label_text, |ui, field_w| {
        if candidates.is_empty() && !can_show_geometry {
            ui.add_sized(
                [field_w, Metrics::CONTROL],
                egui::TextEdit::singleline(field),
            );
        } else {
            let selected_text = if field.is_empty() && can_show_geometry {
                "Geometry only".to_owned()
            } else {
                wording::field_display_name(field)
            };
            let resp = egui::ComboBox::from_id_salt(id_salt)
                .width(field_w)
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    if can_show_geometry {
                        ui.selectable_value(field, String::new(), "Geometry only");
                    }
                    for candidate in candidates {
                        let shown = wording::field_display_name(&candidate.name);
                        let _ = ui
                            .selectable_value(field, candidate.name.clone(), shown)
                            .on_hover_text(wording::field_tooltip(candidate));
                    }
                })
                .response;
            label_accesskit_node(ui.ctx(), resp.id, label_text);
        }
    });
}

#[cfg(test)]
mod review_tests {
    use super::*;

    #[test]
    fn removing_a_clip_commits_the_new_pipeline_while_the_view_is_preparing() {
        let mut app = crate::app::inside::tests::opened("f-cube.vtu");
        app.add_default_filter("clip");
        crate::app::tests::wait_desktop_idle(&mut app, 10);
        let clip = app.outline.selected_node().unwrap();
        let input = app.outline.input_of(clip).unwrap();
        assert!(!app.outline.is_visible(input));
        app.rebuild_render_snapshot();

        let mut actions = PendingUiActions::default();
        filter_chain::remove_filter(
            &mut app.outline,
            &mut app.inside.opacities,
            &mut actions,
            clip,
        );
        let quality = actions
            .run_quality
            .expect("removing a filter should run the revised pipeline");
        app.run_pipeline_with_options(quality, None, Duration::ZERO, "Run Exact".into());
        crate::app::tests::wait_desktop_idle(&mut app, 10);
        assert!(!app.outline.is_draft_dirty());
        assert!(app.outline.is_visible(input));
        assert!(
            !app.committed_outputs
                .as_ref()
                .unwrap()
                .output
                .contains_key(&clip)
        );
    }

    #[test]
    fn review_23_a_hidden_calculator_still_supplies_its_field_to_its_filters() {
        let mut app = crate::app::inside::tests::opened("f-cube.vtu");
        let source = app.active_dataset.clone().unwrap();
        app.add_default_filter("calculator");
        crate::app::tests::wait_desktop_idle(&mut app, 10);
        let calculator = app.outline.selected_node().unwrap();
        let outputs = &app.committed_outputs.as_ref().unwrap().output;
        let input = settings_input(
            Some(calculator),
            app.outline.source_node_id(),
            Some(outputs),
            Some(&source),
        )
        .unwrap();
        assert!(source.field(Association::Point, "result").is_none());
        assert!(input.field(Association::Point, "result").is_some());
    }
}
