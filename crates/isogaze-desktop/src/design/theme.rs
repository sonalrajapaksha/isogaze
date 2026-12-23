use eframe::egui::{
    self, Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Style, TextStyle, Vec2,
    Visuals, epaint::Shadow, style::WidgetVisuals,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

pub const DEFAULT_THEME: Theme = Theme::Light;

#[derive(Clone, Debug)]
pub struct FontSet {
    pub interface: FontFamily,
    pub readout: FontFamily,
}

impl Default for FontSet {
    fn default() -> Self {
        Self {
            interface: FontFamily::Proportional,
            readout: FontFamily::Monospace,
        }
    }
}

pub struct Metrics;

impl Metrics {
    pub const UNIT: f32 = 4.0;
    pub const GAP: f32 = 8.0;
    pub const PANEL_INSET: i8 = 12;
    pub const SECTION_GAP: f32 = 16.0;
    pub const CONTROL: f32 = 28.0;
    pub const DIVIDER: f32 = 1.0;
    pub const FOCUS: f32 = 2.0;
    pub const CORNER: CornerRadius = CornerRadius::same(2);
    pub const CAPTION: f32 = 12.0;
    pub const BODY: f32 = 14.0;
    pub const HEADING: f32 = 24.0;
    pub const SECTION: f32 = 16.0;
    pub const READOUT: f32 = 36.0;
    pub const ROW: f32 = 32.0;
    pub const BAY: f32 = 248.0;
    pub const COMMAND_BAR: f32 = 48.0;
    pub const TRANSPORT: f32 = 64.0;
    pub const DEFAULT_SIZE: [f32; 2] = [1280.0, 800.0];
    pub const COMPACT_SIZE: [f32; 2] = [720.0, 640.0];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub chassis: Color32,
    pub panel: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub selected: Color32,
    pub ink: Color32,
    pub secondary: Color32,
    pub divider: Color32,
    pub edge: Color32,
    pub accent: Color32,
    pub pass: Color32,
    pub fault: Color32,
}

impl Palette {
    pub fn for_ui(ui: &egui::Ui) -> Self {
        if ui.visuals().dark_mode {
            Theme::Dark.palette()
        } else {
            Theme::Light.palette()
        }
    }
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    pub const fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                chassis: rgb(0xece8df),
                panel: rgb(0xf8f6ef),
                field: rgb(0xfffdf8),
                hover: rgb(0xeee9de),
                pressed: rgb(0xe4ddcf),
                selected: rgb(0xefe0d0),
                ink: rgb(0x22221f),
                secondary: rgb(0x534e46),
                divider: rgb(0xc4bcad),
                edge: rgb(0x766c61),
                accent: rgb(0x8b3516),
                pass: rgb(0x285640),
                fault: rgb(0x8b2827),
            },
            Self::Dark => Palette {
                chassis: rgb(0x181917),
                panel: rgb(0x22231f),
                field: rgb(0x191a17),
                hover: rgb(0x30312c),
                pressed: rgb(0x383a34),
                selected: rgb(0x3b3029),
                ink: rgb(0xf1eee4),
                secondary: rgb(0xc1baad),
                divider: rgb(0x484943),
                edge: rgb(0x949084),
                accent: rgb(0xffab7c),
                pass: rgb(0x9ad4b2),
                fault: rgb(0xffa29b),
            },
        }
    }

    pub fn style(self, fonts: &FontSet) -> Style {
        let color = self.palette();
        let visual = |fill, weak_fill, outline, width| WidgetVisuals {
            bg_fill: fill,
            weak_bg_fill: weak_fill,
            bg_stroke: Stroke::new(width, outline),
            corner_radius: Metrics::CORNER,
            fg_stroke: Stroke::new(Metrics::DIVIDER, color.ink),
            expansion: 0.0,
        };
        let base = match self {
            Self::Light => Visuals::light(),
            Self::Dark => Visuals::dark(),
        };
        let mut style = Style {
            animation_time: 0.0,
            visuals: Visuals {
                panel_fill: color.panel,
                window_fill: color.panel,
                window_stroke: Stroke::new(Metrics::DIVIDER, color.edge),
                window_shadow: Shadow::NONE,
                popup_shadow: Shadow::NONE,
                window_corner_radius: Metrics::CORNER,
                menu_corner_radius: Metrics::CORNER,
                weak_text_color: Some(color.secondary),
                faint_bg_color: color.hover,
                extreme_bg_color: color.field,
                text_edit_bg_color: Some(color.field),
                hyperlink_color: color.accent,
                warn_fg_color: color.accent,
                error_fg_color: color.fault,
                text_cursor: egui::style::TextCursorStyle {
                    stroke: Stroke::new(Metrics::FOCUS, color.ink),
                    blink: false,
                    ..base.text_cursor
                },
                code: egui::style::CodeVisuals {
                    bg_color: color.field,
                    stroke: Stroke::NONE,
                    text_color: Some(color.ink),
                    margin: Margin::same(2),
                    corner_radius: Metrics::CORNER,
                },
                handle_shape: egui::style::HandleShape::Rect { aspect_ratio: 0.62 },
                selection: egui::style::Selection {
                    bg_fill: color.selected,
                    stroke: Stroke::new(Metrics::FOCUS, color.accent),
                },
                widgets: egui::style::Widgets {
                    noninteractive: visual(
                        color.panel,
                        color.panel,
                        color.divider,
                        Metrics::DIVIDER,
                    ),
                    inactive: visual(color.field, color.panel, color.edge, Metrics::DIVIDER),
                    hovered: visual(color.hover, color.hover, color.edge, Metrics::DIVIDER),
                    active: visual(color.pressed, color.pressed, color.ink, Metrics::DIVIDER),
                    open: visual(color.selected, color.selected, color.edge, Metrics::DIVIDER),
                },
                ..base
            },
            ..Style::default()
        };
        style.spacing.item_spacing = Vec2::new(Metrics::GAP, Metrics::UNIT);
        style.spacing.interact_size = Vec2::splat(Metrics::CONTROL);
        style.spacing.button_padding = Vec2::new(Metrics::GAP, Metrics::UNIT);
        style.spacing.window_margin = Margin::same(Metrics::PANEL_INSET);
        style.spacing.menu_margin = Margin::same(Metrics::PANEL_INSET);
        for (key, size, family) in [
            (TextStyle::Small, Metrics::CAPTION, &fonts.interface),
            (TextStyle::Body, Metrics::BODY, &fonts.interface),
            (TextStyle::Button, Metrics::BODY, &fonts.interface),
            (TextStyle::Heading, Metrics::HEADING, &fonts.interface),
            (TextStyle::Monospace, Metrics::BODY, &fonts.readout),
        ] {
            style
                .text_styles
                .insert(key, FontId::new(size, family.clone()));
        }
        style.drag_value_text_style = TextStyle::Monospace;
        style
    }

    pub fn dock_style(self, style: &Style) -> egui_dock::Style {
        let p = self.palette();
        let mut dock = egui_dock::Style::from_egui(style);
        dock.tab_bar.bg_fill = p.chassis;
        dock.tab_bar.corner_radius = CornerRadius::ZERO;
        dock.tab_bar.height = Metrics::CONTROL;
        dock.tab_bar.hline_color = p.divider;
        dock.tab_bar.show_scroll_bar_on_overflow = false;
        dock.tab.hline_below_active_tab_name = true;
        dock.tab.spacing = 0.0;
        dock.buttons.close_tab_color = Color32::TRANSPARENT;
        dock.buttons.close_tab_active_color = p.ink;
        for tab in [
            &mut dock.tab.active,
            &mut dock.tab.focused,
            &mut dock.tab.active_with_kb_focus,
            &mut dock.tab.focused_with_kb_focus,
        ] {
            tab.bg_fill = p.ink;
            tab.corner_radius = CornerRadius::ZERO;
            tab.text_color = p.field;
            tab.outline_color = p.ink;
        }
        dock.tab.inactive.bg_fill = p.chassis;
        dock.tab.inactive.corner_radius = CornerRadius::ZERO;
        dock.tab.hovered.corner_radius = CornerRadius::ZERO;
        dock.tab.inactive.outline_color = p.chassis;
        dock.tab.hovered.bg_fill = p.hover;
        dock.tab.active_with_kb_focus.outline_color = p.accent;
        dock.tab.focused_with_kb_focus.outline_color = p.accent;
        dock.tab.inactive_with_kb_focus.outline_color = p.accent;
        dock.tab.tab_body.inner_margin = Margin::same(Metrics::GAP as i8);
        dock.tab.tab_body.bg_fill = p.panel;
        dock.tab.tab_body.corner_radius = CornerRadius::ZERO;
        dock.tab.tab_body.stroke = Stroke::NONE;
        dock.main_surface_border_stroke = Stroke::NONE;
        dock.main_surface_border_rounding = CornerRadius::ZERO;
        dock.separator.width = Metrics::DIVIDER;
        dock.separator.color_idle = p.edge;
        dock.separator.color_hovered = p.accent;
        dock.separator.color_dragged = p.accent;
        dock
    }

    pub fn install(self, ctx: &egui::Context, fonts: &FontSet) {
        let target = match self {
            Self::Light => egui::Theme::Light,
            Self::Dark => egui::Theme::Dark,
        };
        ctx.set_style_of(target, self.style(fonts));
        ctx.set_theme(target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color32) -> f64 {
        let linear = |channel: u8| {
            let s = f64::from(channel) / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    }

    fn contrast(a: Color32, b: Color32) -> f64 {
        let a = luminance(a);
        let b = luminance(b);
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn semantic_foregrounds_meet_aa_across_surfaces() {
        for theme in [Theme::Light, Theme::Dark] {
            let p = theme.palette();
            assert!(contrast(p.field, p.accent) >= 4.5);
            assert!(contrast(p.field, p.ink) >= 4.5);
            for bg in [p.chassis, p.panel, p.field, p.hover, p.pressed, p.selected] {
                for fg in [p.ink, p.secondary, p.accent, p.pass, p.fault] {
                    assert!(contrast(fg, bg) >= 4.5, "{theme:?} {fg:?} on {bg:?}");
                }
                assert!(contrast(p.edge, bg) >= 3.0, "{theme:?} {bg:?}");
            }
        }
    }
}
