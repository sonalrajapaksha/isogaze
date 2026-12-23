use super::chrome::{panel_palette, ui_control};
use super::*;
use crate::design::{Calibration, ControlKind, Metrics};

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
                let current_label = self
                    .active_field
                    .as_ref()
                    .map(|(a, n)| {
                        let _ = a;
                        n.clone()
                    })
                    .unwrap_or_else(|| "None".to_string());
                let field_resp = egui::ComboBox::from_id_salt("viewport_field_combo")
                    .selected_text(current_label)
                    .show_ui(ui, |ui| {
                        for f in ds.fields.iter() {
                            let label =
                                format!("{} ({:?}, {}c)", f.name, f.association, f.components);
                            let selected = self
                                .active_field
                                .as_ref()
                                .is_some_and(|(a, n)| *a == f.association && n == &f.name);
                            if ui.selectable_label(selected, label).clicked() {
                                *self.active_field = Some((f.association, f.name.clone()));
                                self.actions.rebuild_snapshot = true;
                            }
                        }
                    })
                    .response;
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
                ui.spacing_mut().item_spacing.x = 0.0;
                if ui_control(ui, "Slice", ControlKind::Key, true).clicked() {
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
                if ui_control(ui, "Streamlines", ControlKind::Key, can_trace).clicked() {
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
                    && ui_control(ui, "Deformed shape", ControlKind::Key, true)
                        .on_hover_text("Show the bent shape, with the original outline")
                        .clicked()
                {
                    self.actions.add_filter = Some(super::filter_forms::DEFORMED_SHAPE);
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
                if ui_control(ui, "Reset [R]", ControlKind::Key, true).clicked() {
                    self.actions.reset_camera = true;
                }
                if ui_control(ui, "Pick [P]", ControlKind::Key, true).clicked() {
                    self.actions.pick_position = Some([0.5, 0.5]);
                }
            });
            ui.menu_button("View", |ui| {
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
                ui.colored_label(palette.accent, "Last completed run");
            } else if self.is_stale {
                ui.colored_label(palette.accent, "VIEW OUT OF DATE")
                    .on_hover_text(format!(
                        "Showing committed rev {} (pending {} / draft)",
                        self.committed_outputs.map_or(0, |s| s.revision),
                        self.requested_quality.label(),
                    ));
            }
            match self.software_reason {
                None if self.wgpu_available => {
                    ui.add(
                        egui::Label::new(egui::RichText::new("Graphics card").weak())
                            .wrap_mode(egui::TextWrapMode::Extend),
                    )
                    .on_hover_text(self.wgpu_adapter_summary);
                }
                reason => {
                    ui.colored_label(palette.accent, "Drawn by the processor")
                        .on_hover_text(reason.unwrap_or("No graphics card is available"));
                }
            }
            if let Some(stats) = self
                .render_snapshot
                .and_then(|snapshot| snapshot.field_stats.as_ref())
            {
                if stats.is_constant {
                    ui.colored_label(palette.accent, "Constant range");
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
                let origin = resp.rect.right_bottom() - egui::vec2(224.0, 86.0);
                let box_rect = egui::Rect::from_min_size(origin, egui::vec2(210.0, 72.0));
                let painter = ui.painter_at(resp.rect);
                painter.rect_filled(box_rect, 0, palette.panel);
                let left = origin.x + 10.0;
                let width = 190.0;
                let mut font = egui::TextStyle::Monospace.resolve(ui.style());
                font.size = 12.0;
                painter.text(
                    origin + egui::vec2(10.0, 4.0),
                    egui::Align2::LEFT_TOP,
                    &stats.field_name,
                    font.clone(),
                    palette.ink,
                );
                painter.text(
                    origin + egui::vec2(10.0, 19.0),
                    egui::Align2::LEFT_TOP,
                    format!(
                        "{} · {}",
                        if snap.color_domain.log {
                            "Log"
                        } else {
                            "Linear"
                        },
                        crate::render::field_unit(&stats.field_name).unwrap_or(
                            match stats.association {
                                Association::Point => "Point values",
                                Association::Cell => "Cell values",
                            }
                        )
                    ),
                    font.clone(),
                    palette.secondary,
                );
                for index in 0..24 {
                    let t = index as f64 / 23.0;
                    let rgb = snap.scalar_color(snap.color_domain.value(t));
                    let start = left + width * index as f32 / 24.0;
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(start, origin.y + 38.0),
                            egui::vec2(width / 24.0, 7.0),
                        ),
                        0,
                        egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    );
                }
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
                    egui::pos2(left, origin.y + 47.0),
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
                .paint(&painter, axis, palette, &[&labels[0], &labels[1]], font);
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
                let (_, axes) = crate::render::axis_markers(
                    self.camera,
                    width,
                    height,
                    !ui.visuals().dark_mode,
                );
                let mut font = egui::TextStyle::Monospace.resolve(ui.style());
                font.size = Metrics::CAPTION;
                let painter = ui.painter_at(resp.rect);
                for (label, (end, color)) in ["X", "Y", "Z"].into_iter().zip(axes) {
                    let point = egui::pos2(
                        resp.rect.left() + end[0] * resp.rect.width() / width as f32,
                        resp.rect.top() + end[1] * resp.rect.height() / height as f32,
                    );
                    let point = point.clamp(
                        resp.rect.min + egui::vec2(4.0, 4.0),
                        resp.rect.max - egui::vec2(4.0, 4.0),
                    );
                    painter.text(
                        point,
                        egui::Align2::CENTER_BOTTOM,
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
}
