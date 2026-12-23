use eframe::egui::{
    self, Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    Ui, Vec2, pos2, vec2,
};

use super::{ControlKind, ControlState, Metrics, Palette, focus_ring};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Slice,
    Contour,
    Clip,
    Streamlines,
    Threshold,
    Warp,
    Calculator,
    Probe,
    Surface,
    Volume,
    FitView,
    ViewIso,
    ViewX,
    ViewY,
    ViewZ,
    Play,
    Pause,
    StepFirst,
    StepBack,
    StepForward,
    StepLast,
    EyeOpen,
    EyeClosed,
    ChevronRight,
    ChevronDown,
    Undo,
    Redo,
    Open,
    Save,
    Export,
    Run,
    Search,
    Settings,
    Close,
    Plus,
    Trash,
    Check,
    Warning,
    Error,
    Info,
}

impl Icon {
    pub const ALL: &'static [Self] = &[
        Self::Slice,
        Self::Contour,
        Self::Clip,
        Self::Streamlines,
        Self::Threshold,
        Self::Warp,
        Self::Calculator,
        Self::Probe,
        Self::Surface,
        Self::Volume,
        Self::FitView,
        Self::ViewIso,
        Self::ViewX,
        Self::ViewY,
        Self::ViewZ,
        Self::Play,
        Self::Pause,
        Self::StepFirst,
        Self::StepBack,
        Self::StepForward,
        Self::StepLast,
        Self::EyeOpen,
        Self::EyeClosed,
        Self::ChevronRight,
        Self::ChevronDown,
        Self::Undo,
        Self::Redo,
        Self::Open,
        Self::Save,
        Self::Export,
        Self::Run,
        Self::Search,
        Self::Settings,
        Self::Close,
        Self::Plus,
        Self::Trash,
        Self::Check,
        Self::Warning,
        Self::Error,
        Self::Info,
    ];

    pub const fn accessible_name(self) -> &'static str {
        match self {
            Self::Slice => "Slice",
            Self::Contour => "Contour",
            Self::Clip => "Clip",
            Self::Streamlines => "Streamlines",
            Self::Threshold => "Threshold",
            Self::Warp => "Warp",
            Self::Calculator => "Calculator",
            Self::Probe => "Probe",
            Self::Surface => "Surface",
            Self::Volume => "Volume",
            Self::FitView => "Fit view",
            Self::ViewIso => "Isometric view",
            Self::ViewX => "X axis view",
            Self::ViewY => "Y axis view",
            Self::ViewZ => "Z axis view",
            Self::Play => "Play",
            Self::Pause => "Pause",
            Self::StepFirst => "First frame",
            Self::StepBack => "Previous frame",
            Self::StepForward => "Next frame",
            Self::StepLast => "Last frame",
            Self::EyeOpen => "Hide item",
            Self::EyeClosed => "Show item",
            Self::ChevronRight => "Expand",
            Self::ChevronDown => "Collapse",
            Self::Undo => "Undo",
            Self::Redo => "Redo",
            Self::Open => "Open",
            Self::Save => "Save",
            Self::Export => "Export",
            Self::Run => "Run",
            Self::Search => "Search",
            Self::Settings => "Settings",
            Self::Close => "Close",
            Self::Plus => "Add",
            Self::Trash => "Remove",
            Self::Check => "Checked",
            Self::Warning => "Warning",
            Self::Error => "Error",
            Self::Info => "Information",
        }
    }
}

pub fn paint_icon(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    let origin = rect.center() - vec2(side * 0.5, side * 0.5);
    let scale = side / 16.0;
    let stroke = Stroke::new(1.5 * scale, color);
    let pt = |x: f32, y: f32| -> Pos2 { pos2(origin.x + x * scale, origin.y + y * scale) };
    let line = |a: (f32, f32), b: (f32, f32)| {
        painter.line_segment([pt(a.0, a.1), pt(b.0, b.1)], stroke);
    };
    let poly = |pts: &[(f32, f32)]| {
        let points = pts.iter().map(|&(x, y)| pt(x, y)).collect();
        painter.add(Shape::line(points, stroke));
    };
    let closed = |pts: &[(f32, f32)]| {
        let mut points: Vec<Pos2> = pts.iter().map(|&(x, y)| pt(x, y)).collect();
        if let Some(&first) = points.first() {
            points.push(first);
        }
        painter.add(Shape::line(points, stroke));
    };

    match icon {
        Icon::Slice => {
            closed(&[(3.0, 4.0), (11.0, 2.0), (13.0, 12.0), (5.0, 14.0)]);
            line((1.5, 11.5), (14.5, 4.5));
        }
        Icon::Contour => {
            painter.circle_stroke(pt(8.0, 8.0), 6.0 * scale, stroke);
            painter.circle_stroke(pt(8.5, 8.0), 3.3 * scale, stroke);
            painter.circle_filled(pt(9.0, 8.0), 1.0 * scale, color);
        }
        Icon::Clip => {
            closed(&[(2.5, 3.0), (8.0, 3.0), (8.0, 13.0), (2.5, 13.0)]);
            line((10.5, 2.0), (10.5, 14.0));
            line((12.5, 4.0), (14.0, 4.0));
            line((12.5, 8.0), (14.0, 8.0));
            line((12.5, 12.0), (14.0, 12.0));
        }
        Icon::Streamlines => {
            poly(&[(2.0, 4.5), (6.0, 3.0), (10.0, 5.5), (14.0, 4.0)]);
            poly(&[(2.0, 8.5), (6.0, 7.0), (10.0, 9.5), (14.0, 8.0)]);
            poly(&[(2.0, 12.5), (6.0, 11.0), (10.0, 13.5), (14.0, 12.0)]);
            poly(&[(12.0, 6.2), (14.0, 8.0), (12.0, 9.8)]);
        }
        Icon::Threshold => {
            line((2.0, 13.0), (14.0, 13.0));
            line((5.0, 3.0), (5.0, 13.0));
            line((11.0, 3.0), (11.0, 13.0));
            painter.rect_filled(
                Rect::from_min_max(pt(5.8, 6.0), pt(10.2, 12.2)),
                0.0,
                color.gamma_multiply(0.35),
            );
            line((5.0, 6.0), (11.0, 6.0));
        }
        Icon::Warp => {
            poly(&[(2.5, 12.0), (6.0, 5.0), (10.0, 5.0), (13.5, 12.0)]);
            poly(&[(2.5, 14.0), (6.0, 10.0), (10.0, 10.0), (13.5, 14.0)]);
            line((8.0, 2.0), (8.0, 8.0));
            poly(&[(6.3, 3.8), (8.0, 2.0), (9.7, 3.8)]);
        }
        Icon::Calculator => {
            closed(&[(3.0, 2.0), (13.0, 2.0), (13.0, 14.0), (3.0, 14.0)]);
            line((5.0, 5.0), (11.0, 5.0));
            line((5.5, 8.5), (7.5, 8.5));
            line((6.5, 7.5), (6.5, 9.5));
            line((9.5, 8.5), (11.0, 8.5));
            line((5.5, 11.5), (11.0, 11.5));
        }
        Icon::Probe => {
            painter.circle_stroke(pt(8.0, 8.0), 4.5 * scale, stroke);
            line((8.0, 1.5), (8.0, 4.5));
            line((8.0, 11.5), (8.0, 14.5));
            line((1.5, 8.0), (4.5, 8.0));
            line((11.5, 8.0), (14.5, 8.0));
            painter.circle_filled(pt(8.0, 8.0), 1.2 * scale, color);
        }
        Icon::Surface => {
            closed(&[(8.0, 2.0), (14.0, 5.5), (8.0, 9.0), (2.0, 5.5)]);
            poly(&[
                (2.0, 5.5),
                (2.0, 10.5),
                (8.0, 14.0),
                (14.0, 10.5),
                (14.0, 5.5),
            ]);
            line((8.0, 9.0), (8.0, 14.0));
        }
        Icon::Volume => {
            closed(&[(8.0, 2.0), (14.0, 5.5), (8.0, 9.0), (2.0, 5.5)]);
            poly(&[
                (2.0, 5.5),
                (2.0, 10.5),
                (8.0, 14.0),
                (14.0, 10.5),
                (14.0, 5.5),
            ]);
            line((8.0, 2.0), (8.0, 14.0));
            line((2.0, 10.5), (8.0, 7.0));
            line((14.0, 10.5), (8.0, 7.0));
        }
        Icon::FitView => {
            poly(&[(2.0, 5.5), (2.0, 2.0), (5.5, 2.0)]);
            poly(&[(10.5, 2.0), (14.0, 2.0), (14.0, 5.5)]);
            poly(&[(14.0, 10.5), (14.0, 14.0), (10.5, 14.0)]);
            poly(&[(5.5, 14.0), (2.0, 14.0), (2.0, 10.5)]);
            painter.rect_stroke(
                Rect::from_min_max(pt(5.5, 5.5), pt(10.5, 10.5)),
                0.0,
                stroke,
                StrokeKind::Middle,
            );
        }
        Icon::ViewIso => {
            closed(&[
                (8.0, 2.0),
                (13.5, 5.0),
                (13.5, 11.0),
                (8.0, 14.0),
                (2.5, 11.0),
                (2.5, 5.0),
            ]);
            line((8.0, 8.0), (8.0, 14.0));
            line((8.0, 8.0), (13.5, 5.0));
            line((8.0, 8.0), (2.5, 5.0));
        }
        Icon::ViewX => {
            line((4.5, 4.0), (11.5, 12.0));
            line((11.5, 4.0), (4.5, 12.0));
        }
        Icon::ViewY => {
            poly(&[(4.5, 4.0), (8.0, 8.5), (11.5, 4.0)]);
            line((8.0, 8.5), (8.0, 13.0));
        }
        Icon::ViewZ => {
            poly(&[(4.5, 4.0), (11.5, 4.0), (4.5, 12.0), (11.5, 12.0)]);
        }
        Icon::Play => {
            closed(&[(4.5, 3.0), (13.0, 8.0), (4.5, 13.0)]);
        }
        Icon::Pause => {
            line((5.5, 3.0), (5.5, 13.0));
            line((10.5, 3.0), (10.5, 13.0));
        }
        Icon::StepFirst => {
            line((3.5, 3.5), (3.5, 12.5));
            closed(&[(12.0, 3.5), (6.0, 8.0), (12.0, 12.5)]);
        }
        Icon::StepBack => {
            closed(&[(11.5, 3.5), (5.0, 8.0), (11.5, 12.5)]);
        }
        Icon::StepForward => {
            closed(&[(4.5, 3.5), (11.0, 8.0), (4.5, 12.5)]);
        }
        Icon::StepLast => {
            closed(&[(4.0, 3.5), (10.0, 8.0), (4.0, 12.5)]);
            line((12.5, 3.5), (12.5, 12.5));
        }
        Icon::EyeOpen => {
            poly(&[(1.5, 8.0), (4.5, 4.5), (8.0, 3.8), (11.5, 4.5), (14.5, 8.0)]);
            poly(&[
                (1.5, 8.0),
                (4.5, 11.5),
                (8.0, 12.2),
                (11.5, 11.5),
                (14.5, 8.0),
            ]);
            painter.circle_stroke(pt(8.0, 8.0), 2.2 * scale, stroke);
        }
        Icon::EyeClosed => {
            poly(&[
                (1.5, 8.0),
                (4.5, 11.0),
                (8.0, 11.8),
                (11.5, 11.0),
                (14.5, 8.0),
            ]);
            line((2.5, 13.5), (13.5, 2.5));
        }
        Icon::ChevronRight => {
            poly(&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]);
        }
        Icon::ChevronDown => {
            poly(&[(3.5, 6.0), (8.0, 10.5), (12.5, 6.0)]);
        }
        Icon::Undo => {
            poly(&[(6.0, 3.5), (2.5, 6.5), (6.0, 9.5)]);
            poly(&[
                (3.0, 6.5),
                (10.5, 6.5),
                (13.0, 8.5),
                (13.0, 11.5),
                (10.5, 13.0),
                (6.0, 13.0),
            ]);
        }
        Icon::Redo => {
            poly(&[(10.0, 3.5), (13.5, 6.5), (10.0, 9.5)]);
            poly(&[
                (13.0, 6.5),
                (5.5, 6.5),
                (3.0, 8.5),
                (3.0, 11.5),
                (5.5, 13.0),
                (10.0, 13.0),
            ]);
        }
        Icon::Open => {
            poly(&[
                (2.0, 4.0),
                (6.0, 4.0),
                (7.5, 6.0),
                (14.0, 6.0),
                (14.0, 13.0),
                (2.0, 13.0),
                (2.0, 4.0),
            ]);
        }
        Icon::Save => {
            closed(&[
                (2.5, 2.5),
                (11.5, 2.5),
                (13.5, 4.5),
                (13.5, 13.5),
                (2.5, 13.5),
            ]);
            closed(&[(5.0, 2.5), (10.5, 2.5), (10.5, 6.5), (5.0, 6.5)]);
            closed(&[(4.5, 9.5), (11.5, 9.5), (11.5, 13.5), (4.5, 13.5)]);
        }
        Icon::Export => {
            line((8.0, 10.5), (8.0, 2.5));
            poly(&[(5.0, 5.5), (8.0, 2.5), (11.0, 5.5)]);
            poly(&[(3.0, 9.5), (3.0, 13.5), (13.0, 13.5), (13.0, 9.5)]);
        }
        Icon::Run => {
            closed(&[(4.0, 2.5), (13.5, 8.0), (4.0, 13.5)]);
        }
        Icon::Search => {
            painter.circle_stroke(pt(6.8, 6.8), 4.2 * scale, stroke);
            line((10.0, 10.0), (14.0, 14.0));
        }
        Icon::Settings => {
            painter.circle_stroke(pt(8.0, 8.0), 2.5 * scale, stroke);
            painter.circle_stroke(pt(8.0, 8.0), 5.5 * scale, stroke);
        }
        Icon::Close => {
            line((4.0, 4.0), (12.0, 12.0));
            line((12.0, 4.0), (4.0, 12.0));
        }
        Icon::Plus => {
            line((8.0, 3.0), (8.0, 13.0));
            line((3.0, 8.0), (13.0, 8.0));
        }
        Icon::Trash => {
            line((3.0, 4.5), (13.0, 4.5));
            line((6.0, 2.5), (10.0, 2.5));
            poly(&[(4.5, 4.5), (5.0, 13.5), (11.0, 13.5), (11.5, 4.5)]);
            line((7.0, 7.0), (7.0, 11.5));
            line((9.0, 7.0), (9.0, 11.5));
        }
        Icon::Check => {
            poly(&[(3.0, 8.5), (6.5, 12.0), (13.0, 4.5)]);
        }
        Icon::Warning => {
            closed(&[(8.0, 2.5), (14.0, 13.0), (2.0, 13.0)]);
            line((8.0, 6.0), (8.0, 9.5));
            painter.circle_filled(pt(8.0, 11.3), 0.9 * scale, color);
        }
        Icon::Error => {
            painter.circle_stroke(pt(8.0, 8.0), 6.0 * scale, stroke);
            line((5.5, 5.5), (10.5, 10.5));
            line((10.5, 5.5), (5.5, 10.5));
        }
        Icon::Info => {
            painter.circle_stroke(pt(8.0, 8.0), 6.0 * scale, stroke);
            painter.circle_filled(pt(8.0, 5.0), 0.9 * scale, color);
            line((8.0, 7.2), (8.0, 11.5));
        }
    }
}

pub fn icon_button(
    ui: &mut Ui,
    icon: Icon,
    tooltip: &str,
    colors: Palette,
    active: bool,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(Metrics::CONTROL), Sense::click());
    let fill = if response.is_pointer_button_down_on() {
        colors.pressed
    } else if active {
        colors.selected
    } else if response.hovered() {
        colors.hover
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if active {
        Stroke::new(1.0, colors.accent)
    } else if response.hovered() || response.is_pointer_button_down_on() {
        Stroke::new(1.0, colors.divider)
    } else {
        Stroke::NONE
    };
    if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
        ui.painter()
            .rect(rect, Metrics::CORNER, fill, stroke, StrokeKind::Inside);
    }
    let icon_color = if active { colors.accent } else { colors.ink };
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    paint_icon(ui.painter(), icon_rect, icon, icon_color);
    let name = if tooltip.is_empty() {
        icon.accessible_name()
    } else {
        tooltip
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, name));
    focus_ring(ui, &response, colors);
    if !tooltip.is_empty() {
        response.clone().on_hover_text(tooltip);
    }
    response
}

pub fn icon_label_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    colors: Palette,
    kind: ControlKind,
    state: ControlState,
) -> Response {
    let enabled = !matches!(state, ControlState::Disabled | ControlState::Loading);
    let selected = state == ControlState::Selected;
    let primary = kind == ControlKind::Primary && enabled && !selected;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let fg = if primary {
        colors.field
    } else if !enabled {
        colors.secondary
    } else if state == ControlState::Error {
        colors.fault
    } else {
        colors.ink
    };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, fg);
    let pad_x = Metrics::GAP;
    let icon_gap = 6.0;
    let icon_size = 16.0;
    let width = (pad_x * 2.0 + icon_size + icon_gap + galley.size().x).max(Metrics::CONTROL);
    let height = Metrics::CONTROL;
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    let outlined = kind == ControlKind::Secondary || (kind == ControlKind::Primary && !enabled);
    let fill = if primary {
        if pressed { colors.ink } else { colors.accent }
    } else if pressed {
        colors.pressed
    } else if selected {
        colors.selected
    } else if hovered {
        colors.hover
    } else if !enabled && outlined {
        colors.chassis
    } else if outlined {
        colors.field
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if primary {
        Stroke::NONE
    } else if pressed {
        Stroke::new(1.0, colors.edge)
    } else if hovered || outlined {
        Stroke::new(1.0, colors.divider)
    } else {
        Stroke::NONE
    };
    if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
        ui.painter()
            .rect(rect, Metrics::CORNER, fill, stroke, StrokeKind::Inside);
    }
    let icon_rect = Rect::from_center_size(
        pos2(rect.left() + pad_x + icon_size * 0.5, rect.center().y),
        Vec2::splat(icon_size),
    );
    paint_icon(
        ui.painter(),
        icon_rect,
        icon,
        if selected && !primary {
            colors.accent
        } else {
            fg
        },
    );
    let text_pos = pos2(
        icon_rect.right() + icon_gap,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
    if selected {
        if kind == ControlKind::Tree {
            ui.painter().vline(
                rect.left() + 1.0,
                rect.y_range(),
                Stroke::new(2.0, colors.accent),
            );
        } else {
            ui.painter().hline(
                (rect.left() + 4.0)..=(rect.right() - 4.0),
                rect.bottom() - 2.0,
                Stroke::new(Metrics::FOCUS, colors.accent),
            );
        }
    }
    if primary && response.has_focus() {
        ui.painter().rect_stroke(
            rect.shrink(3.0),
            CornerRadius::same(2),
            Stroke::new(2.0, colors.field),
            StrokeKind::Inside,
        );
    }
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, selected, label));
    focus_ring(ui, &response, colors);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_paints_on_the_sixteen_point_grid() {
        let ctx = egui::Context::default();
        let theme = super::super::Theme::Light;
        theme.install(&ctx, &super::super::FontSet::default());
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let colors = theme.palette();
            for &icon in Icon::ALL {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_icon(ui.painter(), rect, icon, colors.ink);
                assert!(!icon.accessible_name().is_empty());
            }
        });
        output.textures_delta.clear();
        assert!(!output.shapes.is_empty());
    }

    #[test]
    fn icon_button_exposes_accessible_name_and_target_size() {
        let ctx = egui::Context::default();
        let theme = super::super::Theme::Light;
        theme.install(&ctx, &super::super::FontSet::default());
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let colors = theme.palette();
            let resp = icon_button(ui, Icon::Slice, "Add slice filter", colors, false);
            assert!(resp.rect.width() >= Metrics::CONTROL);
            assert!(resp.rect.height() >= Metrics::CONTROL);
            let labeled = icon_label_button(
                ui,
                Icon::Run,
                "Run",
                colors,
                ControlKind::Primary,
                ControlState::Ready,
            );
            assert!(labeled.rect.height() >= Metrics::CONTROL);
        });
        output.textures_delta.clear();
        let update = output
            .platform_output
            .accesskit_update
            .expect("accesskit enabled");
        for expected in ["Add slice filter", "Run"] {
            let found = update
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some(expected));
            assert!(found, "missing accessible node: {expected}");
        }
    }
}
