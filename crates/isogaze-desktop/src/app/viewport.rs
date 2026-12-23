use super::chrome::{panel_palette, ui_control};
use super::*;
use crate::design::{
    Calibration, ControlKind, ControlState, Icon, Metrics, Theme, TrustState, ViewportBackground,
    icon_label_button, paint_trust_line, quiet_menu_button,
};

impl DesktopTabViewer<'_> {
    pub(super) fn ui_viewport(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = panel_palette(ui);
        let shown = self
            .render_snapshot
            .map(|snapshot| &snapshot.dataset)
            .or(self.active_dataset);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if let Some(ds) = shown {
                let raw_name = self.active_field.as_ref().map(|(_, n)| n.clone());
                let current_label = raw_name
                    .as_deref()
                    .map(display_field_name)
                    .unwrap_or_else(|| "None".to_string());
                let field_resp = egui::ComboBox::from_id_salt("viewport_field_combo")
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for f in ds.fields.iter() {
                            let label = display_field_name(&f.name);
                            let selected = self
                                .active_field
                                .as_ref()
                                .is_some_and(|(a, n)| *a == f.association && n == &f.name);
                            if ui
                                .selectable_label(selected, label)
                                .on_hover_text(format!(
                                    "{} ({:?}, {}c)",
                                    f.name, f.association, f.components
                                ))
                                .clicked()
                            {
                                *self.active_field = Some((f.association, f.name.clone()));
                                self.actions.rebuild_snapshot = true;
                            }
                        }
                    })
                    .response;
                if let Some(raw) = raw_name {
                    field_resp.clone().on_hover_text(raw);
                }
                label_accesskit_node(ctx, field_resp.id, "Color field");
                self.a11y.field_combo_node = describe_accesskit_node(ctx, field_resp.id);
            }

            let active_is_vector = shown.is_some_and(|ds| {
                self.active_field
                    .as_ref()
                    .and_then(|(a, n)| ds.field(*a, n))
                    .is_some_and(|f| f.components > 1)
            });
            if active_is_vector {
                let vec_resp = egui::ComboBox::from_id_salt("vector_display_combo")
                    .selected_text(self.vector_display.label())
                    .show_ui(ui, |ui| {
                        for mode in [
                            VectorDisplay::Magnitude,
                            VectorDisplay::X,
                            VectorDisplay::Y,
                            VectorDisplay::Z,
                        ] {
                            if ui
                                .selectable_value(self.vector_display, mode, mode.label())
                                .changed()
                            {
                                self.actions.rebuild_snapshot = true;
                            }
                        }
                    })
                    .response;
                label_accesskit_node(ctx, vec_resp.id, "Vector component");
            }

            self.ui_color_controls(ui, ctx);
            self.ui_temporal_flow(ui);

            let rep_resp = egui::ComboBox::from_id_salt("rep_combo")
                .selected_text(self.representation.label())
                .show_ui(ui, |ui| {
                    for rep in [
                        RepresentationMode::Surface,
                        RepresentationMode::SurfaceWithEdges,
                        RepresentationMode::Wireframe,
                        RepresentationMode::Points,
                    ] {
                        if ui
                            .selectable_value(self.representation, rep, rep.label())
                            .changed()
                        {
                            self.actions.mark_render_dirty = true;
                        }
                    }
                })
                .response;
            label_accesskit_node(ctx, rep_resp.id, "Representation");
            self.a11y.rep_combo_node = describe_accesskit_node(ctx, rep_resp.id);

            ui.separator();
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_label_button(
                    ui,
                    Icon::Slice,
                    "Slice",
                    palette,
                    ControlKind::Key,
                    ControlState::Ready,
                )
                .clicked()
                {
                    self.actions.add_filter = Some("slice");
                }
                let selected = self.outline.selected_node_ref();
                let rerun = selected
                    .is_some_and(|node| matches!(node.operation, Operation::Streamlines { .. }));
                let trace_input = selected
                    .and_then(|node| {
                        self.committed_outputs
                            .and_then(|snapshot| snapshot.output.get(&node.id))
                            .and_then(ExecutionOutput::dataset)
                    })
                    .or(self.active_dataset);
                let can_trace = rerun
                    || trace_input.is_some_and(|mesh| {
                        super::streamlines::velocity_field(mesh).is_some()
                            && mesh
                                .cells
                                .types
                                .iter()
                                .any(|kind| matches!(kind, 10 | 12..=14))
                    });
                if icon_label_button(
                    ui,
                    Icon::Streamlines,
                    "Streamlines",
                    palette,
                    ControlKind::Key,
                    if can_trace {
                        ControlState::Ready
                    } else {
                        ControlState::Disabled
                    },
                )
                .clicked()
                {
                    if !rerun {
                        self.actions.add_filter = Some("streamlines");
                    }
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
                let bends = shown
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
                        "Deformed shape",
                        palette,
                        ControlKind::Key,
                        ControlState::Ready,
                    )
                    .on_hover_text("Show the bent shape, with the original outline")
                    .clicked()
                {
                    self.actions.add_filter = Some(super::filter_forms::DEFORMED_SHAPE);
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
                if icon_label_button(
                    ui,
                    Icon::FitView,
                    "Reset",
                    palette,
                    ControlKind::Key,
                    ControlState::Ready,
                )
                .on_hover_text("Reset view [R]")
                .clicked()
                {
                    self.actions.reset_camera = true;
                }
                if icon_label_button(
                    ui,
                    Icon::Probe,
                    "Pick",
                    palette,
                    ControlKind::Key,
                    ControlState::Ready,
                )
                .on_hover_text("Pick center cell [P]")
                .clicked()
                {
                    self.actions.pick_position = Some([0.5, 0.5]);
                }
            });
            quiet_menu_button(ui, "View", |ui| {
                if ui_control(
                    ui,
                    &format!("Cam: {} [C]", self.camera.mode.label()),
                    ControlKind::Quiet,
                    true,
                )
                .clicked()
                {
                    self.camera.mode = match self.camera.mode {
                        CameraMode::Perspective => CameraMode::Orthographic,
                        CameraMode::Orthographic => CameraMode::Perspective,
                    };
                    self.actions.mark_render_dirty = true;
                }
                ui.separator();
                ui.label(
                    egui::RichText::new("Background")
                        .small()
                        .color(palette.secondary),
                );
                ui.horizontal(|ui| {
                    for bg in ViewportBackground::ALL {
                        let selected = *self.viewport_background == bg;
                        let resp = ui.selectable_label(selected, bg.label());
                        label_accesskit_node(
                            ctx,
                            resp.id,
                            &format!("3D background: {}", bg.label()),
                        );
                        if resp.clicked() {
                            *self.viewport_background = bg;
                            self.actions.mark_render_dirty = true;
                        }
                    }
                });
                ui.separator();
                if ui
                    .checkbox(self.show_velocity_glyphs, "Glyphs [G]")
                    .changed()
                {
                    self.actions.rebuild_snapshot = true;
                }
                if ui.checkbox(self.cut_open, "Cut open at slices").changed() {
                    self.actions.rebuild_snapshot = true;
                }
                if ui
                    .checkbox(self.contours_inside, "See contours inside")
                    .changed()
                {
                    self.actions.rebuild_snapshot = true;
                }

                if ui
                    .checkbox(self.streamlines_inside, "See streamlines inside")
                    .changed()
                {
                    self.actions.rebuild_snapshot = true;
                }
                if ui.button("Cancel [X]").clicked() {
                    self.actions.cancel_job = true;
                }
            });

            let stride = self.render_snapshot.map_or(1, |s| s.decimation_stride);
            ui.weak(if self.committed_quality == RenderQuality::Exact {
                "Exact"
            } else {
                "Preview"
            })
            .on_hover_text(format!("Sampling stride: {stride}"));
            if self.showing_last_completed {
                ui.colored_label(palette.caution, "Last completed run");
            } else if self.is_stale {
                ui.colored_label(palette.caution, "Out of date")
                    .on_hover_text(format!(
                        "Showing committed rev {} (pending {} / draft)",
                        self.committed_outputs.map_or(0, |s| s.revision),
                        self.requested_quality.label(),
                    ));
            }
            if let Some(reason) = self.software_reason {
                ui.colored_label(palette.caution, "Software renderer")
                    .on_hover_text(reason);
            } else if !self.wgpu_available {
                ui.colored_label(palette.caution, "Software renderer")
                    .on_hover_text("No graphics adapter available");
            }
            if let Some(stats) = self
                .render_snapshot
                .and_then(|snapshot| snapshot.field_stats.as_ref())
            {
                if stats.is_constant {
                    ui.colored_label(palette.caution, "Constant range");
                }
                if stats.non_finite_count > 0 {
                    ui.colored_label(palette.fault, format!("NaN/Inf={}", stats.non_finite_count));
                }
            }
        });

        ui.horizontal_wrapped(|ui| {
            self.ui_steady_playback(ui);
            if self
                .render_snapshot
                .is_some_and(|snap| snap.visible_color_range_is_sampled())
            {
                ui.label("Retained mesh range (sampled preview)");
            }
        });
        self.ui_color_settings(ui);

        if let Some(tex) = self.texture {
            let avail = ui.available_size().max(egui::vec2(120.0, 120.0));
            let resp = ui.add(
                egui::Image::new((tex.id, avail))
                    .alt_text("VTK 3D viewport")
                    .sense(egui::Sense::click_and_drag()),
            );
            let density = ui.pixels_per_point();
            self.actions.view_pixels = Some([
                (resp.rect.width() * density).round().max(1.0) as usize,
                (resp.rect.height() * density).round().max(1.0) as usize,
            ]);
            if let Some(snap) = self.render_snapshot
                && let Some(stats) = &snap.field_stats
                && resp.rect.width() >= 240.0
                && resp.rect.height() >= 120.0
            {
                let origin = resp.rect.right_bottom() - egui::vec2(230.0, 96.0);
                let box_rect = egui::Rect::from_min_size(origin, egui::vec2(218.0, 84.0));
                let painter = ui.painter_at(resp.rect);
                painter.rect(
                    box_rect,
                    Metrics::CORNER,
                    palette.panel,
                    egui::Stroke::new(1.0, palette.divider),
                    egui::StrokeKind::Inside,
                );
                let left = origin.x + 12.0;
                let width = 194.0;
                let mut title_font = egui::TextStyle::Body.resolve(ui.style());
                title_font.size = Metrics::BODY;
                let sub_font = egui::TextStyle::Small.resolve(ui.style());
                let mut mono_font = egui::TextStyle::Monospace.resolve(ui.style());
                mono_font.size = Metrics::CAPTION;
                let heading = display_field_name(&stats.field_name);
                painter.text(
                    origin + egui::vec2(12.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    heading,
                    title_font,
                    palette.ink,
                );
                painter.text(
                    origin + egui::vec2(12.0, 24.0),
                    egui::Align2::LEFT_TOP,
                    format!(
                        "{} · {}",
                        if snap.color_domain.log {
                            "Log"
                        } else {
                            "Linear"
                        },
                        match stats.association {
                            Association::Point => "Point",
                            Association::Cell => "Cell",
                        }
                    ),
                    sub_font,
                    palette.secondary,
                );
                let bar_rect = egui::Rect::from_min_size(
                    egui::pos2(left, origin.y + 42.0),
                    egui::vec2(width, 8.0),
                );
                for index in 0..32 {
                    let t = index as f64 / 31.0;
                    let rgb = snap.scalar_color(snap.color_domain.value(t));
                    let start = left + width * index as f32 / 32.0;
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(start, bar_rect.top()),
                            egui::vec2(width / 32.0 + 0.5, bar_rect.height()),
                        ),
                        0,
                        egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    );
                }
                painter.rect_stroke(
                    bar_rect,
                    0,
                    egui::Stroke::new(1.0, palette.divider),
                    egui::StrokeKind::Outside,
                );
                let pick = self
                    .last_pick
                    .as_ref()
                    .filter(|pick| {
                        pick.field_name.as_deref() == Some(stats.field_name.as_str())
                            && pick.field_association == Some(stats.association)
                    })
                    .and_then(|pick| pick.field_value_f64)
                    .filter(|value| value.is_finite());
                let axis = egui::Rect::from_min_size(
                    egui::pos2(left, origin.y + 52.0),
                    egui::vec2(width, 24.0),
                );
                let [min, max] = snap.color_domain.range;
                let labels = crate::review_text::range_labels(min, max);
                Calibration::new(
                    1,
                    10,
                    pick.filter(|_| min < max)
                        .map(|value| snap.color_domain.fraction(value) as f32)
                        .unwrap_or(f32::NAN),
                )
                .paint(
                    &painter,
                    axis,
                    palette,
                    &[&labels[0], &labels[1]],
                    mono_font,
                );

                if resp.rect.width() >= 420.0 {
                    let trust_state = self.viewport_trust_state();
                    let trust_anchor =
                        egui::pos2(box_rect.left() - Metrics::GAP, box_rect.bottom());
                    let max_trust_width = (box_rect.left() - resp.rect.left() - 96.0).max(120.0);
                    if paint_trust_line(ui, trust_anchor, max_trust_width, trust_state, palette)
                        .clicked()
                    {
                        self.actions.open_evidence = true;
                    }
                }
            }
            if let Some(world) = self.chart_panel.marker(self.source_path)
                && let Some(snapshot) = self.render_snapshot
                && let Some([x, y]) = crate::render::world_projection(
                    self.camera,
                    snapshot,
                    [resp.rect.width(), resp.rect.height()],
                )(world)
            {
                let position = resp.rect.min + egui::vec2(x, y);
                let painter = ui.painter_at(resp.rect);
                painter.circle_stroke(position, 7.0, (5.0, palette.panel));
                painter.circle_stroke(position, 7.0, (2.0, palette.ink));
            }
            if let Some(snapshot) = self.render_snapshot {
                self.paint_steady_particles(ui, resp.rect, snapshot);
            }
            let [width, height] = tex.size;
            if width >= 80 && height >= 80 {
                let design_theme = if ui.visuals().dark_mode {
                    Theme::Dark
                } else {
                    Theme::Light
                };
                let (triad_origin, axes) = crate::render::axis_markers(
                    self.camera,
                    width,
                    height,
                    self.viewport_background.is_light(design_theme),
                );
                let origin_pt = egui::pos2(
                    resp.rect.left() + triad_origin[0] * resp.rect.width() / width as f32,
                    resp.rect.top() + triad_origin[1] * resp.rect.height() / height as f32,
                );
                let mut font = egui::TextStyle::Monospace.resolve(ui.style());
                font.size = Metrics::CAPTION;
                let painter = ui.painter_at(resp.rect);
                for (label, (end, color)) in ["X", "Y", "Z"].into_iter().zip(axes) {
                    let tip = egui::pos2(
                        resp.rect.left() + end[0] * resp.rect.width() / width as f32,
                        resp.rect.top() + end[1] * resp.rect.height() / height as f32,
                    );
                    let delta = tip - origin_pt;
                    let push = if delta.length_sq() > 1e-4 {
                        delta.normalized() * 7.0
                    } else {
                        egui::Vec2::ZERO
                    };
                    let point = (tip + push).clamp(
                        resp.rect.min + egui::vec2(8.0, 8.0),
                        resp.rect.max - egui::vec2(8.0, 8.0),
                    );
                    painter.text(
                        point,
                        egui::Align2::CENTER_CENTER,
                        label,
                        font.clone(),
                        egui::Color32::from_rgb(color[0], color[1], color[2]),
                    );
                }
            }
            self.a11y.viewport_image_node = describe_accesskit_node(ctx, resp.id);
            if let Some(note) = self.committed_outputs.and_then(|snapshot| {
                super::filter_forms::exaggeration(self.outline, &snapshot.output)
            }) {
                super::filter_forms::picture_note(ui, resp.rect, &note, palette);
            }

            if resp.dragged() {
                let delta = resp.drag_delta();
                if delta != egui::Vec2::ZERO {
                    self.camera.orbit(delta.x * 0.01, delta.y * 0.01);
                    self.actions.camera_moving = true;
                    self.actions.mark_render_dirty = true;
                }
            }
            if resp.hovered() {
                let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                if scroll_y.abs() > 0.1 {
                    let factor = if scroll_y > 0.0 { 0.92 } else { 1.08 };
                    let radius = self.render_snapshot.map_or(1.0, |snap| snap.radius);
                    self.camera.zoom(factor, radius);
                    self.actions.camera_moving = true;
                    self.actions.mark_render_dirty = true;
                }
            }
            if resp.clicked()
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let rect = resp.rect;
                let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 0.999);
                let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 0.999);
                self.actions.pick_position = Some([u, v]);
            }
        } else {
            ui.centered_and_justified(|ui| {
                ui.label("Open a .vtu or .pvd dataset to render pressure / velocity fields");
            });
        }
    }

    fn viewport_trust_state(&self) -> TrustState<'_> {
        if self.showing_last_completed {
            return TrustState::OutOfDate("last completed run");
        }
        if self.is_stale {
            return TrustState::OutOfDate("inputs changed");
        }
        let Some(shown) = &self.verification_panel.shown else {
            return TrustState::NotChecked("");
        };
        match (&shown.currency, &shown.report) {
            (isogaze_pipeline::ResultCurrency::Current, Ok(report)) => match report.verdict {
                isogaze_verify::Verdict::Pass => TrustState::CheckedCurrent,
                isogaze_verify::Verdict::Fail => TrustState::Failed("verification failed"),
                isogaze_verify::Verdict::Warn => TrustState::CheckedWithWarnings(""),
                isogaze_verify::Verdict::NotApplicable => TrustState::NotChecked("no checks apply"),
            },
            (isogaze_pipeline::ResultCurrency::OutOfDate(reason), _) => {
                TrustState::OutOfDate(reason.as_str())
            }
            (isogaze_pipeline::ResultCurrency::Unknown(reason), _) => {
                TrustState::NotChecked(reason.as_str())
            }
            (isogaze_pipeline::ResultCurrency::NoPipeline, _) => {
                TrustState::NotChecked("no pipeline")
            }
            (_, Err(_)) => TrustState::NotChecked("report unreadable"),
        }
    }
}

fn display_field_name(raw: &str) -> String {
    match crate::render::field_unit(raw) {
        Some(unit) => format!(
            "{} ({unit})",
            crate::review_text::readable_parameter(raw, Some(unit))
        ),
        None => crate::review_text::readable_name(raw),
    }
}
