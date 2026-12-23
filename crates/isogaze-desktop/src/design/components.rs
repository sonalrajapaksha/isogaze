use eframe::egui::{self, Response, RichText, Stroke, StrokeKind, Ui, Vec2};

use super::{Metrics, Palette};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlState {
    #[default]
    Ready,
    Selected,
    Disabled,
    Loading,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlKind {
    Primary,
    #[default]
    Quiet,
    Key,
    Secondary,
    Tab,
    Segment,
    Tree,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlPhase {
    #[default]
    Rest,
    Hover,
    Pressed,
    Focus,
}

pub struct Control<'a> {
    pub label: &'a str,
    pub state: ControlState,
}

impl Control<'_> {
    pub fn show(self, ui: &mut Ui, colors: Palette) -> Response {
        self.show_kind(ui, colors, ControlKind::Quiet)
    }

    pub fn show_kind(self, ui: &mut Ui, colors: Palette, kind: ControlKind) -> Response {
        self.show_phase(ui, colors, kind, ControlPhase::Rest)
    }

    pub fn show_phase(
        self,
        ui: &mut Ui,
        colors: Palette,
        kind: ControlKind,
        phase: ControlPhase,
    ) -> Response {
        let (visible, ink) = match self.state {
            ControlState::Loading => (format!("{} · Working", self.label), colors.secondary),
            ControlState::Error => (format!("{} · Retry", self.label), colors.fault),
            ControlState::Disabled => (self.label.to_owned(), colors.secondary),
            _ => (self.label.to_owned(), colors.ink),
        };
        let selected = self.state == ControlState::Selected;
        let enabled = !matches!(self.state, ControlState::Disabled | ControlState::Loading);
        let primary = kind == ControlKind::Primary && enabled && !selected;
        let response = ui
            .scope(|ui| {
                let visuals = ui.visuals_mut();
                let widget = &mut visuals.widgets;
                if !enabled {
                    visuals.disabled_alpha = 1.0;
                    widget.noninteractive.weak_bg_fill = colors.chassis;
                }
                let outlined =
                    kind == ControlKind::Secondary || (kind == ControlKind::Primary && !enabled);
                let (base_fill, rest_stroke, hover_stroke) = match kind {
                    ControlKind::Primary if primary => (colors.accent, Stroke::NONE, Stroke::NONE),
                    _ if outlined => (
                        colors.field,
                        Stroke::new(1.0, colors.divider),
                        Stroke::new(1.0, colors.edge),
                    ),
                    ControlKind::Segment => (
                        if selected {
                            colors.field
                        } else {
                            colors.chassis
                        },
                        if selected {
                            Stroke::new(1.0, colors.divider)
                        } else {
                            Stroke::NONE
                        },
                        Stroke::new(1.0, colors.divider),
                    ),
                    ControlKind::Key | ControlKind::Quiet => (
                        egui::Color32::TRANSPARENT,
                        Stroke::NONE,
                        Stroke::new(1.0, colors.divider),
                    ),
                    _ => (egui::Color32::TRANSPARENT, Stroke::NONE, Stroke::NONE),
                };
                widget.inactive.weak_bg_fill = match phase {
                    ControlPhase::Pressed if primary => colors.ink,
                    ControlPhase::Hover if !primary => colors.hover,
                    ControlPhase::Pressed if !primary => colors.pressed,
                    _ => base_fill,
                };
                widget.inactive.bg_stroke = match phase {
                    ControlPhase::Hover | ControlPhase::Pressed if !primary => hover_stroke,
                    _ => rest_stroke,
                };
                widget.hovered.bg_stroke = hover_stroke;
                widget.active.bg_stroke = if primary {
                    Stroke::NONE
                } else {
                    Stroke::new(1.0, colors.edge)
                };
                widget.noninteractive.bg_stroke = if outlined {
                    Stroke::new(1.0, colors.divider)
                } else {
                    Stroke::NONE
                };
                if primary {
                    widget.hovered.weak_bg_fill = colors.accent;
                    widget.active.weak_bg_fill = colors.ink;
                }
                let mut text =
                    RichText::new(visible).color(if primary { colors.field } else { ink });
                if primary || (selected && kind != ControlKind::Segment) {
                    text = text.strong();
                }
                let mut button = egui::Button::new(text)
                    .selected(selected)
                    .frame(true)
                    .wrap_mode(egui::TextWrapMode::Extend)
                    .min_size(Vec2::splat(Metrics::CONTROL));
                if !enabled && outlined {
                    button = button
                        .fill(colors.chassis)
                        .stroke(Stroke::new(1.0, colors.divider));
                }
                if kind == ControlKind::Tree {
                    button = button.truncate();
                }
                ui.add_enabled(enabled, button)
            })
            .inner;
        if selected {
            if kind == ControlKind::Tree {
                ui.painter().vline(
                    response.rect.left() + 1.0,
                    response.rect.y_range(),
                    Stroke::new(2.0, colors.accent),
                );
            } else if kind != ControlKind::Segment {
                let edge = response.rect.left_bottom() + egui::vec2(4.0, -2.0);
                ui.painter().hline(
                    edge.x..=(response.rect.right() - 4.0),
                    edge.y,
                    Stroke::new(Metrics::FOCUS, colors.accent),
                );
            }
        }
        if primary && (response.has_focus() || phase == ControlPhase::Focus) {
            ui.painter().rect_stroke(
                response.rect.shrink(3.0),
                Metrics::CORNER,
                Stroke::new(2.0, colors.field),
                StrokeKind::Inside,
            );
        }
        if phase == ControlPhase::Focus {
            paint_focus(ui, response.rect, colors);
        } else {
            focus_ring(ui, &response, colors);
        }
        response
    }
}

pub fn focus_ring(ui: &Ui, response: &Response, colors: Palette) {
    if response.has_focus() {
        paint_focus(ui, response.rect.expand(2.0), colors);
    }
}

pub fn quiet_menu_button<R>(
    ui: &mut Ui,
    title: impl Into<egui::WidgetText>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let colors = Palette::for_ui(ui);
    let label_text: egui::WidgetText = title.into();
    let combined = format!("{}  ▾", label_text.text());
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        widgets.inactive.bg_stroke = Stroke::NONE;
        widgets.hovered.bg_stroke = Stroke::new(1.0, colors.divider);
        ui.menu_button(combined, |ui| {
            let inner_widgets = &mut ui.visuals_mut().widgets;
            inner_widgets.inactive.bg_fill = colors.field;
            inner_widgets.inactive.weak_bg_fill = colors.field;
            inner_widgets.inactive.bg_stroke = Stroke::new(Metrics::DIVIDER, colors.edge);
            inner_widgets.hovered.bg_stroke = Stroke::new(Metrics::DIVIDER, colors.edge);
            add_contents(ui)
        })
    })
    .inner
}

pub fn menu_item(
    ui: &mut Ui,
    label: impl Into<egui::WidgetText>,
    shortcut: &str,
    enabled: bool,
    checked: Option<bool>,
) -> Response {
    let colors = Palette::for_ui(ui);
    ui.scope(|ui| {
        ui.spacing_mut().button_padding = egui::vec2(Metrics::GAP, Metrics::UNIT);
        let widgets = &mut ui.visuals_mut().widgets;
        for style in [
            &mut widgets.inactive,
            &mut widgets.hovered,
            &mut widgets.active,
            &mut widgets.open,
        ] {
            style.bg_stroke = Stroke::NONE;
            style.expansion = 0.0;
        }
        widgets.inactive.weak_bg_fill = egui::Color32::TRANSPARENT;
        widgets.inactive.bg_fill = egui::Color32::TRANSPARENT;
        let mut item = egui::Button::new(label)
            .min_size(egui::vec2(ui.available_width(), Metrics::CONTROL - 2.0))
            .stroke(Stroke::NONE);
        if !shortcut.is_empty() {
            item = item.shortcut_text(shortcut);
        }
        if let Some(checked) = checked {
            item = item.selected(checked);
        }
        let response = ui.add_enabled(enabled, item);
        focus_ring(ui, &response, colors);
        response
    })
    .inner
}

pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    colors: Palette,
    current: &mut T,
    options: &[(T, &str)],
) -> bool {
    let mut changed = false;
    let font = egui::TextStyle::Small.resolve(ui.style());
    let height = Metrics::CONTROL - 4.0;
    let widths: Vec<f32> = options
        .iter()
        .map(|&(_, label)| {
            let w = ui
                .painter()
                .layout_no_wrap(label.to_owned(), font.clone(), colors.ink)
                .size()
                .x;
            (w + 16.0).max(48.0)
        })
        .collect();
    let total_w: f32 = widths.iter().sum::<f32>() + 2.0 * options.len().saturating_sub(1) as f32;
    egui::Frame::new()
        .fill(colors.chassis)
        .stroke(Stroke::new(1.0, colors.divider))
        .corner_radius(Metrics::CORNER)
        .inner_margin(egui::Margin::same(2))
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(total_w, height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (&(value, label), &width) in options.iter().zip(&widths) {
                        let active = *current == value;
                        let fg = if active { colors.ink } else { colors.secondary };
                        let galley =
                            ui.painter()
                                .layout_no_wrap(label.to_owned(), font.clone(), fg);
                        let (rect, resp) =
                            ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::click());
                        let fill = if active {
                            colors.field
                        } else if resp.is_pointer_button_down_on() {
                            colors.pressed
                        } else if resp.hovered() {
                            colors.hover
                        } else {
                            egui::Color32::TRANSPARENT
                        };
                        let stroke = if active {
                            Stroke::new(1.0, colors.divider)
                        } else {
                            Stroke::NONE
                        };
                        if fill != egui::Color32::TRANSPARENT || stroke != Stroke::NONE {
                            ui.painter().rect(
                                rect,
                                egui::CornerRadius::same(3),
                                fill,
                                stroke,
                                StrokeKind::Inside,
                            );
                        }
                        let text_pos = egui::pos2(
                            rect.center().x - galley.size().x * 0.5,
                            rect.center().y - galley.size().y * 0.5,
                        );
                        ui.painter().galley(text_pos, galley, fg);
                        resp.widget_info(|| {
                            egui::WidgetInfo::selected(egui::Role::RadioButton, true, active, label)
                        });
                        focus_ring(ui, &resp, colors);
                        if resp.clicked() && !active {
                            *current = value;
                            changed = true;
                        }
                    }
                },
            );
        });
    changed
}

pub fn checking_notice(ui: &mut Ui, text: &str) {
    let palette = Palette::for_ui(ui);
    egui::Frame::new()
        .fill(palette.chassis)
        .inner_margin(Metrics::PANEL_INSET)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.colored_label(palette.accent, RichText::new("CHECKING").monospace());
            ui.label(text);
        });
}

fn paint_focus(ui: &Ui, rect: egui::Rect, colors: Palette) {
    ui.painter().rect_stroke(
        rect,
        Metrics::CORNER,
        Stroke::new(Metrics::FOCUS, colors.accent),
        StrokeKind::Inside,
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultCurrency<'a> {
    Current,
    OutOfDate(&'a str),
    Unknown(&'a str),
    NoPipeline(&'a str),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Fail,
    Inconclusive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice<'a> {
    Current(Verdict),
    OutOfDate(&'a str),
    Unknown(&'a str),
    NoPipeline(&'a str),
    Loading(&'a str),
    Empty(&'a str),
    Error(&'a str),
}

impl<'a> Notice<'a> {
    pub fn verification(currency: ResultCurrency<'a>, verdict: Verdict) -> Self {
        match currency {
            ResultCurrency::Current => Self::Current(verdict),
            ResultCurrency::OutOfDate(reason) => Self::OutOfDate(reason),
            ResultCurrency::Unknown(reason) => Self::Unknown(reason),
            ResultCurrency::NoPipeline(reason) => Self::NoPipeline(reason),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Current(Verdict::Pass) => "PASS",
            Self::Current(Verdict::Fail) => "FAIL",
            Self::Current(Verdict::Inconclusive) => "INCONCLUSIVE",
            Self::OutOfDate(_) => "OUT OF DATE",
            Self::Unknown(_) => "UNKNOWN",
            Self::NoPipeline(_) => "REPORT ONLY",
            Self::Loading(_) => "WORKING",
            Self::Empty(_) => "NO DATA",
            Self::Error(_) => "ERROR",
        }
    }

    pub fn show(self, ui: &mut Ui, colors: Palette) {
        let (ink, detail) = match self {
            Self::Current(Verdict::Pass) => (colors.pass, "Current result"),
            Self::Current(Verdict::Fail) => (colors.fault, "Current result"),
            Self::Current(Verdict::Inconclusive) => (colors.caution, "Current result"),
            Self::OutOfDate(reason) | Self::Unknown(reason) => (colors.caution, reason),
            Self::Error(reason) => (colors.fault, reason),
            Self::NoPipeline(reason) | Self::Loading(reason) | Self::Empty(reason) => {
                (colors.secondary, reason)
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(self.label()).monospace().strong().color(ink));
            ui.label(detail);
        });
    }
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.heading(title);
    ui.separator();
}

pub fn measurement(ui: &mut Ui, label: &str, value: &str, unit: &str) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        ui.label(RichText::new(value).monospace());
        if !unit.is_empty() {
            ui.label(RichText::new(unit).monospace());
        }
    });
}

pub fn time_slider(
    ui: &mut Ui,
    colors: Palette,
    slider: egui::Slider<'_>,
    enabled: bool,
) -> Response {
    ui.scope(|ui| {
        ui.spacing_mut().slider_rail_height = 2.0;
        ui.visuals_mut().widgets.inactive.bg_fill = colors.divider;
        let response = ui.add_enabled(enabled, slider);
        focus_ring(ui, &response, colors);
        response
    })
    .inner
}

pub fn time_index(
    ui: &mut Ui,
    colors: Palette,
    frame: usize,
    count: usize,
    time: &str,
    unit: &str,
) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Displayed");
        ui.label(RichText::new(format!("{time} {unit}")).monospace().strong());
    });
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("Frame {frame} / {count}"))
                .monospace()
                .small(),
        );
        if count > 1 && (1..=count).contains(&frame) {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(48.0, 9.0), egui::Sense::hover());
            let ticks = (count - 1).min(8);
            for tick in 0..=ticks {
                let x = rect.left() + rect.width() * tick as f32 / ticks as f32;
                ui.painter().vline(
                    x,
                    rect.bottom() - 3.0..=rect.bottom(),
                    Stroke::new(1.0, colors.edge),
                );
            }
            let x = rect.left() + rect.width() * (frame - 1) as f32 / (count - 1) as f32;
            ui.painter().vline(
                x,
                rect.y_range(),
                Stroke::new(Metrics::FOCUS, colors.accent),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_keep_native_names_and_disabled_semantics() {
        let ctx = egui::Context::default();
        let theme = super::super::Theme::Light;
        theme.install(&ctx, &super::super::FontSet::default());
        ctx.enable_accesskit();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for (label, state) in [
                ("Run Exact", ControlState::Ready),
                ("Refresh report", ControlState::Loading),
                ("Approve Proposal", ControlState::Disabled),
            ] {
                let response = Control { label, state }.show(ui, theme.palette());
                assert_eq!(response.enabled(), state == ControlState::Ready);
                assert!(response.rect.height() >= Metrics::CONTROL);
            }
        });
        output.textures_delta.clear();
        let update = output
            .platform_output
            .accesskit_update
            .expect("native semantics emitted");
        for label in ["Run Exact", "Refresh report · Working", "Approve Proposal"] {
            let node = update
                .nodes
                .iter()
                .find_map(|(_, node)| (node.label() == Some(label)).then_some(node));
            assert!(node.is_some(), "missing control: {label}");
        }
    }

    #[test]
    fn only_current_evidence_can_show_a_plain_verdict() {
        for verdict in [Verdict::Pass, Verdict::Fail, Verdict::Inconclusive] {
            for (currency, expected) in [
                (ResultCurrency::OutOfDate("Inputs changed"), "OUT OF DATE"),
                (ResultCurrency::Unknown("Store not readable"), "UNKNOWN"),
                (
                    ResultCurrency::NoPipeline("Standalone report"),
                    "REPORT ONLY",
                ),
            ] {
                assert_eq!(Notice::verification(currency, verdict).label(), expected);
            }
        }
        assert_eq!(
            Notice::verification(ResultCurrency::Current, Verdict::Pass).label(),
            "PASS"
        );
    }
}
