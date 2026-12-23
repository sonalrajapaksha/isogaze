use super::chrome::{panel_palette, ui_control};
use super::slice_handle::SliceHandleEvent;
use super::wording;
use super::*;
use crate::design::{Calibration, ControlKind, Metrics};

impl DesktopTabViewer<'_> {
    pub(super) fn ui_viewport(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = panel_palette(ui);

        let has_temporal_flow = self
            .time_series
            .is_some_and(|series| series.frames.len() > 1);
        let has_sampled_range = self
            .render_snapshot
            .is_some_and(|snap| snap.visible_color_range_is_sampled());
        let has_stats_notice = self
            .render_snapshot
            .and_then(|snapshot| snapshot.field_stats.as_ref())
            .is_some_and(|stats| stats.is_constant || stats.non_finite_count > 0);

        if has_temporal_flow || has_sampled_range || has_stats_notice {
            ui.horizontal_wrapped(|ui| {
                if has_temporal_flow {
                    self.ui_temporal_flow(ui);
                }
                if has_sampled_range {
                    ui.weak("Visible range (preview)");
                }
                if let Some(stats) = self
                    .render_snapshot
                    .and_then(|snapshot| snapshot.field_stats.as_ref())
                {
                    if stats.is_constant {
                        ui.colored_label(palette.accent, "Constant field");
                    }
                    if stats.non_finite_count > 0 {
                        ui.colored_label(
                            palette.fault,
                            format!("{} non-finite values", stats.non_finite_count),
                        );
                    }
                }
            });
        }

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

            let slice_event = if let Some(snapshot) = self.render_snapshot {
                self.slice_drag.interact_and_paint(
                    ui,
                    resp.rect,
                    *self.camera,
                    snapshot,
                    self.outline,
                    palette,
                )
            } else {
                SliceHandleEvent::None
            };
            match slice_event {
                SliceHandleEvent::None => {}
                SliceHandleEvent::DraggingPreview => {
                    self.actions.run_quality = Some(RenderQuality::Preview);
                }
                SliceHandleEvent::CommittedExact => {
                    self.actions.run_quality = Some(RenderQuality::Exact);
                }
            }

            if let Some(snap) = self.render_snapshot
                && let Some(stats) = &snap.field_stats
                && resp.rect.width() >= 240.0
                && resp.rect.height() >= 120.0
            {
                let origin = resp.rect.right_bottom() - egui::vec2(228.0, 86.0);
                let box_rect = egui::Rect::from_min_size(origin, egui::vec2(214.0, 72.0));
                let painter = ui.painter_at(resp.rect);
                painter.rect_filled(box_rect, 3.0, palette.panel);
                painter.rect_stroke(
                    box_rect,
                    3.0,
                    (1.0, palette.divider),
                    egui::StrokeKind::Inside,
                );
                let left = origin.x + 10.0;
                let width = 194.0;
                let mut font = egui::TextStyle::Monospace.resolve(ui.style());
                font.size = 11.5;
                let title_font = egui::TextStyle::Body.resolve(ui.style());
                let field_title = wording::field_display_name(&stats.field_name);
                painter.text(
                    origin + egui::vec2(10.0, 4.0),
                    egui::Align2::LEFT_TOP,
                    &field_title,
                    title_font,
                    palette.ink,
                );
                let scale_note = if snap.color_domain.log {
                    "Log scale"
                } else {
                    match stats.association {
                        Association::Point => "Point values",
                        Association::Cell => "Cell values",
                    }
                };
                painter.text(
                    origin + egui::vec2(10.0, 20.0),
                    egui::Align2::LEFT_TOP,
                    scale_note,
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
                            egui::vec2(width / 24.0 + 0.5, 7.0),
                        ),
                        0.0,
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
                let labels = [wording::format_number(min), wording::format_number(max)];
                Calibration::new(
                    1,
                    10,
                    pick.filter(|_| min < max)
                        .map(|value| snap.color_domain.fraction(value) as f32)
                        .unwrap_or(f32::NAN),
                )
                .paint(&painter, axis, palette, &[&labels[0], &labels[1]], font);
            }

            if let Some(marker) = self.focus_marker.as_ref()
                && let Some(snapshot) = self.render_snapshot
                && let Some([x, y]) = crate::render::world_projection(
                    self.camera,
                    snapshot,
                    [resp.rect.width(), resp.rect.height()],
                )(marker.position)
            {
                let position = resp.rect.min + egui::vec2(x, y);
                let painter = ui.painter_at(resp.rect);
                painter.circle_stroke(position, 8.0, (2.0, palette.accent));
                painter.circle_filled(position, 2.5, palette.accent);
                let font = egui::TextStyle::Small.resolve(ui.style());
                let galley = painter.layout_no_wrap(marker.label.clone(), font, palette.ink);
                let pill_min = position + egui::vec2(12.0, -galley.size().y * 0.5 - 3.0);
                let pill = egui::Rect::from_min_size(
                    pill_min,
                    galley.size() + egui::vec2(10.0, 6.0),
                );
                painter.rect_filled(pill, 3.0, palette.panel);
                painter.rect_stroke(pill, 3.0, (1.0, palette.accent), egui::StrokeKind::Inside);
                painter.galley(pill_min + egui::vec2(5.0, 3.0), galley, palette.ink);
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

            if !self.slice_drag.is_dragging() && resp.dragged() {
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
            if !self.slice_drag.is_dragging()
                && resp.clicked()
                && let Some(pos) = resp.interact_pointer_pos()
            {
                let rect = resp.rect;
                let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 0.999);
                let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 0.999);
                self.actions.pick_position = Some([u, v]);
            }
        } else {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.35);
                    ui.label("Open a simulation result or project to view it in 3D.");
                    ui.add_space(Metrics::GAP);
                    if ui_control(ui, "Open…", ControlKind::Primary, true).clicked() {
                        self.actions.open_modal = true;
                    }
                });
            });
        }
    }
}
