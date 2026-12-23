use eframe::egui;
use isogaze_core::graph::{Node, NodeId, Operation};

use super::chrome::{panel_palette, ui_control};
use super::*;
use super::{key_answers, wording};
use crate::design::{
    Calibration, Control, ControlKind, ControlState, Icon, Metrics, Palette, emphasis_label,
    paint_icon,
};
use crate::render::field_unit;

const DRAG_STEPS: f64 = 200.0;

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
                let run_kind = if dirty {
                    ControlKind::Primary
                } else {
                    ControlKind::Quiet
                };
                if ui_control(ui, "Run", run_kind, ready)
                    .on_hover_text(format!(
                        "Run pipeline ({})",
                        crate::design::display_shortcut(&ctx, "Ctrl/Cmd+Enter")
                    ))
                    .clicked()
                {
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
                ui.menu_button("+ Filter", |ui| {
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

        let tree_max_h = (ui.available_height() * 0.34).clamp(110.0, 240.0);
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
                        label_accesskit_node(&ctx, eye_resp.id, &eye_label);
                        if eye_resp.on_hover_text(&eye_label).clicked() {
                            to_show = Some((row.node.id, !row.visible));
                            eye_clicked = true;
                        }
                    }

                    let indent = (row.depth.min(4) as f32) * 14.0;
                    let text_left = eye_rect.right() + 6.0 + indent;
                    let status_text = match status {
                        NodeStatus::Committed => None,
                        _ => Some(wording::node_status_label(status)),
                    };
                    let status_w = if status_text.is_some() { 76.0 } else { 0.0 };
                    let text_color = if !drawn || row.visible {
                        palette.ink
                    } else {
                        palette.secondary
                    };
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let max_text_w = (rect.right() - status_w - text_left - 6.0).max(24.0);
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
                            egui::pos2(rect.right() - 6.0, rect.center().y),
                            egui::Align2::RIGHT_CENTER,
                            badge,
                            small_font,
                            badge_color,
                        );
                    }

                    let label = status_text
                        .map_or_else(|| title.clone(), |status| format!("{title}, {status}"));
                    label_accesskit_node(&ctx, row_resp.id, &label);
                    if row_resp.on_hover_text(tooltip).clicked() && !eye_clicked {
                        to_select = Some(row.node.id);
                    }
                }
            });

        if let Some(row) = selected.and_then(|id| outline_rows.iter().find(|r| r.node.id == id))
            && !row.node.inputs.is_empty()
        {
            let id = row.node.id;
            let siblings: Vec<NodeId> = nodes_snapshot
                .iter()
                .filter(|node| node.inputs == row.node.inputs)
                .map(|node| node.id)
                .collect();
            ui.horizontal(|ui| {
                if ui_control(ui, "Up", ControlKind::Quiet, siblings.first() != Some(&id))
                    .on_hover_text("Move filter up")
                    .clicked()
                {
                    to_reorder = Some((id, -1));
                }
                if ui_control(ui, "Down", ControlKind::Quiet, siblings.last() != Some(&id))
                    .on_hover_text("Move filter down")
                    .clicked()
                {
                    to_reorder = Some((id, 1));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui_control(ui, "Remove", ControlKind::Quiet, true)
                        .on_hover_text(
                            "Remove this filter; downstream filters connect to its input",
                        )
                        .clicked()
                    {
                        to_remove = Some(id);
                    }
                });
            });
        }

        if let Some(id) = to_select {
            self.outline.select_node(id);
        }
        if let Some((id, delta)) = to_reorder {
            let _ = self.outline.reorder_node(id, delta);
        }
        if let Some(id) = to_remove {
            let _ = self.outline.remove_node(id);
            self.actions.rebuild_snapshot = true;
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
            emphasis_label(ui, &selected_label, Metrics::SECTION);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (tab, label) in [
                    (InspectorTab::Data, "Details"),
                    (InspectorTab::Parameters, "Settings"),
                ] {
                    let state = if *self.inspector_tab == tab {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    };
                    if (Control { label, state })
                        .show_kind(ui, palette, ControlKind::Segment)
                        .clicked()
                    {
                        *self.inspector_tab = tab;
                    }
                }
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
        match &mut edited.operation {
            Operation::Source { .. } => {
                self.ui_key_answers_block(ui, palette);
                ui.add_space(Metrics::GAP);
                emphasis_label(ui, "Color", Metrics::BODY);
                ui.add_space(Metrics::UNIT);
                self.ui_properties_color_section(ui, ctx);
            }
            Operation::Surface => {
                ui.weak("Outer boundary faces of the solid model, with total area.");
            }
            Operation::Slice {
                field,
                normal,
                offset,
            } => {
                let ds = self
                    .render_snapshot
                    .map(|s| s.dataset.as_ref())
                    .or(self.active_dataset.map(Arc::as_ref));
                if !field.is_empty() {
                    ui_scalar_field_picker(
                        ui,
                        "slice_field_combo",
                        "Scalar summary",
                        field,
                        ds,
                        Association::Point,
                    );
                }
                ui.horizontal(|ui| {
                    ui.label("Axis");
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
                            if let Some(bounds) = ds.and_then(dataset_bounds) {
                                *offset = bounds.centroid[0] * axis[0]
                                    + bounds.centroid[1] * axis[1]
                                    + bounds.centroid[2] * axis[2];
                            }
                        }
                    }
                });
                ui.horizontal(|ui| {
                    let lbl = ui.label("Offset (m)");
                    let size = self
                        .render_snapshot
                        .map_or(10.0, |snapshot| f64::from(snapshot.radius));
                    ui.add(egui::DragValue::new(offset).speed(size / DRAG_STEPS))
                        .labelled_by(lbl.id);
                });
                ui.collapsing("Plane normal", |ui| {
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::DragValue::new(&mut normal[0])
                                .speed(0.05)
                                .prefix("X "),
                        );
                        ui.add(
                            egui::DragValue::new(&mut normal[1])
                                .speed(0.05)
                                .prefix("Y "),
                        );
                        ui.add(
                            egui::DragValue::new(&mut normal[2])
                                .speed(0.05)
                                .prefix("Z "),
                        );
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
                let ds = self
                    .render_snapshot
                    .map(|s| s.dataset.as_ref())
                    .or(self.active_dataset.map(Arc::as_ref));
                ui_scalar_field_picker(
                    ui,
                    "contour_field_combo",
                    "Field",
                    field,
                    ds,
                    Association::Point,
                );
                let range = ds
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
                ui.horizontal(|ui| {
                    let lbl = ui.label(&iso_label);
                    let step = range.map_or(value.abs(), |[low, high]| high - low) / DRAG_STEPS;
                    ui.add(egui::DragValue::new(value).speed(if step > 0.0 { step } else { 0.5 }))
                        .labelled_by(lbl.id);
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
                let ds = self
                    .render_snapshot
                    .map(|s| s.dataset.as_ref())
                    .or(self.active_dataset.map(Arc::as_ref));
                ui_scalar_field_picker(
                    ui,
                    "threshold_field_combo",
                    "Field",
                    field,
                    ds,
                    Association::Cell,
                );
                let unit = field_unit(field);
                ui.horizontal(|ui| {
                    ui.label("Min");
                    ui.add(egui::DragValue::new(minimum).speed(0.5));
                    ui.label("Max");
                    ui.add(egui::DragValue::new(maximum).speed(0.5));
                    if let Some(u) = unit {
                        ui.weak(u);
                    }
                });
            }
            Operation::Streamlines {
                field,
                association,
                seeds,
                options,
            } => {
                let mesh = edited
                    .inputs
                    .first()
                    .and_then(|id| {
                        self.committed_outputs
                            .and_then(|snapshot| snapshot.output.get(id))
                            .and_then(ExecutionOutput::dataset)
                            .map(Arc::as_ref)
                    })
                    .or(self.active_dataset.map(Arc::as_ref));
                super::streamlines::settings(ui, mesh, association, field, seeds, options);
                ui.add_space(Metrics::UNIT);
                self.ui_steady_playback(ui);
            }
            Operation::Probe { point } => {
                ui.horizontal(|ui| {
                    ui.label("Position (m)");
                });
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut point[0]).speed(0.05).prefix("X "));
                    ui.add(egui::DragValue::new(&mut point[1]).speed(0.05).prefix("Y "));
                    ui.add(egui::DragValue::new(&mut point[2]).speed(0.05).prefix("Z "));
                });
                if let Some(pick) = self.last_pick.as_ref()
                    && ui_control(ui, "Use picked point", ControlKind::Quiet, true).clicked()
                {
                    *point = pick.world_centroid_f64;
                }
            }
            other => {
                let input = edited
                    .inputs
                    .first()
                    .and_then(|id| {
                        self.committed_outputs
                            .and_then(|snapshot| snapshot.output.get(id))
                            .and_then(ExecutionOutput::dataset)
                            .map(Arc::as_ref)
                    })
                    .or(self.active_dataset.map(Arc::as_ref));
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
            let _ = self.outline.update_node(edited);
        }

        if let Some(snapshot) = self.committed_outputs {
            if let Some(warning) = super::filter_forms::results_of_a_bent_shape(
                self.outline,
                &snapshot.output,
                &selected_node,
            ) {
                ui.colored_label(palette.accent, warning);
            }
            if let Some(output) = snapshot.output.get(&selected_node.id) {
                super::filter_forms::results(ui, output);
            }
        }

        if !is_source {
            ui.add_space(Metrics::UNIT);
            ui.horizontal(|ui| {
                let dirty = self.outline.is_draft_dirty();
                if ui_control(
                    ui,
                    "Run",
                    if dirty {
                        ControlKind::Primary
                    } else {
                        ControlKind::Quiet
                    },
                    true,
                )
                .clicked()
                {
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
                if ui_control(ui, "Preview", ControlKind::Quiet, true).clicked() {
                    self.actions.run_quality = Some(RenderQuality::Preview);
                }
            });
            ui.add_space(Metrics::GAP);
            ui.collapsing("Color", |ui| {
                self.ui_properties_color_section(ui, ctx);
            });
        }
    }

    fn ui_key_answers_block(&mut self, ui: &mut egui::Ui, palette: Palette) {
        let Some(ds) = self
            .render_snapshot
            .map(|s| s.dataset.as_ref())
            .or(self.active_dataset.map(Arc::as_ref))
        else {
            ui.weak("Open a result to see key measurements.");
            return;
        };
        let answers =
            key_answers::summarize_dataset(ds, self.active_field.as_ref(), self.boundary_flow);
        if answers.is_empty() {
            return;
        }
        emphasis_label(ui, "Key results", Metrics::BODY);
        ui.add_space(Metrics::UNIT);
        for answer in answers {
            let avail_w = ui.available_width().max(120.0);
            let (rect, resp) =
                ui.allocate_exact_size(egui::vec2(avail_w, 24.0), egui::Sense::click());
            let marked = self
                .focus_marker
                .as_ref()
                .is_some_and(|m| Some(m.position) == answer.location && m.label == answer.label);
            if marked {
                ui.painter().rect_filled(rect, 3.0, palette.selected);
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, 3.0, palette.hover);
            }
            let body_font = egui::TextStyle::Body.resolve(ui.style());
            let mono_font = egui::TextStyle::Monospace.resolve(ui.style());
            ui.painter().text(
                egui::pos2(rect.left() + 4.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                &answer.label,
                body_font,
                palette.secondary,
            );
            ui.painter().text(
                egui::pos2(rect.right() - 4.0, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                &answer.value_text,
                mono_font,
                if marked { palette.accent } else { palette.ink },
            );
            if resp.on_hover_text(&answer.exact_tooltip).clicked() {
                if let Some(pos) = answer.location {
                    *self.focus_marker = Some(key_answers::FocusMarker {
                        position: pos,
                        label: format!("{}: {}", answer.label, answer.value_text),
                    });
                }
                if self.active_field.as_ref() != Some(&answer.field_binding) {
                    *self.active_field = Some(answer.field_binding);
                    self.actions.rebuild_snapshot = true;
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
        ui.horizontal(|ui| {
            let label = ui.label("Input");
            egui::ComboBox::from_id_salt("filter_input")
                .width((ui.available_width() - 4.0).max(110.0))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (choice, name) in &choices {
                        ui.selectable_value(&mut chosen, *choice, name);
                    }
                })
                .response
                .labelled_by(label.id);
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
                    "Cell {} · {}",
                    p.cell_id,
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
            if let Some(b) = dataset_bounds(ds) {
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
            for field in ds.fields.iter() {
                let st = field_stats(field, *self.vector_display);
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
) {
    let candidates: Vec<&isogaze_core::Field> = dataset
        .map(|ds| {
            ds.fields
                .iter()
                .filter(|f| f.association == association && f.components == 1)
                .collect()
        })
        .unwrap_or_default();
    ui.horizontal(|ui| {
        let lbl = ui.label(label_text);
        if candidates.is_empty() {
            ui.text_edit_singleline(field).labelled_by(lbl.id);
        } else {
            let selected_text = wording::field_display_name(field);
            egui::ComboBox::from_id_salt(id_salt)
                .width((ui.available_width() - 4.0).max(110.0))
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    for candidate in candidates {
                        let shown = wording::field_display_name(&candidate.name);
                        let resp = ui
                            .selectable_value(field, candidate.name.clone(), shown)
                            .on_hover_text(wording::field_tooltip(candidate));
                        let _ = resp;
                    }
                })
                .response
                .labelled_by(lbl.id);
        }
    });
}
