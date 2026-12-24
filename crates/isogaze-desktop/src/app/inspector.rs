use super::chrome::{panel_palette, ui_control};
use super::*;
use crate::design::{Control, ControlKind, ControlState, Metrics, emphasis_label};

const DRAG_STEPS: f64 = 200.0;

impl DesktopTabViewer<'_> {
    pub(super) fn ui_inspector(&mut self, ui: &mut egui::Ui) {
        let palette = panel_palette(ui);
        ui.horizontal_wrapped(|ui| {
            for (tab, label) in [
                (InspectorTab::Parameters, "Parameters"),
                (InspectorTab::Data, "Data & Probe"),
            ] {
                let state = if *self.inspector_tab == tab {
                    ControlState::Selected
                } else {
                    ControlState::Ready
                };
                if (Control { label, state })
                    .show_kind(ui, palette, ControlKind::Tab)
                    .clicked()
                {
                    *self.inspector_tab = tab;
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("inspector_scroll")
            .show(ui, |ui| match self.inspector_tab {
                InspectorTab::Parameters => self.ui_inspector_parameters(ui),
                InspectorTab::Data => self.ui_inspector_data(ui),
            });
    }

    fn ui_inspector_parameters(&mut self, ui: &mut egui::Ui) {
        let Some(selected_node) = self.outline.selected_node_ref().cloned() else {
            ui.label("Select a pipeline node to inspect or edit parameters.");
            return;
        };
        let mut edited = selected_node.clone();
        emphasis_label(ui, &node_summary(&selected_node), Metrics::SECTION);
        self.ui_filter_input(ui, selected_node.id);
        edited.inputs = self
            .outline
            .input_of(selected_node.id)
            .into_iter()
            .collect();

        let input = edited.inputs.first().and_then(|&id| {
            super::filter_chain::nearest_dataset(
                self.outline,
                self.committed_outputs
                    .map(|snapshot| snapshot.output.as_ref()),
                self.active_dataset,
                id,
            )
        });

        match &mut edited.operation {
            Operation::Source { generation } => {
                ui.label(format!("Source generation: {generation}"));
                if let Some(path) = self.source_path {
                    ui.label(format!("File: {}", path.display()));
                }
                if let Some(kind) = self.source_kind {
                    ui.label(format!("Reader: {}", kind.label()));
                }
            }
            Operation::Surface => {
                ui.label("The outer faces of the solid cells, with their area.");
            }
            Operation::Slice {
                field,
                normal,
                offset,
            } => {
                if !field.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        let lbl = crate::design::field_label(
                            ui,
                            "Scalar summary field",
                            egui::vec2(115.0, Metrics::CONTROL),
                        );
                        ui.text_edit_singleline(field).labelled_by(lbl.id);
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Normal:");
                    ui.add(
                        egui::DragValue::new(&mut normal[0])
                            .speed(0.05)
                            .prefix("nx="),
                    );
                    ui.add(
                        egui::DragValue::new(&mut normal[1])
                            .speed(0.05)
                            .prefix("ny="),
                    );
                    ui.add(
                        egui::DragValue::new(&mut normal[2])
                            .speed(0.05)
                            .prefix("nz="),
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Offset:");
                    let size = self
                        .render_snapshot
                        .map_or(10.0, |snapshot| f64::from(snapshot.radius));
                    ui.add(egui::DragValue::new(offset).speed(size / DRAG_STEPS));
                });
            }
            Operation::Contour { field, value } => {
                let range = self
                    .render_snapshot
                    .filter(|snapshot| {
                        snapshot
                            .active_field
                            .as_ref()
                            .is_some_and(|(association, name)| {
                                *association == Association::Point && name == field
                            })
                    })
                    .and_then(|snapshot| snapshot.field_stats.as_ref())
                    .map(|stats| [stats.min, stats.max]);
                ui.horizontal_wrapped(|ui| {
                    let lbl = crate::design::field_label(
                        ui,
                        "Point scalar field:",
                        egui::vec2(115.0, Metrics::CONTROL),
                    );
                    ui.text_edit_singleline(field).labelled_by(lbl.id);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Isovalue:");
                    let step = range.map_or(value.abs(), |[low, high]| high - low) / DRAG_STEPS;
                    ui.add(egui::DragValue::new(value).speed(if step > 0.0 { step } else { 0.5 }));
                });
                if let Some([low, high]) = range {
                    let [low, high] = crate::review_text::range_labels(low, high);
                    ui.weak(format!("The field has values from {low} to {high}"));
                }
            }
            Operation::Threshold {
                field,
                minimum,
                maximum,
            } => {
                ui.horizontal_wrapped(|ui| {
                    let lbl = crate::design::field_label(
                        ui,
                        "Cell scalar field:",
                        egui::vec2(115.0, Metrics::CONTROL),
                    );
                    ui.text_edit_singleline(field).labelled_by(lbl.id);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Min:");
                    ui.add(egui::DragValue::new(minimum).speed(0.5));
                    ui.label("Max:");
                    ui.add(egui::DragValue::new(maximum).speed(0.5));
                });
            }
            Operation::Streamlines {
                field,
                association,
                seeds,
                options,
            } => {
                super::streamlines::settings(
                    ui,
                    input.as_deref(),
                    association,
                    field,
                    seeds,
                    options,
                );
            }
            operation @ (Operation::Clip(_)
            | Operation::Calculator(_)
            | Operation::Derivative(_)
            | Operation::Convert { .. }
            | Operation::Integrate
            | Operation::Warp(_)) => {
                let context = super::filter_forms::FormContext {
                    input: input.as_deref(),
                };
                super::filter_forms::settings(ui, operation, &context);
            }
            Operation::Probe { point } => {
                ui.horizontal_wrapped(|ui| {
                    ui.label("XYZ:");
                    ui.add(egui::DragValue::new(&mut point[0]).speed(0.05).prefix("x="));
                    ui.add(egui::DragValue::new(&mut point[1]).speed(0.05).prefix("y="));
                    ui.add(egui::DragValue::new(&mut point[2]).speed(0.05).prefix("z="));
                });
            }
        }

        if edited != selected_node {
            let _ = self.outline.update_node(edited);
        }

        if let Some(err) = self.outline.last_validation_error() {
            ui.colored_label(panel_palette(ui).fault, format!("Validation: {err}"));
        }

        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if ui_control(ui, "Preview", ControlKind::Quiet, true).clicked() {
                self.actions.run_quality = Some(RenderQuality::Preview);
            }
            if ui_control(ui, "Run Exact", ControlKind::Primary, true).clicked() {
                self.actions.run_quality = Some(RenderQuality::Exact);
            }
        });
        if let Some(output) = self
            .committed_outputs
            .and_then(|snapshot| snapshot.output.get(&selected_node.id))
        {
            super::filter_forms::results(ui, output);
            if let Some(note) = self.committed_outputs.and_then(|snapshot| {
                super::filter_forms::results_of_a_bent_shape(
                    self.outline,
                    &snapshot.output,
                    &selected_node,
                )
            }) {
                ui.label(note);
            }
        }
    }

    fn ui_inspector_data(&mut self, ui: &mut egui::Ui) {
        emphasis_label(ui, "Quantitative Pick", Metrics::SECTION);
        match self.last_pick {
            Some(p) => {
                ui.label(format!(
                    "Cell ID: {} (VTK type {}) · Source gen {}",
                    p.cell_id, p.cell_type, p.source_generation
                ));
                if let Some(cell) = p.piece_of {
                    ui.label(format!("Straight piece of the curved cell {cell}"));
                }
                if let Some(node) = p.node {
                    ui.label(format!("Nearest node: {}", node.label()));
                }
                ui.label(if p.from_preview {
                    "Method: Source f64 lookup from Preview pick"
                } else {
                    "Method: Exact source f64 lookup"
                });
                ui.monospace(format!(
                    "Centroid f64: [{:.6}, {:.6}, {:.6}]",
                    p.world_centroid_f64[0], p.world_centroid_f64[1], p.world_centroid_f64[2]
                ));
                if let Some(name) = &p.field_name {
                    ui.strong(format!(
                        "{name} · {:?} values, unit unknown",
                        p.field_association
                    ));
                    if let Some(value) = p.field_value_f64 {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(crate::review_text::number(value))
                                    .monospace()
                                    .size(28.0),
                            )
                            .wrap(),
                        );
                    }
                }
                if let Some(vec) = p.vector_value_f64 {
                    ui.monospace(format!(
                        "Vector f64: [{:.6}, {:.6}, {:.6}]",
                        vec[0], vec[1], vec[2]
                    ));
                }
            }
            None => {
                ui.label("Click the 3D viewport or press [P] to pick a cell.");
            }
        }

        ui.separator();
        ui.heading("Runtime & GPU");
        ui.label(format!("wgpu: {}", self.wgpu_adapter_summary));
        ui.label(format!(
            "Revision: committed={} · quality={} · stale={}",
            self.committed_outputs.map_or(0, |s| s.revision),
            self.committed_quality.label(),
            self.is_stale
        ));

        ui.separator();
        ui.heading("Dataset Metadata");
        if let Some(ds) = self.active_dataset {
            ui.label(format!(
                "Schema v{} · Generation {} · Points {} · Cells {}",
                ds.schema_version,
                ds.source_generation,
                ds.points.len(),
                ds.cells.types.len()
            ));
            if let Some(b) = self.dataset_facts.and_then(|facts| facts.bounds) {
                ui.monospace(format!(
                    "Bounds X:[{:.3}, {:.3}] Y:[{:.3}, {:.3}] Z:[{:.3}, {:.3}]",
                    b.min[0], b.max[0], b.min[1], b.max[1], b.min[2], b.max[2]
                ));
            }
            ui.label("Provenance: Stored source arrays (f64 geometry)");
            for st in self.dataset_facts.iter().flat_map(|facts| &facts.fields) {
                ui.monospace(format!(
                    "• {} ({:?}, {:?} x{}): [{:.4} .. {:.4}] valid={} nan={}",
                    st.field_name,
                    st.association,
                    st.dtype,
                    st.components,
                    st.min,
                    st.max,
                    st.finite_count,
                    st.non_finite_count
                ));
            }
        } else if let Some(cat) = self.pending_catalog {
            ui.label(format!(
                "Catalog only (payload pending): {} pts, {} cells, {} fields",
                cat.number_of_points,
                cat.number_of_cells,
                cat.fields.len()
            ));
        } else {
            ui.label("No dataset loaded.");
        }

        if let Some(snap) = self.committed_outputs {
            ui.separator();
            ui.heading("Committed Graph Outputs");
            for (node_id, output) in snap.output.iter() {
                match output {
                    ExecutionOutput::Failed(failure) => {
                        let status = if failure.upstream.is_some() {
                            "Skipped"
                        } else {
                            "Failed"
                        };
                        ui.label(format!(
                            "#{} {} ({status}): {}",
                            node_id.0, failure.filter, failure.reason
                        ));
                    }
                    ExecutionOutput::Source(ds) => {
                        ui.label(format!(
                            "#{} Source: {} cells (Stored)",
                            node_id.0,
                            ds.cells.types.len()
                        ));
                    }
                    ExecutionOutput::Surface(s) => {
                        ui.label(format!(
                            "#{} Surface (Computed): {} faces, area={:.6}",
                            node_id.0,
                            s.faces.len(),
                            s.total_area
                        ));
                    }
                    ExecutionOutput::Slice(s) => {
                        ui.label(format!(
                            "#{} Slice · {} points · Area {:.6}",
                            node_id.0,
                            s.points.len(),
                            s.area
                        ));
                        if !s.field_name.is_empty() {
                            ui.label(format!(
                                "{} · Range {:?} · Area-weighted mean {:?}",
                                s.field_name,
                                s.value_range(),
                                s.area_weighted_mean()
                            ));
                        }
                    }
                    ExecutionOutput::Contour(c) => {
                        ui.label(format!(
                            "#{} Contour '{}'={} (Computed): {} pts, area={:.6}",
                            node_id.0,
                            c.field_name,
                            c.isovalue,
                            c.points.len(),
                            c.area
                        ));
                    }
                    ExecutionOutput::Threshold(t) => {
                        ui.label(format!(
                            "#{} Threshold '{}' (Computed): kept={} skipped_nan={}",
                            node_id.0,
                            t.field_name,
                            t.selected_cell_indices.len(),
                            t.skipped_non_finite
                        ));
                    }
                    ExecutionOutput::Filtered(f) => {
                        ui.label(format!(
                            "#{} {} (Computed): {} points, {} cells",
                            node_id.0,
                            f.filter,
                            f.dataset.points.len(),
                            f.dataset.cells.types.len()
                        ));
                        for measure in &f.measures {
                            ui.monospace(format!("   {}: {:?}", measure.name, measure.values));
                        }
                    }
                    ExecutionOutput::Probe(p) => {
                        ui.label(format!(
                            "#{} Probe {:?} (Interpolated/Stored): {} fields",
                            node_id.0,
                            p.point,
                            p.fields.len()
                        ));
                        for v in &p.fields {
                            ui.monospace(format!(
                                "   {} ({:?}, interp={}): {:?}",
                                v.name, v.source_association, v.interpolated_from_points, v.values
                            ));
                        }
                    }
                }
            }
        }
    }
}
