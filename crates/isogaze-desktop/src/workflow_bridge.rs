//! Shared-core Phase 03C desktop bridge implementing [`DesktopHooks`] on top of
//! `isogaze_core::{workflow, project, export}`.
//!
//! Guarantees headless/desktop parity: the desktop Analysis, Plot, Save/Reopen, and Exact Export
//! surfaces construct and execute the exact same [`PreviewProject`] and [`WorkflowOutputs`] types
//! as the `isogaze` CLI.

use std::path::{Path, PathBuf};

use eframe::egui;
use isogaze_core::{
    export::{
        ExportArtifact, ExportError, FigureSpec, OverwritePolicy, export_history_csv,
        export_history_png, export_history_svg, export_slice_csv_for_node, slice_for_export,
    },
    graph::CancellationToken,
    project::{PreviewProject, QualityMode},
    vtk_series::PointScalarHistory,
    workflow::{OpenedSource, WorkflowOutputs},
};

use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Metrics, Palette, ReviewCell,
    emphasis_label, field_label, review_table,
};
use crate::hooks::{DesktopHooks, ExportRequest, HookAction, HookCapabilities, HookContext};
use crate::render::RenderQuality;

/// Converts desktop [`RenderQuality`] to shared-core [`QualityMode`].
pub fn to_core_quality(quality: RenderQuality) -> QualityMode {
    match quality {
        RenderQuality::Exact => QualityMode::Exact,
        RenderQuality::Preview => QualityMode::Preview,
    }
}

/// Converts shared-core [`QualityMode`] to desktop [`RenderQuality`].
pub fn from_core_quality(quality: QualityMode) -> RenderQuality {
    match quality {
        QualityMode::Exact => RenderQuality::Exact,
        QualityMode::Preview => RenderQuality::Preview,
    }
}

/// Runs a requested exact export bundle through `isogaze_core::export`, returning all produced
/// [`ExportArtifact`] provenance records or the first typed [`ExportError`].
///
/// Honors `cancellation` before each export and refuses `QualityMode::Preview` via
/// [`ExportError::PreviewSubstitutionForbidden`].
pub fn run_export_bundle(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    request: &ExportRequest,
    cancellation: &CancellationToken,
) -> Result<Vec<ExportArtifact>, ExportError> {
    if request.slice_csv.is_some() {
        slice_for_export(outputs, request.slice_node)?;
    }
    let mut artifacts = Vec::new();
    if let Some(dest) = &request.history_csv {
        artifacts.push(export_history_csv(
            outputs,
            project,
            source_sha256,
            dest,
            request.overwrite,
            cancellation,
        )?);
    }
    if let Some(dest) = &request.slice_csv {
        artifacts.push(export_slice_csv_for_node(
            outputs,
            project,
            source_sha256,
            request.slice_node,
            dest,
            request.overwrite,
            cancellation,
        )?);
    }
    if let Some(dest) = &request.history_svg {
        artifacts.push(export_history_svg(
            outputs,
            project,
            source_sha256,
            &request.figure_spec,
            dest,
            request.overwrite,
            cancellation,
        )?);
    }
    if let Some(dest) = &request.history_png {
        artifacts.push(export_history_png(
            outputs,
            project,
            source_sha256,
            &request.figure_spec,
            dest,
            request.overwrite,
            cancellation,
        )?);
    }
    Ok(artifacts)
}

/// Live Phase 03C [`DesktopHooks`] implementation wired to shared `isogaze-core` workflow,
/// project persistence, interactive painter plotting, and exact CSV/SVG/PNG export.
pub struct CoreWorkflowHooks {
    pub project_path: String,
    pub export_dir: String,
    pub export_prefix: String,
    pub export_history_csv: bool,
    pub export_slice_csv: bool,
    pub export_history_svg: bool,
    pub export_history_png: bool,
    pub export_width: u32,
    pub export_height: u32,
    pub export_dpi: u32,
    pub allow_overwrite: bool,
    draft_project: Option<PreviewProject>,
    synced_source_sha: Option<String>,
}

impl Default for CoreWorkflowHooks {
    fn default() -> Self {
        Self {
            project_path: String::new(),
            export_dir: "target/isogaze-desktop-exports".to_string(),
            export_prefix: "phase03".to_string(),
            export_history_csv: true,
            export_slice_csv: true,
            export_history_svg: true,
            export_history_png: true,
            export_width: 800,
            export_height: 480,
            export_dpi: 150,
            allow_overwrite: false,
            draft_project: None,
            synced_source_sha: None,
        }
    }
}

impl CoreWorkflowHooks {
    fn build_export_request(&self, field_name: &str) -> ExportRequest {
        let dir = Path::new(self.export_dir.trim());
        let prefix = if self.export_prefix.trim().is_empty() {
            "phase03"
        } else {
            self.export_prefix.trim()
        };
        let mut spec = FigureSpec::default_history(field_name);
        spec.width = self.export_width.max(120);
        spec.height = self.export_height.max(120);
        spec.dpi = self.export_dpi.max(72);

        ExportRequest {
            history_csv: self
                .export_history_csv
                .then(|| dir.join(format!("{prefix}-history.csv"))),
            slice_csv: self
                .export_slice_csv
                .then(|| dir.join(format!("{prefix}-slice.csv"))),
            slice_node: None,
            history_svg: self
                .export_history_svg
                .then(|| dir.join(format!("{prefix}-history.svg"))),
            history_png: self
                .export_history_png
                .then(|| dir.join(format!("{prefix}-history.png"))),
            figure_spec: spec,
            overwrite: if self.allow_overwrite {
                OverwritePolicy::Overwrite
            } else {
                OverwritePolicy::FailIfExists
            },
        }
    }

    fn sync_draft_from_ctx(&mut self, ctx: &HookContext<'_>) {
        let current_sha = ctx.opened_source.map(|s| s.sha256().to_string());
        if current_sha != self.synced_source_sha || self.draft_project.is_none() {
            self.synced_source_sha = current_sha;
            self.draft_project = ctx.workflow_project.cloned();
        }
    }
}

fn plot_readout(ui: &mut egui::Ui, name: &str, value: Option<f64>) {
    ui.label(name);
    ui.monospace(value.map_or_else(
        || "Unavailable".into(),
        |value| crate::review_text::compact_number(value, &[]),
    ));
}

impl DesktopHooks for CoreWorkflowHooks {
    fn capabilities(&self) -> HookCapabilities {
        HookCapabilities {
            analysis_panel: true,
            plot_panel: true,
            project_save_reopen: true,
            exact_export: true,
        }
    }

    fn ui_plot(&mut self, ui: &mut egui::Ui, ctx: &HookContext<'_>) -> Vec<HookAction> {
        let mut actions = Vec::new();
        emphasis_label(
            ui,
            "Physical-Time History & Slice Profile",
            Metrics::HEADING,
        );

        let history: Option<&PointScalarHistory> =
            ctx.workflow_outputs.map(|snap| &snap.output.history);

        if let Some(snap) = ctx.workflow_outputs {
            let quality = match snap.output.quality {
                QualityMode::Exact => "Exact",
                QualityMode::Preview => "Preview",
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Revision {} · Quality: {quality}", snap.revision));
                if ctx.is_stale {
                    ui.colored_label(
                        Palette::for_ui(ui).accent,
                        "STALE (showing last committed plot)",
                    );
                }
            });
        }

        if let Some(hist) = history {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} at ({:.3}, {:.3}, {:.3})",
                    hist.field_name, hist.point[0], hist.point[1], hist.point[2]
                ));
            });
            ui.horizontal_wrapped(|ui| {
                for (name, value) in [
                    ("Sample mean", hist.sample_mean()),
                    ("Time-weighted mean", hist.time_weighted_mean()),
                    ("Time integral", hist.trapezoidal_time_integral()),
                ] {
                    plot_readout(ui, name, value);
                }
            });

            if let Some(clicked_time) = draw_history_chart(ui, hist, ctx.displayed_time) {
                actions.push(HookAction::SeekPhysicalTime(clicked_time));
            }

            ui.separator();
            ui.strong(format!("Exact samples ({})", hist.samples.len()));
            ui.weak(if hist.samples.len() > 4 {
                "Scroll for all samples. Select a row to seek its physical time."
            } else {
                "Select a row to seek its physical time."
            });
            egui::ScrollArea::vertical()
                .id_salt("plot_samples_table")
                .max_height(Metrics::ROW * 5.0 + 2.0)
                .show(ui, |ui| {
                    let names: Vec<_> = hist
                        .samples
                        .iter()
                        .map(|sample| {
                            format!(
                                "t={:.4}  value={:.6}  gen={}",
                                sample.time, sample.value, sample.source_generation
                            )
                        })
                        .collect();
                    let rows: Vec<_> = hist
                        .samples
                        .iter()
                        .map(|sample| {
                            let current = ctx
                                .displayed_time
                                .is_some_and(|time| (time - sample.time).abs() < 1e-9);
                            [
                                ReviewCell::text(crate::review_text::number(sample.time))
                                    .detail(sample.time.to_string()),
                                ReviewCell::text(crate::review_text::number(sample.value))
                                    .detail(sample.value.to_string()),
                                ReviewCell::text("—"),
                                ReviewCell::text(sample.source_generation.to_string()),
                                ReviewCell::text(if current { "Displayed" } else { "Available" }),
                            ]
                        })
                        .collect();
                    let current = hist.samples.iter().position(|sample| {
                        ctx.displayed_time
                            .is_some_and(|time| (time - sample.time).abs() < 1e-9)
                    });
                    let columns = [
                        Column {
                            label: "Time (s)",
                            fraction: 1.0,
                            kind: CellKind::Decimal(3),
                        },
                        Column {
                            label: "Value",
                            fraction: 1.2,
                            kind: CellKind::Decimal(4),
                        },
                        Column {
                            label: "Unit",
                            fraction: 0.6,
                            kind: CellKind::Unit,
                        },
                        Column {
                            label: "Source generation",
                            fraction: 1.2,
                            kind: CellKind::Text,
                        },
                        Column {
                            label: "State",
                            fraction: 1.1,
                            kind: CellKind::Text,
                        },
                    ];
                    if let Some(index) = review_table(ui, &columns, &rows, Some(&names), current) {
                        actions.push(HookAction::SeekPhysicalTime(hist.samples[index].time));
                    }
                });
        } else {
            ui.label(
                "Run the shared workflow on a canonical hex .vtu/.pvd source (e.g. fixtures/phase-03/openfoam-channel/channel.pvd) to plot physical-time history.",
            );
        }

        if let Some(snap) = ctx.workflow_outputs
            && let Some(slice) = &snap.output.slice
        {
            let range = slice.value_range();
            let mean = slice.area_weighted_mean();
            ui.separator();
            if slice.field_name.is_empty() {
                ui.strong("Committed slice");
            } else {
                ui.strong(format!("Committed slice · {}", slice.field_name));
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("{} polygons", slice.polygons.len()));
                plot_readout(ui, "Area", Some(slice.area));
                plot_readout(ui, "Minimum", range.map(|(minimum, _)| minimum));
                plot_readout(ui, "Maximum", range.map(|(_, maximum)| maximum));
                plot_readout(ui, "Area-weighted mean", mean);
            });
            ui.collapsing("Exact plot details", |ui| {
                ui.monospace(format!("Graph signature: {:#018x}", snap.graph_signature));
                ui.monospace(format!("Quality key: {}", snap.output.quality.as_str()));
                let history = &snap.output.history;
                ui.monospace(format!(
                    "Probe: {:?} · {:?}, {:?}",
                    history.point, history.source_association, history.source_dtype
                ));
                for (name, value) in [
                    ("Sample mean", history.sample_mean()),
                    ("Time-weighted mean", history.time_weighted_mean()),
                    ("Time integral", history.trapezoidal_time_integral()),
                    ("Slice area", Some(slice.area)),
                    ("Slice minimum", range.map(|(minimum, _)| minimum)),
                    ("Slice maximum", range.map(|(_, maximum)| maximum)),
                    ("Slice area-weighted mean", mean),
                ] {
                    ui.monospace(format!(
                        "{name}: {}",
                        value.map_or_else(|| "Unavailable".into(), |value| value.to_string())
                    ));
                }
            });
        }

        actions
    }

    fn ui_analysis(&mut self, ui: &mut egui::Ui, ctx: &HookContext<'_>) -> Vec<HookAction> {
        self.sync_draft_from_ctx(ctx);
        let mut actions = Vec::new();

        egui::ScrollArea::vertical()
            .id_salt("analysis_03c_scroll")
            .show(ui, |ui| {
                ui.set_max_width(720.0);
                emphasis_label(ui, "Analysis & Export", Metrics::HEADING);
                if let Some(src) = ctx.opened_source {
                    ui.monospace(format!(
                        "Source: {} ({} frames)\nSHA-256: {}...",
                        src.path().display(),
                        src.frame_count(),
                        &src.sha256()[..16.min(src.sha256().len())]
                    ));
                } else {
                    ui.label("Open a .vtu or .pvd dataset to configure the shared core workflow.");
                }

                if let Some(proj) = &mut self.draft_project {
                    ui.separator();
                    ui.strong("Workflow Operators (Parity with `isogaze` CLI)");
                    ui.horizontal_wrapped(|ui| {
                        let label = field_label(
                            ui,
                            "Optional scalar summary",
                            egui::vec2(150.0, Metrics::CONTROL),
                        );
                        ui.text_edit_singleline(&mut proj.slice.field)
                            .labelled_by(label.id);
                    });
                    ui.horizontal_wrapped(|ui| {
                        field_label(ui, "Normal:", egui::vec2(104.0, Metrics::CONTROL));
                        ui.add(
                            egui::DragValue::new(&mut proj.slice.normal[0])
                                .speed(0.05)
                                .prefix("nx="),
                        );
                        ui.add(
                            egui::DragValue::new(&mut proj.slice.normal[1])
                                .speed(0.05)
                                .prefix("ny="),
                        );
                        ui.add(
                            egui::DragValue::new(&mut proj.slice.normal[2])
                                .speed(0.05)
                                .prefix("nz="),
                        );
                        ui.add(
                            egui::DragValue::new(&mut proj.slice.offset)
                                .speed(0.05)
                                .prefix("d="),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        field_label(ui, "Contour:", egui::vec2(104.0, Metrics::CONTROL));
                        ui.text_edit_singleline(&mut proj.contour.field);
                        ui.add(
                            egui::DragValue::new(&mut proj.contour.isovalue)
                                .speed(0.5)
                                .prefix("val="),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        field_label(ui, "Threshold:", egui::vec2(104.0, Metrics::CONTROL));
                        ui.text_edit_singleline(&mut proj.threshold.field);
                        ui.add(
                            egui::DragValue::new(&mut proj.threshold.minimum)
                                .speed(0.5)
                                .prefix("min="),
                        );
                        ui.add(
                            egui::DragValue::new(&mut proj.threshold.maximum)
                                .speed(0.5)
                                .prefix("max="),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        field_label(ui, "Probe XYZ:", egui::vec2(104.0, Metrics::CONTROL));
                        ui.add(
                            egui::DragValue::new(&mut proj.probe_point[0])
                                .speed(0.05)
                                .prefix("x="),
                        );
                        ui.add(
                            egui::DragValue::new(&mut proj.probe_point[1])
                                .speed(0.05)
                                .prefix("y="),
                        );
                        ui.add(
                            egui::DragValue::new(&mut proj.probe_point[2])
                                .speed(0.05)
                                .prefix("z="),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        field_label(ui, "History field:", egui::vec2(104.0, Metrics::CONTROL));
                        ui.text_edit_singleline(&mut proj.history_field);
                    });

                    ui.horizontal_wrapped(|ui| {
                        if (Control {
                            label: "Run Workflow (Exact)",
                            state: ControlState::Ready,
                        })
                        .show_kind(ui, Palette::for_ui(ui), ControlKind::Primary)
                        .clicked()
                        {
                            let mut exact_proj = proj.clone();
                            exact_proj.quality = QualityMode::Exact;
                            actions.push(HookAction::RunSharedWorkflow {
                                project: exact_proj,
                                quality: RenderQuality::Exact,
                            });
                        }
                        if (Control {
                            label: "Run Workflow (Preview)",
                            state: ControlState::Ready,
                        })
                        .show(ui, Palette::for_ui(ui))
                        .clicked()
                        {
                            let mut prev_proj = proj.clone();
                            prev_proj.quality = QualityMode::Preview;
                            actions.push(HookAction::RunSharedWorkflow {
                                project: prev_proj,
                                quality: RenderQuality::Preview,
                            });
                        }
                    });
                }

                if let Some(snap) = ctx.workflow_outputs {
                    let o = &snap.output;
                    ui.separator();
                    ui.strong(format!(
                        "Committed Workflow Outputs (rev {})",
                        snap.revision
                    ));
                    if let Some(surface) = &o.surface {
                        ui.monospace(format!(
                            "Surface: {} faces, area={:.6}",
                            surface.faces.len(),
                            surface.total_area
                        ));
                    }
                    if let Some(slice) = &o.slice {
                        ui.monospace(format!(
                            "Slice '{}': {} polys, area={:.6}, mean={:?}",
                            slice.field_name,
                            slice.polygons.len(),
                            slice.area,
                            slice.area_weighted_mean()
                        ));
                    }
                    if let Some(contour) = &o.contour {
                        ui.monospace(format!(
                            "Contour '{}'={:.3}: {} polys, area={:.6}",
                            contour.field_name,
                            contour.isovalue,
                            contour.polygons.len(),
                            contour.area
                        ));
                    }
                    if let Some(threshold) = &o.threshold {
                        ui.monospace(format!(
                            "Threshold '{}': {} cells (skipped_nan={})",
                            threshold.field_name,
                            threshold.selected_cell_indices.len(),
                            threshold.skipped_non_finite
                        ));
                    }
                    ui.monospace(format!(
                        "History '{}': {} samples, sample_mean={:?}, time_mean={:?}",
                        o.history.field_name,
                        o.history.samples.len(),
                        o.history.sample_mean(),
                        o.history.time_weighted_mean()
                    ));
                }

                ui.separator();
                ui.strong("Minimal Project Save / Reopen (.isogaze.json)");
                ui.horizontal_wrapped(|ui| {
                    field_label(ui, "File:", egui::vec2(104.0, Metrics::CONTROL));
                    ui.text_edit_singleline(&mut self.project_path);
                });
                ui.horizontal_wrapped(|ui| {
                    let reason = if ctx.dataset.is_none() {
                        Some("Open a dataset or solved project before saving")
                    } else if ctx.workflow_project.is_none() {
                        Some("Projects cannot reopen this kind of source. Its filters cannot be saved")
                    } else {
                        None
                    };
                    if ui.add_enabled(reason.is_none(), egui::Button::new("Save Project Atomic"))
                        .on_disabled_hover_text(reason.unwrap_or_default())
                        .clicked()
                    {
                        let path = if ctx.opened_source.is_some() {
                            self.project_path.trim()
                        } else {
                            ""
                        };
                        actions.push(HookAction::SaveProjectTo(PathBuf::from(path)));
                    }
                    if ui.button("Safe Reopen & Run").clicked() {
                        actions.push(HookAction::ReopenProjectFrom(PathBuf::from(
                            self.project_path.trim(),
                        )));
                    }
                });

                ui.separator();
                ui.strong("Exact CSV / Figure Export");
                ui.horizontal_wrapped(|ui| {
                    field_label(ui, "Dir:", egui::vec2(104.0, Metrics::CONTROL));
                    ui.text_edit_singleline(&mut self.export_dir);
                });
                ui.horizontal_wrapped(|ui| {
                    field_label(ui, "Prefix:", egui::vec2(104.0, Metrics::CONTROL));
                    ui.text_edit_singleline(&mut self.export_prefix);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.export_history_csv, "History CSV");
                    ui.checkbox(&mut self.export_slice_csv, "Slice CSV");
                    ui.checkbox(&mut self.export_history_svg, "Figure SVG");
                    ui.checkbox(&mut self.export_history_png, "Figure PNG");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::DragValue::new(&mut self.export_width)
                            .range(120..=4096)
                            .prefix("W="),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.export_height)
                            .range(120..=4096)
                            .prefix("H="),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.export_dpi)
                            .range(72..=600)
                            .prefix("DPI="),
                    );
                });
                ui.checkbox(
                    &mut self.allow_overwrite,
                    "Confirm overwrite of existing export destinations",
                );

                let preview_active = ctx
                    .workflow_outputs
                    .is_some_and(|s| s.output.quality != QualityMode::Exact);
                if preview_active {
                    ui.colored_label(
                        Palette::for_ui(ui).accent,
                        "Preview outputs cannot be exported as exact; recompute with Exact first.",
                    );
                }

                let field = ctx
                    .workflow_outputs
                    .map(|s| s.output.history.field_name.as_str())
                    .unwrap_or("p");
                let can_export = ctx.workflow_outputs.is_some()
                    && (self.export_history_csv
                        || self.export_slice_csv
                        || self.export_history_svg
                        || self.export_history_png);
                if (Control {
                    label: "Export Exact Artifacts",
                    state: if can_export {
                        ControlState::Ready
                    } else {
                        ControlState::Disabled
                    },
                })
                .show_kind(ui, Palette::for_ui(ui), ControlKind::Secondary)
                .clicked()
                {
                    actions.push(HookAction::RunExactExport(self.build_export_request(field)));
                }

                if !ctx.last_export_artifacts.is_empty() {
                    ui.separator();
                    ui.strong("Last Verified Exports (SHA-256)");
                    for art in ctx.last_export_artifacts {
                        ui.monospace(format!(
                            "• {} ({} B) {} -> {}",
                            art.format.as_str(),
                            art.bytes,
                            &art.sha256[..12.min(art.sha256.len())],
                            art.path.display()
                        ));
                    }
                }
            });

        actions
    }

    fn draft_project(&self) -> Option<&PreviewProject> {
        self.draft_project.as_ref()
    }

    fn reset_draft(&mut self) {
        self.draft_project = None;
        self.synced_source_sha = None;
    }

    fn default_export_request(&self, ctx: &HookContext<'_>) -> Option<ExportRequest> {
        let field = ctx
            .workflow_outputs
            .map(|s| s.output.history.field_name.as_str())
            .unwrap_or("p");
        Some(self.build_export_request(field))
    }

    fn default_project_path(&self) -> Option<PathBuf> {
        let trimmed = self.project_path.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    }
}

/// Interactive `egui::Painter` physical-time line chart with axis bounds, current-time cursor,
/// and click-to-seek sample selection (`docs/visualization/analysis.md`).
fn draw_history_chart(
    ui: &mut egui::Ui,
    history: &PointScalarHistory,
    displayed_time: Option<f64>,
) -> Option<f64> {
    let width = ui.available_width().max(1.0);
    let desired = egui::vec2(width, if width < 740.0 { 142.0 } else { 210.0 });
    let (outer, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let painter = ui.painter_at(outer);

    let palette = Palette::for_ui(ui);
    painter.rect_filled(outer, Metrics::CORNER, palette.field);
    painter.rect_stroke(
        outer,
        Metrics::CORNER,
        egui::Stroke::new(Metrics::DIVIDER, palette.divider),
        egui::StrokeKind::Inside,
    );

    let plot = egui::Rect::from_min_max(
        egui::pos2(outer.left() + 56.0, outer.top() + 18.0),
        egui::pos2(outer.right() - 18.0, outer.bottom() - 28.0),
    );
    if plot.width() <= 10.0 || plot.height() <= 10.0 || history.samples.is_empty() {
        return None;
    }

    let (t_min_raw, t_max_raw) = history.time_span().unwrap_or((0.0, 1.0));
    let t_span = (t_max_raw - t_min_raw).max(1e-6);
    let (v_min_raw, v_max_raw) = history.value_range().unwrap_or((0.0, 1.0));
    let v_pad = ((v_max_raw - v_min_raw) * 0.1).max(0.5);
    let v_min = v_min_raw - v_pad;
    let v_max = v_max_raw + v_pad;
    let v_span = (v_max - v_min).max(1e-6);

    let to_screen = |t: f64, v: f64| -> egui::Pos2 {
        let nx = ((t - t_min_raw) / t_span) as f32;
        let ny = ((v - v_min) / v_span) as f32;
        egui::pos2(
            plot.left() + nx * plot.width(),
            plot.bottom() - ny * plot.height(),
        )
    };

    // Axes and grid
    let axis_stroke = egui::Stroke::new(1.0, palette.edge);
    painter.line_segment([plot.left_bottom(), plot.right_bottom()], axis_stroke);
    painter.line_segment([plot.left_bottom(), plot.left_top()], axis_stroke);

    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let label_color = palette.secondary;
    painter.text(
        egui::pos2(outer.left() + 4.0, plot.top()),
        egui::Align2::LEFT_TOP,
        format!("{v_max:.2}"),
        font.clone(),
        label_color,
    );
    painter.text(
        egui::pos2(outer.left() + 4.0, plot.bottom()),
        egui::Align2::LEFT_BOTTOM,
        format!("{v_min:.2}"),
        font.clone(),
        label_color,
    );
    painter.text(
        egui::pos2(plot.left(), outer.bottom() - 4.0),
        egui::Align2::LEFT_BOTTOM,
        format!("t={t_min_raw:.2}"),
        font.clone(),
        label_color,
    );
    painter.text(
        egui::pos2(plot.right(), outer.bottom() - 4.0),
        egui::Align2::RIGHT_BOTTOM,
        format!("t={t_max_raw:.2}"),
        font,
        label_color,
    );

    // Displayed time vertical cursor
    if let Some(disp_t) = displayed_time {
        let cx = to_screen(disp_t, v_min).x;
        painter.line_segment(
            [egui::pos2(cx, plot.top()), egui::pos2(cx, plot.bottom())],
            egui::Stroke::new(1.5, palette.accent),
        );
    }

    // Series polyline and markers
    let pts: Vec<egui::Pos2> = history
        .samples
        .iter()
        .map(|s| to_screen(s.time, s.value))
        .collect();
    if pts.len() >= 2 {
        painter.add(egui::Shape::line(
            pts.clone(),
            egui::Stroke::new(2.0, palette.ink),
        ));
    }
    for (s, pos) in history.samples.iter().zip(pts.iter()) {
        let is_cur = displayed_time.is_some_and(|t| (t - s.time).abs() < 1e-9);
        let color = if is_cur { palette.accent } else { palette.ink };
        painter.circle_filled(*pos, if is_cur { 5.0 } else { 3.5 }, color);
    }

    // Linked click-to-seek nearest sample
    if resp.clicked()
        && let Some(click) = resp.interact_pointer_pos()
    {
        let nearest = history
            .samples
            .iter()
            .zip(pts.iter())
            .min_by(|(_, a), (_, b)| a.distance(click).total_cmp(&b.distance(click)));
        if let Some((sample, _)) = nearest {
            return Some(sample.time);
        }
    }
    None
}

/// Helper to build a [`PreviewProject`] from an [`OpenedSource`] targeting `project_path`,
/// configured with the exact OpenFOAM channel default slice/contour/threshold/probe specs.
pub fn default_preview_project(
    source: &OpenedSource,
    project_path: impl AsRef<Path>,
) -> Result<PreviewProject, String> {
    isogaze_core::workflow::default_project_for_source(source, project_path)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::workflow::{execute_workflow, open_source};

    #[test]
    fn openfoam_channel_end_to_end_save_reopen_exact_export_and_preview_refusal() {
        let pvd = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-03/openfoam-channel/channel.pvd");
        let source = open_source(&pvd).unwrap();
        let tmp = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target")
            .join(format!("isogaze-desktop-03c-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let project_file = tmp.join("channel.isogaze.json");
        let mut project = default_preview_project(&source, &project_file).unwrap();
        project.selected_frame_index = 2;
        project.selected_time = Some(0.75);
        project.slice.normal = [0.0, 0.0, 1.0];
        project.slice.offset = 0.5;
        project.contour.isovalue = 128.0;
        project.threshold.minimum = 120.0;
        project.threshold.maximum = 140.0;
        project.probe_point = [2.0, 0.5, 0.5];
        project.save_atomic(&project_file).unwrap();

        let loaded = PreviewProject::load_safe(&project_file).unwrap();
        assert!(loaded.source_fingerprint_matches);

        let token = CancellationToken::default();
        let exact_out = execute_workflow(&loaded.project, &source, 1, &token).unwrap();
        assert!((exact_out.surface.as_ref().unwrap().total_area - 18.0).abs() < 1e-12);
        assert!((exact_out.slice.as_ref().unwrap().area - 4.0).abs() < 1e-12);
        assert!(
            (exact_out
                .slice
                .as_ref()
                .unwrap()
                .area_weighted_mean()
                .unwrap()
                - 128.0)
                .abs()
                < 1e-12
        );
        assert!((exact_out.contour.as_ref().unwrap().area - 1.0).abs() < 1e-12);
        assert_eq!(
            exact_out
                .threshold
                .as_ref()
                .unwrap()
                .selected_cell_indices
                .len(),
            8
        );
        assert!((exact_out.history.time_weighted_mean().unwrap() - 121.75).abs() < 1e-12);

        // Exact export succeeds for Exact outputs and writes 4 verified artifacts.
        let req = ExportRequest {
            history_csv: Some(tmp.join("history.csv")),
            slice_csv: Some(tmp.join("slice.csv")),
            slice_node: None,
            history_svg: Some(tmp.join("history.svg")),
            history_png: Some(tmp.join("history.png")),
            figure_spec: FigureSpec::default_history("p"),
            overwrite: OverwritePolicy::FailIfExists,
        };
        let arts =
            run_export_bundle(&exact_out, &loaded.project, source.sha256(), &req, &token).unwrap();
        assert_eq!(arts.len(), 4);
        assert!(arts.iter().all(|a| a.bytes > 0 && a.path.is_file()));

        // Preview substitution is refused cleanly.
        let mut preview_proj = loaded.project.clone();
        preview_proj.quality = QualityMode::Preview;
        let prev_out = execute_workflow(&preview_proj, &source, 2, &token).unwrap();
        let err =
            run_export_bundle(&prev_out, &preview_proj, source.sha256(), &req, &token).unwrap_err();
        assert!(matches!(err, ExportError::PreviewSubstitutionForbidden));

        // Cancelled export preserves an existing destination file unchanged.
        let existing_csv = tmp.join("history.csv");
        let before = std::fs::read(&existing_csv).unwrap();
        let cancelled = CancellationToken::default();
        cancelled.cancel();
        let overwrite_req = ExportRequest {
            history_csv: Some(existing_csv.clone()),
            slice_csv: None,
            slice_node: None,
            history_svg: None,
            history_png: None,
            figure_spec: FigureSpec::default_history("p"),
            overwrite: OverwritePolicy::Overwrite,
        };
        let cancel_err = run_export_bundle(
            &exact_out,
            &loaded.project,
            source.sha256(),
            &overwrite_req,
            &cancelled,
        )
        .unwrap_err();
        assert!(matches!(cancel_err, ExportError::Cancelled));
        assert_eq!(std::fs::read(&existing_csv).unwrap(), before);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
