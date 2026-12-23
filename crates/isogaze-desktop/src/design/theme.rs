use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    Style, TextStyle, Vec2, Visuals, epaint::Shadow, style::WidgetVisuals,
};
use isogaze_render::appearance::{
    DARK_PANEL, DARK_VIEWPORT, LIGHT_GRAY_VIEWPORT, LIGHT_PANEL, LIGHT_VIEWPORT,
};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    Light,
    Dark,
}

pub const DEFAULT_THEME: Theme = Theme::Light;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewportBackground {
    #[default]
    Automatic,
    NeutralGray,
    White,
    Black,
}

impl ViewportBackground {
    pub const ALL: [Self; 4] = [Self::Automatic, Self::NeutralGray, Self::White, Self::Black];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Automatic => "Auto",
            Self::NeutralGray => "Gray",
            Self::White => "White",
            Self::Black => "Black",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::NeutralGray => "gray",
            Self::White => "white",
            Self::Black => "black",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key.trim() {
            "automatic" | "auto" => Some(Self::Automatic),
            "gray" | "grey" => Some(Self::NeutralGray),
            "white" => Some(Self::White),
            "black" => Some(Self::Black),
            _ => None,
        }
    }

    pub const fn rgba(self, theme: Theme) -> [u8; 4] {
        match (self, theme) {
            (Self::Automatic, Theme::Light) => LIGHT_VIEWPORT,
            (Self::NeutralGray, Theme::Light) => LIGHT_GRAY_VIEWPORT,
            (Self::Automatic | Self::NeutralGray, Theme::Dark) => DARK_VIEWPORT,
            (Self::White, _) => [0xff, 0xff, 0xff, 0xff],
            (Self::Black, _) => [0x00, 0x00, 0x00, 0xff],
        }
    }

    pub const fn color(self, theme: Theme) -> Color32 {
        let [r, g, b, _] = self.rgba(theme);
        Color32::from_rgb(r, g, b)
    }

    pub const fn is_light(self, theme: Theme) -> bool {
        match (self, theme) {
            (Self::White, _) | (Self::Automatic | Self::NeutralGray, Theme::Light) => true,
            (Self::Black, _) | (Self::Automatic | Self::NeutralGray, Theme::Dark) => false,
        }
    }

    pub fn load_saved() -> Self {
        prefs_path()
            .and_then(|path| Self::load_from_path(&path))
            .unwrap_or_default()
    }

    pub fn save(self) {
        if let Some(path) = prefs_path() {
            let _ = self.save_to_path(&path);
        }
    }

    fn load_from_path(path: &std::path::Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        let value: serde_json::Value = serde_json::from_str(&text).ok()?;
        value
            .get("viewport_background")
            .and_then(serde_json::Value::as_str)
            .and_then(Self::from_key)
    }

    fn save_to_path(self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut object = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&text).ok()
            })
            .unwrap_or_default();
        object.insert(
            "viewport_background".to_owned(),
            serde_json::Value::String(self.key().to_owned()),
        );
        let serialized = serde_json::to_string_pretty(&object).unwrap_or_default();
        std::fs::write(path, serialized)
    }
}

fn prefs_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|home| {
            std::path::PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("isogaze")
                .join("preferences.json")
        })
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|dir| {
            std::path::PathBuf::from(dir)
                .join("isogaze")
                .join("preferences.json")
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
            })
            .map(|dir| dir.join("isogaze").join("preferences.json"))
    }
}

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

impl FontSet {
    pub fn system_font_definitions() -> FontDefinitions {
        let mut fonts = FontDefinitions::default();
        if let Some(bytes) = first_existing_font(interface_font_candidates()) {
            fonts.font_data.insert(
                "system_sans".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, "system_sans".to_owned());
        }
        if let Some(bytes) = first_existing_font(mono_font_candidates()) {
            fonts.font_data.insert(
                "system_mono".to_owned(),
                Arc::new(FontData::from_owned(bytes)),
            );
            fonts
                .families
                .entry(FontFamily::Monospace)
                .or_default()
                .insert(0, "system_mono".to_owned());
        }
        fonts
    }

    pub fn install_system_fonts(ctx: &egui::Context) {
        let key = egui::Id::NULL.with("isogaze_system_fonts_installed");
        let already = ctx.data(|data| data.get_temp::<bool>(key).unwrap_or(false));
        if !already {
            ctx.set_fonts(Self::system_font_definitions());
            ctx.data_mut(|data| data.insert_temp(key, true));
        }
    }
}

fn first_existing_font(candidates: &[&str]) -> Option<Vec<u8>> {
    candidates
        .iter()
        .find_map(|path| std::fs::read(path).ok().filter(|bytes| !bytes.is_empty()))
}

fn interface_font_candidates() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        &[
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ]
    }
    #[cfg(target_os = "windows")]
    {
        &[
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        &[
            "/usr/share/fonts/truetype/inter/Inter-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ]
    }
}

fn mono_font_candidates() -> &'static [&'static str] {
    #[cfg(target_os = "macos")]
    {
        &[
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Supplemental/Andale Mono.ttf",
        ]
    }
    #[cfg(target_os = "windows")]
    {
        &[
            "C:\\Windows\\Fonts\\consola.ttf",
            "C:\\Windows\\Fonts\\lucon.ttf",
        ]
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        ]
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
    pub const CORNER: CornerRadius = CornerRadius::same(4);
    pub const CAPTION: f32 = 11.0;
    pub const BODY: f32 = 13.0;
    pub const HEADING: f32 = 15.0;
    pub const SECTION: f32 = 15.0;
    pub const READOUT: f32 = 24.0;
    pub const ROW: f32 = 28.0;
    pub const BAY: f32 = 248.0;
    pub const COMMAND_BAR: f32 = 40.0;
    pub const TRANSPORT: f32 = 56.0;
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
    pub caution: Color32,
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

    pub const fn axis_colors(theme: Theme) -> [Color32; 3] {
        match theme {
            Theme::Light => [rgb(0xc62828), rgb(0x2e7d32), rgb(0x1565c0)],
            Theme::Dark => [rgb(0xef5350), rgb(0x66bb6a), rgb(0x42a5f5)],
        }
    }
}

const fn color32([red, green, blue]: [u8; 3]) -> Color32 {
    Color32::from_rgb(red, green, blue)
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Theme {
    pub const fn palette(self) -> Palette {
        match self {
            Self::Light => Palette {
                chassis: rgb(0xebebeb),
                panel: color32(LIGHT_PANEL.panel),
                field: rgb(0xffffff),
                hover: rgb(0xe5e5e5),
                pressed: rgb(0xdcdcdc),
                selected: rgb(0xe3edf8),
                ink: color32(LIGHT_PANEL.ink),
                secondary: color32(LIGHT_PANEL.secondary),
                divider: color32(LIGHT_PANEL.divider),
                edge: rgb(0x6b6b6b),
                accent: rgb(0x0a5fb4),
                pass: rgb(0x186638),
                caution: rgb(0x854d00),
                fault: rgb(0xb42318),
            },
            Self::Dark => Palette {
                chassis: rgb(0x1a1a1a),
                panel: color32(DARK_PANEL.panel),
                field: rgb(0x161616),
                hover: rgb(0x2c2c2c),
                pressed: rgb(0x353535),
                selected: rgb(0x1e3046),
                ink: color32(DARK_PANEL.ink),
                secondary: color32(DARK_PANEL.secondary),
                divider: color32(DARK_PANEL.divider),
                edge: rgb(0x858585),
                accent: rgb(0x6cb0f5),
                pass: rgb(0x6bd492),
                caution: rgb(0xf0b44c),
                fault: rgb(0xf58b84),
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
                window_stroke: Stroke::new(Metrics::DIVIDER, color.divider),
                window_shadow: Shadow::NONE,
                popup_shadow: Shadow::NONE,
                window_corner_radius: Metrics::CORNER,
                menu_corner_radius: Metrics::CORNER,
                weak_text_color: Some(color.secondary),
                faint_bg_color: color.hover,
                extreme_bg_color: color.field,
                text_edit_bg_color: Some(color.field),
                hyperlink_color: color.accent,
                warn_fg_color: color.caution,
                error_fg_color: color.fault,
                text_cursor: egui::style::TextCursorStyle {
                    stroke: Stroke::new(Metrics::FOCUS, color.accent),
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
                handle_shape: egui::style::HandleShape::Circle,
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
                    inactive: WidgetVisuals {
                        bg_fill: color.field,
                        weak_bg_fill: color.field,
                        bg_stroke: Stroke::new(Metrics::DIVIDER, color.divider),
                        corner_radius: Metrics::CORNER,
                        fg_stroke: Stroke::new(Metrics::DIVIDER, color.ink),
                        expansion: 0.0,
                    },
                    hovered: visual(color.hover, color.hover, color.edge, Metrics::DIVIDER),
                    active: visual(color.pressed, color.pressed, color.edge, Metrics::DIVIDER),
                    open: visual(color.panel, color.panel, color.divider, Metrics::DIVIDER),
                },
                ..base
            },
            ..Style::default()
        };
        style.spacing.item_spacing = Vec2::new(Metrics::GAP, Metrics::UNIT);
        style.spacing.interact_size = Vec2::splat(Metrics::CONTROL);
        style.spacing.button_padding = Vec2::new(Metrics::GAP, Metrics::UNIT);
        style.spacing.window_margin = Margin::same(Metrics::PANEL_INSET);
        style.spacing.menu_margin = Margin::same(Metrics::UNIT as i8);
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
        style.drag_value_text_style = TextStyle::Body;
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
        dock.tab.hline_below_active_tab_name = false;
        dock.tab.spacing = 0.0;
        dock.buttons.close_tab_color = Color32::TRANSPARENT;
        dock.buttons.close_tab_active_color = p.secondary;
        for tab in [
            &mut dock.tab.active,
            &mut dock.tab.focused,
            &mut dock.tab.active_with_kb_focus,
            &mut dock.tab.focused_with_kb_focus,
        ] {
            tab.bg_fill = p.panel;
            tab.corner_radius = CornerRadius::ZERO;
            tab.text_color = p.ink;
            tab.outline_color = p.divider;
        }
        dock.tab.inactive.bg_fill = p.chassis;
        dock.tab.inactive.text_color = p.secondary;
        dock.tab.inactive.corner_radius = CornerRadius::ZERO;
        dock.tab.hovered.corner_radius = CornerRadius::ZERO;
        dock.tab.inactive.outline_color = p.chassis;
        dock.tab.hovered.bg_fill = p.hover;
        dock.tab.hovered.text_color = p.ink;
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
        dock.separator.color_idle = p.divider;
        dock.separator.color_hovered = p.accent;
        dock.separator.color_dragged = p.accent;
        dock
    }

    pub fn install(self, ctx: &egui::Context, fonts: &FontSet) {
        FontSet::install_system_fonts(ctx);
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
                for fg in [p.ink, p.secondary, p.accent, p.pass, p.caution, p.fault] {
                    assert!(contrast(fg, bg) >= 4.5, "{theme:?} {fg:?} on {bg:?}");
                }
                assert!(contrast(p.edge, bg) >= 3.0, "{theme:?} {bg:?}");
            }
        }
    }

    #[test]
    fn neutral_grays_carry_no_color_tint() {
        for theme in [Theme::Light, Theme::Dark] {
            let p = theme.palette();
            for surface in [
                p.chassis,
                p.panel,
                p.field,
                p.hover,
                p.pressed,
                p.ink,
                p.secondary,
                p.divider,
                p.edge,
            ] {
                assert_eq!(surface.r(), surface.g(), "{theme:?} {surface:?}");
                assert_eq!(surface.g(), surface.b(), "{theme:?} {surface:?}");
            }
        }
    }

    #[test]
    fn system_fonts_keep_bundled_fallbacks() {
        let defs = FontSet::system_font_definitions();
        assert!(
            defs.families
                .get(&FontFamily::Proportional)
                .is_some_and(|list| !list.is_empty())
        );
        assert!(
            defs.families
                .get(&FontFamily::Monospace)
                .is_some_and(|list| !list.is_empty())
        );
    }

    fn rgb_distance(a: Color32, b: Color32) -> f64 {
        let dr = f64::from(a.r()) - f64::from(b.r());
        let dg = f64::from(a.g()) - f64::from(b.g());
        let db = f64::from(a.b()) - f64::from(b.b());
        (dr * dr + dg * dg + db * db).sqrt()
    }

    #[test]
    fn colormap_endpoints_stay_visible_on_neutral_3d_backgrounds() {
        for theme in [Theme::Light, Theme::Dark] {
            for variant in ViewportBackground::ALL {
                let c = variant.color(theme);
                assert_eq!(c.r(), c.g(), "{theme:?} {variant:?} has tint: {c:?}");
                assert_eq!(c.g(), c.b(), "{theme:?} {variant:?} has tint: {c:?}");
            }
            for variant in [
                ViewportBackground::Automatic,
                ViewportBackground::NeutralGray,
            ] {
                let bg = variant.color(theme);
                for preset in isogaze_render::ColorMap::ALL {
                    let mut transfer = isogaze_render::ColorTransfer::default();
                    transfer.preset = preset;
                    let domain = transfer.domain(Some([0.0, 1.0]), None);
                    let lo = transfer.lookup(0.0, domain);
                    let hi = transfer.lookup(1.0, domain);
                    let lo_color = Color32::from_rgb(lo[0], lo[1], lo[2]);
                    let hi_color = Color32::from_rgb(hi[0], hi[1], hi[2]);
                    let lo_ok =
                        contrast(lo_color, bg) >= 1.25 || rgb_distance(lo_color, bg) >= 55.0;
                    let hi_ok =
                        contrast(hi_color, bg) >= 1.25 || rgb_distance(hi_color, bg) >= 55.0;
                    assert!(
                        lo_ok && hi_ok,
                        "{theme:?} {variant:?} {preset:?} endpoint visibility too low: lo=({:.2}, {:.1}), hi=({:.2}, {:.1})",
                        contrast(lo_color, bg),
                        rgb_distance(lo_color, bg),
                        contrast(hi_color, bg),
                        rgb_distance(hi_color, bg),
                    );
                }
            }
        }
    }

    #[test]
    fn viewport_background_preference_round_trips() {
        let path =
            std::env::temp_dir().join(format!("isogaze-bg-pref-test-{}.json", std::process::id()));
        for variant in ViewportBackground::ALL {
            variant.save_to_path(&path).expect("save pref");
            assert_eq!(ViewportBackground::load_from_path(&path), Some(variant));
        }
        let _ = std::fs::remove_file(&path);
    }
}
