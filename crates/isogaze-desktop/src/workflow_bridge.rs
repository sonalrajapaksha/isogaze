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
        export_history_png, export_history_svg, export_slice_csv,
    },
    graph::CancellationToken,
    project::{PreviewProject, QualityMode},
    vtk_series::PointScalarHistory,
    workflow::{OpenedSource, WorkflowOutputs},
};

use crate::hooks::{
    DesktopHooks, ExportRequest, HookAction, HookCapabilities, HookContext, ProjectRestore,
    ProjectSnapshot,
};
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
        artifacts.push(export_slice_csv(
            outputs,
            project,
            source_sha256,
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
            project_path: "target/isogaze-desktop-preview.isogaze.json".to_string(),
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
        ui.heading("Physical-Time History & Slice Profile");

        let history: Option<&PointScalarHistory> =
            ctx.workflow_outputs.map(|snap| &snap.output.history);

        if let Some(snap) = ctx.workflow_outputs {
            let quality_label = snap.output.quality.as_str();
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Rev {} · sig {:#010x} · quality={quality_label}",
                    snap.revision, snap.graph_signature as u32
                ));
                if ctx.is_stale {
                    ui.colored_label(
                        egui::Color32::from_rgb(250, 140, 65),
                        "STALE (showing last committed plot)",
                    );
                }
            });
        }

        if let Some(hist) = history {
            ui.horizontal_wrapped(|ui| {
                ui.strong(format!(
                    "{} ({:?}, {:?}) at [{:.3}, {:.3}, {:.3}]",
                    hist.field_name,
                    hist.source_association,
                    hist.source_dtype,
                    hist.point[0],
                    hist.point[1],
                    hist.point[2]
                ));
                if let Some(sm) = hist.sample_mean() {
                    ui.monospace(format!("sample_mean={sm:.4}"));
                }
                if let Some(twm) = hist.time_weighted_mean() {
                    ui.monospace(format!("time_weighted_mean={twm:.4}"));
                }
                if let Some(integ) = hist.trapezoidal_time_integral() {
                    ui.monospace(format!("integral={integ:.4}"));
                }
            });

            if let Some(clicked_time) = draw_history_chart(ui, hist, ctx.displayed_time) {
                actions.push(HookAction::SeekPhysicalTime(clicked_time));
            }

            ui.separator();
            ui.strong("Exact Samples (click row to seek physical time)");
            egui::ScrollArea::vertical()
                .id_salt("plot_samples_table")
                .max_height(130.0)
                .show(ui, |ui| {
                    for s in &hist.samples {
                        let is_current = ctx
                            .displayed_time
                            .is_some_and(|t| (t - s.time).abs() < 1e-9);
                        let label = format!(
                            "t={:.4}  value={:.6}  gen={}",
                            s.time, s.value, s.source_generation
                        );
                        if ui.selectable_label(is_current, label).clicked() {
                            actions.push(HookAction::SeekPhysicalTime(s.time));
                        }
                    }
                });
        } else {
            ui.label(
                "Run the shared workflow on a canonical hex .vtu/.pvd source (e.g. fixtures/phase-03/openfoam-channel/channel.pvd) to plot physical-time history.",
            );
        }

        if let Some(snap) = ctx.workflow_outputs {
            let slice = &snap.output.slice;
            ui.separator();
            ui.strong(format!(
                "Committed Slice '{}' ({} polygons, area={:.6}, range={:?}, area_mean={:?})",
                slice.field_name,
                slice.polygons.len(),
                slice.area,
                slice.value_range(),
                slice.area_weighted_mean()
            ));
        }

        actions
    }

    fn ui_analysis(&mut self, ui: &mut egui::Ui, ctx: &HookContext<'_>) -> Vec<HookAction> {
        self.sync_draft_from_ctx(ctx);
        let mut actions = Vec::new();

        egui::ScrollArea::vertical()
            .id_salt("analysis_03c_scroll")
            .show(ui, |ui| {
                ui.heading("Shared Core Analysis Workflow (03C)");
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
                    ui.horizontal(|ui| {
                        ui.label("Slice field:");
                        ui.text_edit_singleline(&mut proj.slice.field);
                    });
                    ui.horizontal(|ui| {
                        ui.label("Normal:");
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
                    ui.horizontal(|ui| {
                        ui.label("Contour:");
                        ui.text_edit_singleline(&mut proj.contour.field);
                        ui.add(
                            egui::DragValue::new(&mut proj.contour.isovalue)
                                .speed(0.5)
                                .prefix("val="),
                        );
                    });
                    ui.horizontal(|ui| {
                        ui.label("Threshold:");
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
                    ui.horizontal(|ui| {
                        ui.label("Probe XYZ:");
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
                    ui.horizontal(|ui| {
                        ui.label("History field:");
                        ui.text_edit_singleline(&mut proj.history_field);
                    });

                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Run Workflow (Exact)").clicked() {
                            let mut exact_proj = proj.clone();
                            exact_proj.quality = QualityMode::Exact;
                            actions.push(HookAction::RunSharedWorkflow {
                                project: exact_proj,
                                quality: RenderQuality::Exact,
                            });
                        }
                        if ui.button("Run Workflow (Preview)").clicked() {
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
                    ui.monospace(format!(
                        "Surface: {} faces, area={:.6}",
                        o.surface.faces.len(),
                        o.surface.total_area
                    ));
                    ui.monospace(format!(
                        "Slice '{}': {} polys, area={:.6}, mean={:?}",
                        o.slice.field_name,
                        o.slice.polygons.len(),
                        o.slice.area,
                        o.slice.area_weighted_mean()
                    ));
                    ui.monospace(format!(
                        "Contour '{}'={:.3}: {} polys, area={:.6}",
                        o.contour.field_name,
                        o.contour.isovalue,
                        o.contour.polygons.len(),
                        o.contour.area
                    ));
                    ui.monospace(format!(
                        "Threshold '{}': {} cells (skipped_nan={})",
                        o.threshold.field_name,
                        o.threshold.selected_cell_indices.len(),
                        o.threshold.skipped_non_finite
                    ));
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
                ui.horizontal(|ui| {
                    ui.label("File:");
                    ui.text_edit_singleline(&mut self.project_path);
                });
                ui.horizontal(|ui| {
                    if ui.button("Save Project Atomic").clicked() {
                        actions.push(HookAction::SaveProjectTo(PathBuf::from(
                            self.project_path.trim(),
                        )));
                    }
                    if ui.button("Safe Reopen & Run").clicked() {
                        actions.push(HookAction::ReopenProjectFrom(PathBuf::from(
                            self.project_path.trim(),
                        )));
                    }
                });

                ui.separator();
                ui.strong("Exact CSV / Figure Export");
                ui.horizontal(|ui| {
                    ui.label("Dir:");
                    ui.text_edit_singleline(&mut self.export_dir);
                });
                ui.horizontal(|ui| {
                    ui.label("Prefix:");
                    ui.text_edit_singleline(&mut self.export_prefix);
                });
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut self.export_history_csv, "History CSV");
                    ui.checkbox(&mut self.export_slice_csv, "Slice CSV");
                    ui.checkbox(&mut self.export_history_svg, "Figure SVG");
                    ui.checkbox(&mut self.export_history_png, "Figure PNG");
                });
                ui.horizontal(|ui| {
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
                        egui::Color32::from_rgb(245, 190, 65),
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
                if ui
                    .add_enabled(can_export, egui::Button::new("Export Exact Artifacts"))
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

    fn save_project(&mut self, snapshot: &ProjectSnapshot) -> Result<String, String> {
        let target = PathBuf::from(self.project_path.trim());
        let project = if let Some(mut proj) = self.draft_project.clone() {
            proj.name = snapshot.project_name.clone();
            proj.quality = to_core_quality(snapshot.render_quality);
            if let Some((assoc, field)) = &snapshot.active_field {
                proj.display_association = *assoc;
                proj.display_field = field.clone();
            }
            proj
        } else if let Some(src_path) = &snapshot.source_path {
            let opened =
                isogaze_core::workflow::open_source(src_path).map_err(|e| e.to_string())?;
            isogaze_core::workflow::default_project_for_source(&opened, &target)
                .map_err(|e| e.to_string())?
        } else {
            return Err("No active source loaded to save".to_string());
        };
        if let Some(parent) = target.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        project.save_atomic(&target).map_err(|e| e.to_string())?;
        Ok(format!("Saved project atomically to {}", target.display()))
    }

    fn reopen_project(&mut self) -> Result<Option<ProjectRestore>, String> {
        let target = PathBuf::from(self.project_path.trim());
        let loaded = PreviewProject::load_safe(&target).map_err(|e| e.to_string())?;
        self.draft_project = Some(loaded.project.clone());
        Ok(Some(ProjectRestore {
            project_name: loaded.project.name.clone(),
            source_path: Some(loaded.resolved_source_path),
            graph_nodes: Vec::new(),
            active_field: Some((
                loaded.project.display_association,
                loaded.project.display_field.clone(),
            )),
            vector_display: crate::render::VectorDisplay::Magnitude,
            colormap: crate::render::ColorMap::Viridis,
            representation: crate::render::RepresentationMode::SurfaceWithEdges,
            show_velocity_glyphs: false,
            render_quality: from_core_quality(loaded.project.quality),
            camera: None,
            requested_time: loaded.project.selected_time,
            layout_preset: None,
            theme: None,
        }))
    }

    fn export_exact(&mut self, ctx: &HookContext<'_>) -> Result<String, String> {
        let Some(outputs) = ctx.workflow_outputs else {
            return Err("Run the shared workflow before exporting".to_string());
        };
        let Some(project) = ctx.workflow_project else {
            return Err("No active PreviewProject available for export provenance".to_string());
        };
        let Some(source) = ctx.opened_source else {
            return Err("No opened source available for export provenance".to_string());
        };
        let req = self.build_export_request(&outputs.output.history.field_name);
        if let Some(dir) = Path::new(self.export_dir.trim()).to_str()
            && !dir.is_empty()
        {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let token = CancellationToken::default();
        let artifacts = run_export_bundle(&outputs.output, project, source.sha256(), &req, &token)
            .map_err(|e| e.to_string())?;
        Ok(format!(
            "Exported {} verified exact artifact(s) to {}",
            artifacts.len(),
            self.export_dir
        ))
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
    let desired = egui::vec2(ui.available_width().max(260.0), 210.0);
    let (outer, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    let painter = ui.painter_at(outer);

    painter.rect_filled(outer, 4.0, egui::Color32::from_rgb(20, 24, 32));
    painter.rect_stroke(
        outer,
        4.0,
        egui::Stroke::new(1.0, egui::Color32::from_rgb(65, 75, 92)),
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
    let axis_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(110, 122, 142));
    painter.line_segment([plot.left_bottom(), plot.right_bottom()], axis_stroke);
    painter.line_segment([plot.left_bottom(), plot.left_top()], axis_stroke);

    let font = egui::FontId::monospace(10.0);
    let label_color = egui::Color32::from_rgb(190, 200, 215);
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
            egui::Stroke::new(1.5, egui::Color32::from_rgb(245, 195, 70)),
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
            egui::Stroke::new(2.0, egui::Color32::from_rgb(80, 205, 245)),
        ));
    }
    for (s, pos) in history.samples.iter().zip(pts.iter()) {
        let is_cur = displayed_time.is_some_and(|t| (t - s.time).abs() < 1e-9);
        let color = if is_cur {
            egui::Color32::from_rgb(255, 205, 75)
        } else {
            egui::Color32::from_rgb(110, 230, 155)
        };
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
        assert!((exact_out.surface.total_area - 18.0).abs() < 1e-12);
        assert!((exact_out.slice.area - 4.0).abs() < 1e-12);
        assert!((exact_out.slice.area_weighted_mean().unwrap() - 128.0).abs() < 1e-12);
        assert!((exact_out.contour.area - 1.0).abs() < 1e-12);
        assert_eq!(exact_out.threshold.selected_cell_indices.len(), 8);
        assert!((exact_out.history.time_weighted_mean().unwrap() - 121.75).abs() < 1e-12);

        // Exact export succeeds for Exact outputs and writes 4 verified artifacts.
        let req = ExportRequest {
            history_csv: Some(tmp.join("history.csv")),
            slice_csv: Some(tmp.join("slice.csv")),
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
