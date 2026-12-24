use eframe::egui::{
    self, Align2, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::{Icon, Metrics, Palette, focus_ring, paint_icon};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustState<'a> {
    CheckedCurrent,
    CheckedExperimental,
    CheckedWithWarnings(&'a str),
    NotChecked(&'a str),
    OutOfDate(&'a str),
    Failed(&'a str),
}

impl<'a> TrustState<'a> {
    pub fn summary(self) -> String {
        match self {
            Self::CheckedCurrent => "Checked, up to date".to_owned(),
            Self::CheckedExperimental => "Checked, experimental method".to_owned(),
            Self::CheckedWithWarnings("") => "Checked, with warnings".to_owned(),
            Self::CheckedWithWarnings(reason) => format!("Checked, with warnings: {reason}"),
            Self::NotChecked("") => "Not checked".to_owned(),
            Self::NotChecked(reason) => format!("Not checked: {reason}"),
            Self::OutOfDate("") => "Out of date".to_owned(),
            Self::OutOfDate(reason) => format!("Out of date: {reason}"),
            Self::Failed("") => "Check failed".to_owned(),
            Self::Failed(reason) => format!("Check failed: {reason}"),
        }
    }

    pub const fn icon(self) -> Icon {
        match self {
            Self::CheckedCurrent => Icon::Check,
            Self::CheckedExperimental | Self::CheckedWithWarnings(_) | Self::OutOfDate(_) => {
                Icon::Warning
            }
            Self::NotChecked(_) => Icon::Info,
            Self::Failed(_) => Icon::Error,
        }
    }

    pub const fn tone_color(self, colors: Palette) -> Color32 {
        match self {
            Self::CheckedCurrent => colors.pass,
            Self::CheckedExperimental | Self::CheckedWithWarnings(_) | Self::OutOfDate(_) => {
                colors.caution
            }
            Self::NotChecked(_) => colors.secondary,
            Self::Failed(_) => colors.fault,
        }
    }
}

pub fn paint_trust_row(
    ui: &mut Ui,
    rect: Rect,
    state: TrustState<'_>,
    colors: Palette,
) -> Response {
    let text = state.summary();
    let font = egui::TextStyle::Small.resolve(ui.style());
    let icon_size = 13.0;
    let pad_x = 12.0;
    let icon_gap = 6.0;
    let max_text_width = (rect.width() - pad_x * 2.0 - icon_size - icon_gap).max(40.0);
    let galley = ui
        .painter()
        .layout(text.clone(), font, colors.ink, max_text_width);
    let response = ui.interact(
        rect,
        ui.scope_id().with("viewport_trust_line"),
        Sense::click(),
    );
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, 0.0, colors.pressed);
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, colors.hover);
    }
    painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, colors.divider));
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y),
        Vec2::splat(icon_size),
    );
    paint_icon(painter, icon_rect, state.icon(), state.tone_color(colors));
    let text_pos = pos2(
        icon_rect.right() + icon_gap,
        rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, colors.ink);
    let accessible = format!("Result status: {text}. Click to inspect evidence.");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &accessible));
    focus_ring(ui, &response, colors);
    response
        .clone()
        .on_hover_text("Click to inspect mesh, solver, residuals, and verification evidence.");
    response
}

pub fn paint_trust_line(
    ui: &mut Ui,
    anchor_right_bottom: Pos2,
    max_width: f32,
    state: TrustState<'_>,
    colors: Palette,
) -> Response {
    let text = state.summary();
    let font = egui::TextStyle::Small.resolve(ui.style());
    let icon_size = 14.0;
    let pad_x = 10.0;
    let icon_gap = 6.0;
    let max_text_width = (max_width - pad_x * 2.0 - icon_size - icon_gap).max(40.0);
    let galley = ui
        .painter()
        .layout(text.clone(), font, colors.ink, max_text_width);
    let width = (pad_x * 2.0 + icon_size + icon_gap + galley.size().x).min(max_width.max(64.0));
    let height = (galley.size().y + 10.0).max(Metrics::CONTROL);
    let rect = Rect::from_min_size(
        pos2(
            anchor_right_bottom.x - width,
            anchor_right_bottom.y - height,
        ),
        vec2(width, height),
    );
    let response = ui.interact(
        rect,
        ui.scope_id().with("viewport_trust_line"),
        Sense::click(),
    );
    let fill = if response.is_pointer_button_down_on() {
        colors.pressed
    } else if response.hovered() {
        colors.hover
    } else {
        colors.panel
    };
    let stroke_color = if response.hovered() {
        colors.edge
    } else {
        colors.divider
    };
    let painter = ui.painter();
    painter.rect(
        rect,
        Metrics::CORNER,
        fill,
        Stroke::new(1.0, stroke_color),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y),
        Vec2::splat(icon_size),
    );
    paint_icon(painter, icon_rect, state.icon(), state.tone_color(colors));
    let text_pos = pos2(
        icon_rect.right() + icon_gap,
        rect.center().y - galley.size().y * 0.5,
    );
    painter.galley(text_pos, galley, colors.ink);
    let accessible = format!("Result status: {text}. Click to inspect evidence.");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &accessible));
    focus_ring(ui, &response, colors);
    response
        .clone()
        .on_hover_text("Click to inspect mesh, solver, residuals, and verification evidence.");
    response
}

pub struct HandleVisual<'a> {
    pub id: egui::Id,
    pub center: Pos2,
    pub axis_dir: Vec2,
    pub label: &'a str,
    pub active: bool,
    pub preview: bool,
}

pub fn paint_viewport_handle(ui: &mut Ui, visual: HandleVisual<'_>, colors: Palette) -> Response {
    let hit_rect = Rect::from_center_size(visual.center, Vec2::splat(Metrics::CONTROL));
    let response = ui.interact(hit_rect, visual.id, Sense::click_and_drag());
    let highlighted = visual.active || response.hovered() || response.dragged();
    let painter = ui.painter();
    let dir = if visual.axis_dir.length_sq() > 1e-6 {
        visual.axis_dir.normalized()
    } else {
        vec2(1.0, 0.0)
    };
    let ring_color = if highlighted {
        colors.accent
    } else {
        colors.edge
    };
    let stem = 12.0;
    painter.line_segment(
        [visual.center - dir * stem, visual.center + dir * stem],
        Stroke::new(1.0, ring_color),
    );
    painter.circle_filled(visual.center, 4.5, colors.field);
    painter.circle_stroke(visual.center, 4.5, Stroke::new(1.5, ring_color));
    painter.circle_filled(visual.center, 1.5, ring_color);

    if !visual.label.is_empty() {
        let font = egui::TextStyle::Small.resolve(ui.style());
        let readout = if visual.preview {
            format!("{} · Preview", visual.label)
        } else {
            visual.label.to_owned()
        };
        let galley = painter.layout_no_wrap(readout.clone(), font.clone(), colors.ink);
        let tag_pos = visual.center + vec2(12.0, -galley.size().y * 0.5 - 3.0);
        let tag_rect = Rect::from_min_size(tag_pos, galley.size() + vec2(10.0, 6.0));
        painter.rect(
            tag_rect,
            Metrics::CORNER,
            colors.panel,
            Stroke::new(
                1.0,
                if highlighted {
                    colors.accent
                } else {
                    colors.divider
                },
            ),
            StrokeKind::Inside,
        );
        painter.text(
            tag_rect.center(),
            Align2::CENTER_CENTER,
            readout,
            font,
            if visual.preview {
                colors.caution
            } else {
                colors.ink
            },
        );
    }

    let accessible = if visual.label.is_empty() {
        "3D handle".to_owned()
    } else {
        format!("3D handle: {}", visual.label)
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, &accessible));
    focus_ring(ui, &response, colors);
    response
}

pub const BUSY_SHOW_DELAY_MS: u64 = 300;

#[derive(Clone, Copy, Debug)]
pub struct BusyNotice<'a> {
    pub label: &'a str,
    pub elapsed_ms: u64,
    pub progress: Option<f32>,
    pub cancellable: bool,
}

pub fn format_cell_count(cells: usize) -> String {
    if cells >= 1_000_000 {
        format!("{:.1} million cells", cells as f64 / 1_000_000.0)
    } else if cells >= 1_000 {
        format!("{:.1} thousand cells", cells as f64 / 1_000.0)
    } else {
        format!("{cells} cells")
    }
}

pub fn paint_busy_line(
    ui: &mut Ui,
    anchor_left_bottom: Pos2,
    max_width: f32,
    notice: BusyNotice<'_>,
    colors: Palette,
) -> Option<Response> {
    if notice.elapsed_ms < BUSY_SHOW_DELAY_MS {
        return None;
    }
    let font = egui::TextStyle::Small.resolve(ui.style());
    let label_text = match notice.progress {
        Some(p) => format!("{} ({:.0}%)", notice.label, p.clamp(0.0, 1.0) * 100.0),
        None => notice.label.to_owned(),
    };
    let cancel_w = if notice.cancellable { 54.0 } else { 0.0 };
    let pad_x = 10.0;
    let max_text_w = (max_width - pad_x * 2.0 - cancel_w - 8.0).max(60.0);
    let galley = ui
        .painter()
        .layout(label_text.clone(), font.clone(), colors.ink, max_text_w);
    let width = (pad_x * 2.0
        + galley.size().x
        + if notice.cancellable {
            cancel_w + 8.0
        } else {
            0.0
        })
    .min(max_width.max(100.0));
    let height = (galley.size().y + 12.0).max(Metrics::CONTROL);
    let rect = Rect::from_min_size(
        pos2(anchor_left_bottom.x, anchor_left_bottom.y - height),
        vec2(width, height),
    );
    let painter = ui.painter();
    painter.rect(
        rect,
        Metrics::CORNER,
        colors.panel,
        Stroke::new(1.0, colors.divider),
        StrokeKind::Inside,
    );
    painter.galley(
        pos2(rect.left() + pad_x, rect.center().y - galley.size().y * 0.5),
        galley,
        colors.ink,
    );
    if let Some(progress) = notice.progress {
        let frac = progress.clamp(0.0, 1.0);
        let bar = Rect::from_min_size(
            pos2(rect.left() + 1.0, rect.bottom() - 3.0),
            vec2((rect.width() - 2.0) * frac, 2.0),
        );
        painter.rect_filled(bar, 0.0, colors.accent);
    }
    if notice.cancellable {
        let btn_rect = Rect::from_min_size(
            pos2(rect.right() - cancel_w - 4.0, rect.top() + 3.0),
            vec2(cancel_w, height - 6.0),
        );
        let resp = ui.interact(
            btn_rect,
            ui.scope_id().with("viewport_busy_cancel"),
            Sense::click(),
        );
        if resp.is_pointer_button_down_on() {
            painter.rect_filled(btn_rect, 3.0, colors.pressed);
        } else if resp.hovered() {
            painter.rect_filled(btn_rect, 3.0, colors.hover);
        }
        painter.text(
            btn_rect.center(),
            Align2::CENTER_CENTER,
            "Cancel",
            font,
            colors.ink,
        );
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Cancel {label_text}"))
        });
        focus_ring(ui, &resp, colors);
        return Some(resp);
    }
    let resp = ui.interact(
        rect,
        ui.scope_id().with("viewport_busy_line"),
        Sense::hover(),
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label_text));
    Some(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn busy_line_suppresses_brief_work_and_formats_millions() {
        assert_eq!(format_cell_count(5_000_000), "5.0 million cells");
        assert_eq!(format_cell_count(12_400), "12.4 thousand cells");
        assert_eq!(format_cell_count(840), "840 cells");
        let ctx = egui::Context::default();
        let theme = super::super::Theme::Light;
        theme.install(&ctx, &super::super::FontSet::default());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let brief = paint_busy_line(
                ui,
                pos2(12.0, 300.0),
                280.0,
                BusyNotice {
                    label: "Preparing 5.0 million cells",
                    elapsed_ms: 150,
                    progress: Some(0.2),
                    cancellable: true,
                },
                theme.palette(),
            );
            assert!(brief.is_none());
            let shown = paint_busy_line(
                ui,
                pos2(12.0, 300.0),
                280.0,
                BusyNotice {
                    label: "Preparing 5.0 million cells",
                    elapsed_ms: 450,
                    progress: Some(0.45),
                    cancellable: true,
                },
                theme.palette(),
            );
            assert!(shown.is_some());
        });
        output.textures_delta.clear();
    }

    #[test]
    fn trust_line_never_overstates_evidence_and_is_clickable() {
        assert_eq!(TrustState::CheckedCurrent.summary(), "Checked, up to date");
        assert_eq!(TrustState::NotChecked("").summary(), "Not checked");
        assert_eq!(
            TrustState::OutOfDate("the inlet speed changed").summary(),
            "Out of date: the inlet speed changed"
        );
        let ctx = egui::Context::default();
        let theme = super::super::Theme::Light;
        theme.install(&ctx, &super::super::FontSet::default());
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let resp = paint_trust_line(
                ui,
                pos2(400.0, 300.0),
                260.0,
                TrustState::NotChecked("no verification report"),
                theme.palette(),
            );
            assert!(resp.rect.height() >= Metrics::CONTROL);
            let handle = paint_viewport_handle(
                ui,
                HandleVisual {
                    id: ui.scope_id().with("slice_handle"),
                    center: pos2(160.0, 120.0),
                    axis_dir: vec2(1.0, 0.0),
                    label: "x = 0.050 m",
                    active: true,
                    preview: true,
                },
                theme.palette(),
            );
            assert!(handle.rect.width() >= Metrics::CONTROL);
            assert!(handle.rect.height() >= Metrics::CONTROL);
        });
        output.textures_delta.clear();
        let update = output
            .platform_output
            .accesskit_update
            .expect("accesskit enabled");
        assert!(update.nodes.iter().any(|(_, node)| {
            node.label()
                .is_some_and(|label| label.contains("Not checked: no verification report"))
        }));
        assert!(update.nodes.iter().any(|(_, node)| {
            node.label()
                .is_some_and(|label| label.contains("x = 0.050 m"))
        }));
    }
}
