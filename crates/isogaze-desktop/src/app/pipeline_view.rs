use super::chrome::{panel_palette, ui_control};
use super::*;
use crate::design::{Calibration, CellKind, Column, ReviewCell, review_table};
use crate::design::{ControlKind, Metrics, display_shortcut, emphasis_label};

#[allow(dead_code)]
impl DesktopTabViewer<'_> {
    pub(super) fn ui_pipeline(&mut self, ui: &mut egui::Ui) {
        let palette = panel_palette(ui);
        let ctx = ui.ctx().clone();
        if let Some(pick) = self.last_pick.as_ref() {
            let value = pick
                .field_value_f64
                .filter(|value| value.is_finite())
                .map(crate::review_text::number)
                .unwrap_or_else(|| "Unavailable".into());
            ui.strong(pick.field_name.as_deref().unwrap_or("Probe"));
            ui.add(egui::Label::new(egui::RichText::new(value).monospace().size(28.0)).wrap());
            if let Some(stats) = self
                .render_snapshot
                .and_then(|render| render.field_stats.as_ref())
                && pick.field_name.as_deref() == Some(stats.field_name.as_str())
                && pick.field_association == Some(stats.association)
                && let Some(value) = pick.field_value_f64
                && stats.min.is_finite()
                && stats.max.is_finite()
                && stats.max > stats.min
            {
                let (axis, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 24.0),
                    egui::Sense::hover(),
                );
                let limits = [
                    crate::review_text::number(stats.min),
                    crate::review_text::number(stats.max),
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
            for (label, value) in [
                ("Sample", format!("Cell {}", pick.cell_id)),
                (
                    "Quality",
                    if pick.from_preview {
                        "Preview pick".into()
                    } else {
                        "Exact".into()
                    },
                ),
                ("Source", format!("Generation {}", pick.source_generation)),
            ] {
                ui.horizontal(|ui| {
                    crate::design::field_label(ui, label, egui::vec2(66.0, Metrics::CONTROL));
                    ui.monospace(value);
                });
            }
            ui.separator();
        } else {
            ui.weak("Pick a cell to read its value.");
            ui.separator();
        }
        emphasis_label(ui, "Execution", Metrics::SECTION);
        let ready = self.active_dataset.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.spacing_mut().button_padding.x = 6.0;
            ui.menu_button("Add filter", |ui| {
                let label = ui.label("Filter search:");
                ui.text_edit_singleline(self.filter_search)
                    .labelled_by(label.id);
                for spec in search_filters(self.filter_search) {
                    if ui_control(ui, &format!("+ {}", spec.label), ControlKind::Quiet, true)
                        .on_hover_text(format!(
                            "{}\nInput: {} | Cost: {}",
                            spec.notes, spec.allowed_input, spec.cost_class
                        ))
                        .clicked()
                    {
                        self.actions.add_filter = Some(spec.id);
                        ui.close();
                    }
                }
            });
            if ui_control(ui, "Preview", ControlKind::Quiet, ready).clicked() {
                self.actions.run_quality = Some(RenderQuality::Preview);
            }
            if ui_control(ui, "Run Exact", ControlKind::Primary, ready)
                .on_hover_text(display_shortcut(&ctx, "Ctrl/Cmd+Enter"))
                .clicked()
            {
                self.actions.run_quality = Some(RenderQuality::Exact);
            }
        });
        if !ready {
            ui.weak("Open a dataset to run the pipeline.");
        }
        if let Some(rev) = self.outline.committed_revision() {
            ui.weak(format!("Revision {}", rev.revision))
                .on_hover_text(format!("Graph signature {:#010x}", rev.signature as u32));
        }
        if let Some(error) = self.outline.last_validation_error() {
            ui.colored_label(palette.fault, error);
        }
        ui.separator();

        let outline_rows = self.outline.rows();
        let nodes_snapshot: Vec<Node> = outline_rows.iter().map(|row| row.node.clone()).collect();
        let selected = self.outline.selected_node();
        let mut to_select = None;
        let mut to_remove = None;
        let mut to_reorder: Option<(NodeId, isize)> = None;

        let mut to_show: Option<(NodeId, bool)> = None;

        if let Some(row) = selected.and_then(|id| outline_rows.iter().find(|row| row.node.id == id))
        {
            let id = row.node.id;
            let drawn = gives_dataset(&row.node.operation);
            let siblings: Vec<NodeId> = nodes_snapshot
                .iter()
                .filter(|node| node.inputs == row.node.inputs)
                .map(|node| node.id)
                .collect();
            let is_source = row.node.inputs.is_empty();
            ui.horizontal_wrapped(|ui| {
                let label = if row.visible { "Hide" } else { "Show" };
                if ui_control(ui, label, ControlKind::Quiet, drawn)
                    .on_hover_text("Hide or show this node in the 3D view")
                    .clicked()
                {
                    to_show = Some((id, !row.visible));
                }
                if is_source {
                    return;
                }
                if ui_control(
                    ui,
                    "Move up",
                    ControlKind::Quiet,
                    siblings.first() != Some(&id),
                )
                .clicked()
                {
                    to_reorder = Some((id, -1));
                }
                if ui_control(
                    ui,
                    "Move down",
                    ControlKind::Quiet,
                    siblings.last() != Some(&id),
                )
                .clicked()
                {
                    to_reorder = Some((id, 1));
                }
                if ui_control(ui, "Remove", ControlKind::Quiet, true)
                    .on_hover_text("Filters that use this node take its input instead")
                    .clicked()
                {
                    to_remove = Some(id);
                }
            });
        }

        egui::ScrollArea::vertical()
            .id_salt("pipeline_outline_scroll")
            .show(ui, |ui| {
                let names: Vec<_> = outline_rows
                    .iter()
                    .map(|row| {
                        format!(
                            "{}{}",
                            "    ".repeat(row.depth.min(6)),
                            node_summary(&row.node)
                        )
                    })
                    .collect();
                let rows: Vec<_> = outline_rows
                    .iter()
                    .zip(&names)
                    .map(|(row, name)| {
                        let status = self.outline.node_status(row.node.id);
                        let color = match status {
                            NodeStatus::Committed => palette.pass,
                            NodeStatus::Dirty | NodeStatus::Stale => palette.accent,
                            NodeStatus::Running | NodeStatus::Skipped => palette.secondary,
                            NodeStatus::Failed => palette.fault,
                        };
                        [
                            ReviewCell::text(name).emphasis(),
                            ReviewCell::text(if status == NodeStatus::Committed {
                                "Current"
                            } else {
                                status.label()
                            })
                            .semantic(status.label())
                            .color(color),
                            ReviewCell::text(
                                match (
                                    gives_dataset(&row.node.operation)
                                        && !matches!(
                                            status,
                                            NodeStatus::Failed | NodeStatus::Skipped
                                        ),
                                    row.visible,
                                ) {
                                    (false, _) => "-",
                                    (true, true) => "Shown",
                                    (true, false) => "Hidden",
                                },
                            ),
                        ]
                    })
                    .collect();
                let columns = [
                    Column {
                        label: "Node",
                        fraction: 2.0,
                        kind: CellKind::Label,
                    },
                    Column {
                        label: "State",
                        fraction: 1.2,
                        kind: CellKind::Text,
                    },
                    Column {
                        label: "View",
                        fraction: 1.0,
                        kind: CellKind::Text,
                    },
                ];
                let selected = nodes_snapshot
                    .iter()
                    .position(|node| Some(node.id) == selected);
                if let Some(index) = review_table(ui, &columns, &rows, Some(&names), selected) {
                    to_select = Some(nodes_snapshot[index].id);
                }
            });

        if let Some(id) = to_select {
            self.outline.select_node(id);
        }
        if let Some((id, delta)) = to_reorder {
            let _ = self.outline.reorder_node(id, delta);
        }
        if let Some(id) = to_remove {
            let _ = self.outline.remove_node(id);
            filter_chain::keep_listed(&mut self.inside.opacities, self.outline);
            self.actions.rebuild_snapshot = true;
        }
        if let Some((id, visible)) = to_show {
            self.outline.set_visible(id, visible);
            self.actions.rebuild_snapshot = true;
        }
    }
}
