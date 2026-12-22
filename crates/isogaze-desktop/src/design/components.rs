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

pub struct Control<'a> {
    pub label: &'a str,
    pub state: ControlState,
}

impl Control<'_> {
    pub fn show(self, ui: &mut Ui, colors: Palette) -> Response {
        let (visible, ink) = match self.state {
            ControlState::Loading => (format!("{} · Working", self.label), colors.secondary),
            ControlState::Error => (format!("{} · Retry", self.label), colors.fault),
            ControlState::Disabled => (self.label.to_owned(), colors.secondary),
            _ => (self.label.to_owned(), colors.ink),
        };
        let selected = self.state == ControlState::Selected;
        let enabled = !matches!(self.state, ControlState::Disabled | ControlState::Loading);
        let button = egui::Button::new(RichText::new(visible).color(ink))
            .selected(selected)
            .min_size(Vec2::splat(Metrics::CONTROL));
        let response = if enabled {
            ui.add(button)
        } else {
            ui.scope(|ui| {
                let visuals = ui.visuals_mut();
                visuals.disabled_alpha = 1.0;
                visuals.widgets.noninteractive.weak_bg_fill = colors.chassis;
                visuals.widgets.noninteractive.bg_stroke =
                    Stroke::new(Metrics::DIVIDER, colors.edge);
                ui.add_enabled(false, button)
            })
            .inner
        };
        if selected {
            let edge = response.rect.left_bottom() + egui::vec2(4.0, -3.0);
            ui.painter().hline(
                edge.x..=(response.rect.right() - 4.0),
                edge.y,
                Stroke::new(Metrics::FOCUS, colors.accent),
            );
        }
        focus_ring(ui, &response, colors);
        response
    }
}

pub fn focus_ring(ui: &Ui, response: &Response, colors: Palette) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            Metrics::CORNER,
            Stroke::new(Metrics::FOCUS, colors.accent),
            StrokeKind::Inside,
        );
    }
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
            Self::Current(Verdict::Inconclusive) => (colors.accent, "Current result"),
            Self::OutOfDate(reason) | Self::Unknown(reason) => (colors.accent, reason),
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
        ui.spacing_mut().slider_rail_height = Metrics::UNIT;
        ui.visuals_mut().widgets.inactive.bg_fill = colors.edge;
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
