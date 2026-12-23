use eframe::egui::{
    self, Align2, Color32, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use super::{Icon, Metrics, Palette, focus_ring, paint_icon};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrustState<'a> {
    CheckedCurrent,
    CheckedWithWarnings(&'a str),
    NotChecked(&'a str),
    OutOfDate(&'a str),
    Failed(&'a str),
}

impl<'a> TrustState<'a> {
    pub fn summary(self) -> String {
        match self {
            Self::CheckedCurrent => "Checked, up to date".to_owned(),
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
            Self::CheckedWithWarnings(_) | Self::OutOfDate(_) => Icon::Warning,
            Self::NotChecked(_) => Icon::Info,
            Self::Failed(_) => Icon::Error,
        }
    }

    pub const fn tone_color(self, colors: Palette) -> Color32 {
        match self {
            Self::CheckedCurrent => colors.pass,
            Self::CheckedWithWarnings(_) | Self::OutOfDate(_) => colors.caution,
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

#[cfg(test)]
mod tests {
    use super::*;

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
