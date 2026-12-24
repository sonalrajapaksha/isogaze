use super::chrome::{panel_palette, ui_control};
use super::slice_handle::SliceHandleEvent;
use super::wording;
use super::*;
use crate::design::{Calibration, ControlKind, Metrics, Theme, TrustState, paint_trust_row};

impl DesktopTabViewer<'_> {
    pub(super) fn ui_viewport(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let palette = panel_palette(ui);

        let has_sampled_range = self
            .render_snapshot
            .is_some_and(|snap| snap.visible_color_range_is_sampled());
        let has_stats_notice = self
            .render_snapshot
            .and_then(|snapshot| snapshot.field_stats.as_ref())
            .is_some_and(|stats| stats.is_constant || stats.non_finite_count > 0);

        if has_sampled_range || has_stats_notice {
            ui.horizontal_wrapped(|ui| {
                if has_sampled_range {
                    ui.weak("Visible range (preview)");
                }
                if let Some(stats) = self
                    .render_snapshot
                    .and_then(|snapshot| snapshot.field_stats.as_ref())
                {
                    if stats.is_constant {
                        ui.colored_label(palette.caution, "Constant field");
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
                    snapshot,
                    project_on_texture(self.camera, snapshot, tex.size, resp.rect),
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
                && resp.rect.width() >= 248.0
                && resp.rect.height() >= 140.0
            {
                let is_log = snap.color_domain.log;
                let legend_h = if is_log { 86.0 } else { 72.0 };
                let trust_h = Metrics::CONTROL;
                let total_h = legend_h + trust_h;
                let box_w = 224.0;
                let origin = resp.rect.right_bottom() - egui::vec2(box_w + 12.0, total_h + 12.0);
                let box_rect = egui::Rect::from_min_size(origin, egui::vec2(box_w, total_h));
                let painter = ui.painter_at(resp.rect);
                painter.rect(
                    box_rect,
                    Metrics::CORNER,
                    palette.panel,
                    egui::Stroke::new(1.0, palette.divider),
                    egui::StrokeKind::Inside,
                );
                let left = origin.x + 12.0;
                let width = box_w - 24.0;
                let mut title_font = egui::TextStyle::Body.resolve(ui.style());
                title_font.size = Metrics::BODY;
                let small_font = egui::TextStyle::Small.resolve(ui.style());
                let field_title = wording::field_display_label(
                    &snap.dataset,
                    stats.association,
                    &stats.field_name,
                );
                painter.text(
                    origin + egui::vec2(12.0, 8.0),
                    egui::Align2::LEFT_TOP,
                    &field_title,
                    title_font,
                    palette.ink,
                );
                let bar_y = if is_log {
                    painter.text(
                        origin + egui::vec2(12.0, 24.0),
                        egui::Align2::LEFT_TOP,
                        "Log scale",
                        small_font.clone(),
                        palette.secondary,
                    );
                    origin.y + 42.0
                } else {
                    origin.y + 28.0
                };
                let bar_rect =
                    egui::Rect::from_min_size(egui::pos2(left, bar_y), egui::vec2(width, 8.0));
                for index in 0..32 {
                    let t = index as f64 / 31.0;
                    let rgb = snap.scalar_color(snap.color_domain.value(t));
                    let start = left + width * index as f32 / 32.0;
                    painter.rect_filled(
                        egui::Rect::from_min_size(
                            egui::pos2(start, bar_rect.top()),
                            egui::vec2(width / 32.0 + 0.5, bar_rect.height()),
                        ),
                        0.0,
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
                    egui::pos2(left, bar_rect.bottom() + 2.0),
                    egui::vec2(width, 28.0),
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
                    small_font,
                );

                let legend_hover_rect =
                    egui::Rect::from_min_size(origin, egui::vec2(box_w, legend_h));
                let has_both = snap
                    .dataset
                    .field(Association::Point, &stats.field_name)
                    .is_some()
                    && snap
                        .dataset
                        .field(Association::Cell, &stats.field_name)
                        .is_some();
                let hover = if has_both {
                    format!(
                        "{field_title}\nRange: {} to {}\n{}",
                        crate::review_text::number(min),
                        crate::review_text::number(max),
                        wording::association_note(stats.association),
                    )
                } else {
                    format!(
                        "{field_title}\nRange: {} to {}",
                        crate::review_text::number(min),
                        crate::review_text::number(max),
                    )
                };
                ui.interact(
                    legend_hover_rect,
                    ui.scope_id().with("viewport_legend_hover"),
                    egui::Sense::hover(),
                )
                .on_hover_text(hover);

                let trust_rect = egui::Rect::from_min_size(
                    egui::pos2(box_rect.left() + 1.0, box_rect.top() + legend_h),
                    egui::vec2(box_rect.width() - 2.0, trust_h - 1.0),
                );
                let trust_state = self.viewport_trust_state();
                if paint_trust_row(ui, trust_rect, trust_state, palette).clicked() {
                    self.actions.open_evidence = true;
                }
            }
            self.ui_view_notes(ui, resp.rect);

            if let Some(marker) = self.focus_marker.as_ref()
                && let Some(snapshot) = self.render_snapshot
                && let Some(position) =
                    project_on_texture(self.camera, snapshot, tex.size, resp.rect)(marker.position)
            {
                let painter = ui.painter_at(resp.rect);
                painter.circle_stroke(position, 8.0, (2.0, palette.accent));
                painter.circle_filled(position, 2.5, palette.accent);
                let font = egui::TextStyle::Small.resolve(ui.style());
                let galley = painter.layout_no_wrap(marker.label.clone(), font, palette.ink);
                let pill_min = position + egui::vec2(12.0, -galley.size().y * 0.5 - 3.0);
                let pill =
                    egui::Rect::from_min_size(pill_min, galley.size() + egui::vec2(10.0, 6.0));
                painter.rect_filled(pill, 3.0, palette.panel);
                painter.rect_stroke(pill, 3.0, (1.0, palette.accent), egui::StrokeKind::Inside);
                painter.galley(pill_min + egui::vec2(5.0, 3.0), galley, palette.ink);
                let dismiss = ui.interact(
                    pill,
                    ui.scope_id().with("dismiss key result marker"),
                    egui::Sense::click(),
                );
                label_accesskit_node(ctx, dismiss.id, "Dismiss key result marker");
                if dismiss.on_hover_text("Dismiss key result marker").clicked() {
                    *self.focus_marker = None;
                }
            }

            if let Some(world) = self
                .chart_panel
                .marker(self.source_path, self.active_dataset)
                && let Some(snapshot) = self.render_snapshot
                && let Some(position) =
                    project_on_texture(self.camera, snapshot, tex.size, resp.rect)(world)
            {
                let painter = ui.painter_at(resp.rect);
                painter.circle_stroke(position, 7.0, (5.0, palette.panel));
                painter.circle_stroke(position, 7.0, (2.0, palette.ink));
            }
            if let Some(snapshot) = self.render_snapshot {
                self.paint_steady_particles(
                    ui,
                    resp.rect,
                    project_on_texture(self.camera, snapshot, tex.size, resp.rect),
                );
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
                let font = egui::TextStyle::Small.resolve(ui.style());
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
            let palette = panel_palette(ui);
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    if let Some((note, is_err)) = empty_viewport_note(
                        self.picture_state.as_ref(),
                        self.active_dataset.is_some(),
                    ) {
                        ui.add_space(ui.available_height() * 0.35);
                        if is_err {
                            ui.colored_label(palette.fault, note);
                        } else {
                            ui.label(note);
                        }
                        if let Some(label) = picture_retry_label(self.picture_state.as_ref())
                            && ui_control(ui, label, ControlKind::Primary, true).clicked()
                        {
                            self.actions.rebuild_snapshot = true;
                        }
                    } else if let Some(error) = self.open_error {
                        ui.add_space(ui.available_height() * 0.30);
                        egui::Frame::new()
                            .fill(palette.panel)
                            .stroke(egui::Stroke::new(1.0, palette.divider))
                            .corner_radius(Metrics::CORNER)
                            .inner_margin(egui::Margin::symmetric(18, 14))
                            .show(ui, |ui| {
                                ui.set_max_width(440.0);
                                ui.colored_label(
                                    palette.fault,
                                    egui::RichText::new(&error.summary)
                                        .size(Metrics::HEADING)
                                        .strong(),
                                );
                                ui.add_space(6.0);
                                ui.colored_label(palette.secondary, &error.guidance);
                                if error.detail != error.guidance {
                                    ui.add_space(6.0);
                                    ui.collapsing("Technical detail", |ui| {
                                        ui.colored_label(
                                            palette.secondary,
                                            egui::RichText::new(&error.detail).small(),
                                        );
                                    });
                                }
                            });
                        ui.add_space(Metrics::GAP * 2.0);
                        if self.can_retry_open
                            && ui_control(ui, "Try again", ControlKind::Primary, true).clicked()
                        {
                            self.actions.retry_open = true;
                        }
                        let open_style = if self.can_retry_open {
                            ControlKind::Quiet
                        } else {
                            ControlKind::Primary
                        };
                        if ui_control(ui, "Open…", open_style, true).clicked() {
                            self.actions.open_modal = true;
                        }
                    } else {
                        ui.add_space(ui.available_height() * 0.35);
                        ui.label("Open a simulation result or project to view it in 3D.");
                        ui.add_space(Metrics::GAP);
                        if ui_control(ui, "Open…", ControlKind::Primary, true).clicked() {
                            self.actions.open_modal = true;
                        }
                    }
                });
            });
        }
    }

    fn viewport_trust_state(&self) -> TrustState<'_> {
        trust_state_for_verification(
            self.showing_last_completed,
            verification_for_view(self.verification_panel, self.shown_project),
        )
    }
}

pub(super) fn empty_viewport_note(
    picture_state: Option<&super::picture_work::PictureState>,
    has_dataset: bool,
) -> Option<(String, bool)> {
    if let Some(note) = picture_state.and_then(super::picture_work::PictureState::note) {
        return Some(note);
    }
    has_dataset.then(|| ("Preparing 3D view…".to_owned(), false))
}

pub(super) fn picture_retry_label(
    state: Option<&super::picture_work::PictureState>,
) -> Option<&'static str> {
    use super::picture_work::PictureState;
    match state? {
        PictureState::Failed(_) => Some("Try again"),
        PictureState::Simplified => Some("Try full picture"),
        PictureState::Stopped => Some("Prepare picture"),
        PictureState::Preparing { .. } => None,
    }
}

pub(super) fn verification_for_view<'a>(
    panel: &'a crate::verification_panel::VerificationPanelState,
    project: Option<&Path>,
) -> Option<&'a crate::verification_panel::ShownReport> {
    let project = project?;
    (panel.project_path.as_deref() == Some(project))
        .then_some(panel.shown.as_ref())
        .flatten()
}

pub(super) fn project_on_texture(
    camera: &Camera,
    snapshot: &RenderSnapshot,
    texture_size: [usize; 2],
    rect: egui::Rect,
) -> impl Fn([f64; 3]) -> Option<egui::Pos2> {
    let size = texture_size.map(|side| side.max(1) as f32);
    let project = crate::render::world_projection(camera, snapshot, size);
    let scale = egui::vec2(rect.width() / size[0], rect.height() / size[1]);
    move |world| {
        let [x, y] = project(world)?;
        Some(rect.min + egui::vec2(x * scale.x, y * scale.y))
    }
}

pub(super) fn trust_state_for_verification(
    showing_last_completed: bool,
    shown: Option<&crate::verification_panel::ShownReport>,
) -> TrustState<'_> {
    if showing_last_completed {
        return TrustState::OutOfDate("last completed run");
    }
    let Some(shown) = shown else {
        return TrustState::NotChecked("");
    };
    match (&shown.currency, &shown.report) {
        (isogaze_pipeline::ResultCurrency::Current, Ok(report)) => match report.verdict {
            isogaze_verify::Verdict::Pass
                if isogaze_pipeline::ResultStanding::of_report(report).experimental =>
            {
                TrustState::CheckedExperimental
            }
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
        (isogaze_pipeline::ResultCurrency::NoPipeline, _) => TrustState::NotChecked("no pipeline"),
        (_, Err(_)) => TrustState::NotChecked("report unreadable"),
    }
}

#[cfg(test)]
mod trust_tests {
    use super::*;
    use isogaze_verify::{Coverage, ResultIdentity, ResultKind, SolverProvenance};

    #[test]
    fn a_failed_or_simplified_picture_can_be_retried() {
        use super::super::picture_work::PictureState;
        let failed = PictureState::Failed("Not enough memory.".into());
        assert_eq!(picture_retry_label(Some(&failed)), Some("Try again"));
        assert_eq!(
            picture_retry_label(Some(&PictureState::Simplified)),
            Some("Try full picture")
        );
        assert_eq!(
            picture_retry_label(Some(&PictureState::Stopped)),
            Some("Prepare picture")
        );
    }

    fn sample_report(verdict: isogaze_verify::Verdict) -> isogaze_verify::VerificationReport {
        isogaze_verify::VerificationReport {
            schema_version: 1,
            kind: ResultKind::SimpleFoamLaminarDuct,
            result: ResultIdentity {
                id: "test".into(),
                source_sha256: "0".repeat(64),
                source_generation: 1,
                supporting_sha256: Default::default(),
            },
            provenance: SolverProvenance {
                case_id: "demo".into(),
                solver_version: "1".into(),
            },
            verdict,
            checks: vec![],
            coverage: Coverage {
                not_applicable_checks: vec![],
                limitations: vec![],
            },
            plots: vec![],
            mesh_quality_override: None,
            capability: None,
        }
    }

    #[test]
    fn review_4_an_unrelated_result_does_not_inherit_a_passing_report() {
        let mut panel = crate::verification_panel::VerificationPanelState::default();
        let project = PathBuf::from("checked.json");
        panel.apply_report(
            project.clone(),
            Ok(sample_report(isogaze_verify::Verdict::Pass)),
            isogaze_pipeline::ResultCurrency::Current,
        );
        assert!(verification_for_view(&panel, Some(&project)).is_some());
        assert!(verification_for_view(&panel, None).is_none());
        assert!(verification_for_view(&panel, Some(Path::new("unrelated.json"))).is_none());
    }

    #[test]
    fn review_28_overlays_follow_the_stretched_software_texture() {
        let app = crate::app::inside::tests::opened("f-cube.vtu");
        let snapshot = app.render_snapshot.as_ref().unwrap();
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(1600.0, 700.0));
        let point = [0.1, 0.75, 0.8];
        let [x, y] =
            crate::render::world_projection(&app.camera, snapshot, [560., 400.])(point).unwrap();
        let expected = rect.min + egui::vec2(x * rect.width() / 560.0, y * rect.height() / 400.0);
        let projected = project_on_texture(&app.camera, snapshot, [560, 400], rect)(point).unwrap();
        assert!(
            projected.distance(expected) < 0.001,
            "{projected:?} versus {expected:?}"
        );
    }

    #[test]
    fn filter_edits_do_not_change_trust_state_but_a_changed_case_does() {
        let proven = isogaze_pipeline::RegisteredCapability::find("linear-static-solid")
            .unwrap()
            .evidence()
            .cases
            .iter()
            .find(|case| case.name == "square-steel-beam")
            .unwrap();
        let mut report = sample_report(isogaze_verify::Verdict::Pass);
        let mut shown = |capability| {
            report.capability = capability;
            crate::verification_panel::ShownReport {
                currency: isogaze_pipeline::ResultCurrency::Current,
                report: Ok(report.clone()),
            }
        };
        let unknown = shown(None);
        assert_eq!(
            trust_state_for_verification(false, Some(&unknown)),
            TrustState::CheckedExperimental
        );
        let verified = shown(Some(isogaze_verify::CapabilityUse {
            capability: "linear-static-solid".into(),
            engine: proven.engine.clone(),
            conditions: proven.conditions.clone().unwrap(),
            outputs: Default::default(),
        }));
        assert_eq!(
            trust_state_for_verification(false, Some(&verified)),
            TrustState::CheckedCurrent
        );
        let stale_case = Some(crate::verification_panel::ShownReport {
            currency: isogaze_pipeline::ResultCurrency::OutOfDate("the inlet speed changed".into()),
            report: Ok(sample_report(isogaze_verify::Verdict::Pass)),
        });
        assert_eq!(
            trust_state_for_verification(false, stale_case.as_ref()),
            TrustState::OutOfDate("the inlet speed changed")
        );
    }

    #[test]
    fn empty_viewport_shows_preparing_or_failure_instead_of_open_prompt() {
        assert_eq!(empty_viewport_note(None, false), None);
        assert_eq!(
            empty_viewport_note(None, true),
            Some(("Preparing 3D view…".to_owned(), false))
        );
        let failed = super::picture_work::PictureState::Failed("memory budget exceeded".into());
        assert_eq!(
            empty_viewport_note(Some(&failed), true),
            Some((
                "The picture was not updated: memory budget exceeded".to_owned(),
                true
            ))
        );
    }
}
