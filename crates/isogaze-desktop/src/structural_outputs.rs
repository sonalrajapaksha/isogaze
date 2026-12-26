use eframe::egui::{self, Align2, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use isogaze_core::Association;
use isogaze_pipeline::{
    AnalysisEvidence, BucklingEvidence, FrequencyEvidence, GeneralEvidence, HarmonicEvidence,
    NonlinearEvidence, OutputStanding, PeakCause, StaticEvidence, StepEvidence, StressPeak,
};
use isogaze_verify::analysis::{contact::AssemblyEvidence, thermal::ThermalEvidence};

use crate::app::wording;
use crate::design::{
    CellKind, Column, ControlKind, ControlState, Icon, Metrics, Palette, ReviewCell,
    emphasis_label, icon_label_button, paint_icon, review_table,
};
use crate::review_text::{Tone, clean, number, readable_parameter};

#[derive(Debug, Clone, PartialEq)]
pub enum StructuralOutputAction {
    None,
    LocatePoint { position: [f64; 3], label: String },
    SelectField(Association, String),
}

pub fn draw_compact_summary(
    ui: &mut Ui,
    evidence: &GeneralEvidence,
    standings: &[OutputStanding],
    active_field: Option<&(Association, String)>,
) -> StructuralOutputAction {
    let mut action = StructuralOutputAction::None;
    let palette = Palette::for_ui(ui);
    egui::CollapsingHeader::new(format!(
        "Structural outputs · {}",
        evidence.capability.title()
    ))
    .id_salt("compact_structural_outputs")
    .default_open(is_structured_phase14(&evidence.details))
    .show(ui, |ui| {
        if !evidence.outputs.is_empty() {
            draw_outputs_table(ui, evidence, standings, palette);
            ui.add_space(Metrics::UNIT);
        }
        action = draw_analysis_details(ui, &evidence.details, active_field, palette, true);
    });
    action
}

pub fn draw_full_summary(
    ui: &mut Ui,
    evidence: &GeneralEvidence,
    standings: &[OutputStanding],
    active_field: Option<&(Association, String)>,
) -> StructuralOutputAction {
    let palette = Palette::for_ui(ui);
    emphasis_label(
        ui,
        &format!("Structural outputs · {}", evidence.capability.title()),
        Metrics::SECTION,
    );
    ui.add_space(Metrics::UNIT);
    if !evidence.outputs.is_empty() {
        draw_outputs_table(ui, evidence, standings, palette);
        ui.add_space(Metrics::GAP);
    }
    draw_analysis_details(ui, &evidence.details, active_field, palette, false)
}

fn is_structured_phase14(details: &AnalysisEvidence) -> bool {
    !matches!(
        details,
        AnalysisEvidence::Flow { .. } | AnalysisEvidence::NaturalConvection { .. }
    )
}

fn draw_outputs_table(
    ui: &mut Ui,
    evidence: &GeneralEvidence,
    standings: &[OutputStanding],
    palette: Palette,
) {
    let rows: Vec<_> = evidence
        .outputs
        .iter()
        .map(|(name, output)| {
            let unit = (output.unit != "1").then_some(output.unit.as_str());
            let label = readable_parameter(name, unit);
            let exact = wording::format_exact_with_unit(output.value, unit);
            let accuracy = format!(
                "±{}%",
                wording::format_number(output.relative_accuracy * 100.0)
            );
            let standing = standings.iter().find(|item| item.name == *name);
            let (standing_text, standing_color, standing_detail) = match standing {
                Some(found) if found.level >= 2 => (
                    format!("Level {}", found.level),
                    palette.pass,
                    format!("{} · verified level {}", clean(&found.kind), found.level),
                ),
                Some(found) => (
                    format!("Level {} · Exp", found.level),
                    palette.caution,
                    if found.reasons.is_empty() {
                        format!("{} · experimental", clean(&found.kind))
                    } else {
                        found.reasons.join("; ")
                    },
                ),
                None => (
                    "—".to_owned(),
                    palette.secondary,
                    "No per-output capability standing recorded".to_owned(),
                ),
            };
            [
                ReviewCell::text(label).detail(clean(name)).emphasis(),
                ReviewCell::text(wording::format_number(output.value)).detail(exact),
                ReviewCell::text(unit.map_or_else(|| "—".to_owned(), clean)),
                ReviewCell::text(accuracy).detail(format!(
                    "Requested relative accuracy: {}",
                    number(output.relative_accuracy)
                )),
                ReviewCell::text(standing_text)
                    .color(standing_color)
                    .detail(standing_detail),
            ]
        })
        .collect();
    let columns = [
        Column {
            label: "Output",
            fraction: 1.7,
            kind: CellKind::Label,
        },
        Column {
            label: "Value",
            fraction: 1.1,
            kind: CellKind::Decimal(4),
        },
        Column {
            label: "Unit",
            fraction: 0.6,
            kind: CellKind::Unit,
        },
        Column {
            label: "Target",
            fraction: 0.7,
            kind: CellKind::Text,
        },
        Column {
            label: "Standing",
            fraction: 0.9,
            kind: CellKind::Text,
        },
    ];
    review_table(ui, &columns, &rows, None, None);
}

fn draw_analysis_details(
    ui: &mut Ui,
    details: &AnalysisEvidence,
    active_field: Option<&(Association, String)>,
    palette: Palette,
    compact: bool,
) -> StructuralOutputAction {
    match details {
        AnalysisEvidence::Static(found) => draw_static(ui, found, palette),
        AnalysisEvidence::Frequency(found) => {
            draw_frequency(ui, found, active_field, palette, compact)
        }
        AnalysisEvidence::PrestressedModes(found) => draw_prestressed_modes(
            ui,
            &found.frequencies_hz,
            &found.effective_mass_kg,
            found.moving_mass_kg,
            found.preload_net_force_n,
            found.preload_force_scale_n,
            found.operating_speed_hz,
            found.is_cyclic_symmetry,
            active_field,
            palette,
            compact,
        ),
        AnalysisEvidence::Buckling(found) => draw_buckling(ui, found, active_field, palette),
        AnalysisEvidence::Harmonic(found) => draw_harmonic(ui, found, palette, compact),
        AnalysisEvidence::Transient(found) => {
            draw_transient(
                ui,
                found.frequencies_hz.len(),
                found.time_step_s,
                found.duration_s,
                found.peak_displacement_m,
                found.energy_balance_relative_error,
                found.is_modal,
                palette,
            );
            StructuralOutputAction::None
        }
        AnalysisEvidence::RandomVibration(found) => draw_random_vibration(
            ui,
            found.frequencies_hz.len(),
            found.peak_rms_displacement_m,
            found.peak_3sigma_displacement_m,
            found.peak_rms_stress_pa,
            found.peak_3sigma_stress_pa,
            found.min_psd,
            found.max_psd,
            palette,
        ),
        AnalysisEvidence::ResponseSpectrum(found) => draw_response_spectrum(
            ui,
            found.frequencies_hz.len(),
            found.captured_mass_fraction,
            found.peak_displacement_m,
            found.peak_stress_pa,
            palette,
        ),
        AnalysisEvidence::Fatigue(found) => draw_fatigue(
            ui,
            found.min_life_cycles,
            found.median_life_cycles,
            found.max_damage,
            found.min_safety_factor,
            found.critical_point_m,
            found.critical_stress_pa,
            found.is_singular_corner,
            &found.singular_cause,
            found.survival_probability,
            found.scatter_log10_std,
            palette,
        ),
        AnalysisEvidence::Nonlinear(found) => draw_nonlinear(ui, found, palette, compact),
        AnalysisEvidence::Thermal(found) => {
            draw_thermal(ui, found, palette);
            StructuralOutputAction::None
        }
        AnalysisEvidence::Flow { .. } | AnalysisEvidence::NaturalConvection { .. } => {
            StructuralOutputAction::None
        }
    }
}

fn draw_static(ui: &mut Ui, found: &StaticEvidence, palette: Palette) -> StructuralOutputAction {
    let mut action = StructuralOutputAction::None;
    let applied = vector_norm(found.applied_force_n);
    let reaction = vector_norm(found.reaction_force_n);
    let mut rows = vec![
        metric_row(
            "Max displacement",
            found.maximum_displacement_m,
            Some("m"),
            palette.ink,
        ),
        metric_row(
            "Max von Mises stress",
            found.maximum_von_mises_stress_pa,
            Some("Pa"),
            palette.ink,
        ),
        metric_row("Applied force", applied, Some("N"), palette.ink),
        metric_row("Reaction force", reaction, Some("N"), palette.ink),
    ];
    if let Some(volume) = found.volume_above_strength {
        rows.push(metric_row(
            "Volume above strength",
            volume,
            Some("m³"),
            if volume > 0.0 {
                palette.caution
            } else {
                palette.pass
            },
        ));
    }
    draw_metric_table(ui, &rows);
    if let Some(peak) = &found.stress_peak {
        ui.add_space(Metrics::UNIT);
        action = draw_stress_peak(ui, peak, palette);
    }
    action
}

fn draw_stress_peak(ui: &mut Ui, peak: &StressPeak, palette: Palette) -> StructuralOutputAction {
    let mut action = StructuralOutputAction::None;
    let (cause_text, tone) = match peak.likely_cause {
        PeakCause::Support => ("Support edge concentration", Tone::Caution),
        PeakCause::LoadTransfer => ("Load transfer concentration", Tone::Caution),
        PeakCause::SurfaceJunction => ("Surface junction concentration", Tone::Caution),
        PeakCause::Unresolved => ("Interior or smooth peak", Tone::Neutral),
    };
    egui::Frame::new()
        .fill(palette.chassis)
        .corner_radius(Metrics::CORNER)
        .inner_margin(egui::Margin::same(Metrics::GAP as i8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                emphasis_label(ui, "Stress peak", Metrics::BODY);
                ui.colored_label(tone.color_for(ui), cause_text);
            });
            ui.monospace(format!(
                "{} at {} (element span {})",
                wording::format_with_unit(peak.von_mises_pa, Some("Pa")),
                format_point(peak.point_m),
                wording::format_with_unit(peak.element_span_m, Some("m")),
            ))
            .on_hover_text(format!(
                "Von Mises: {}\nCoordinates: ({}, {}, {}) m",
                wording::format_exact_with_unit(peak.von_mises_pa, Some("Pa")),
                number(peak.point_m[0]),
                number(peak.point_m[1]),
                number(peak.point_m[2]),
            ));
            if !peak.regions.is_empty() {
                ui.weak(format!("Regions: {}", clean(&peak.regions.join(", "))));
            }
            let btn = icon_label_button(
                ui,
                Icon::Probe,
                "Locate stress peak",
                palette,
                ControlKind::Secondary,
                ControlState::Ready,
            );
            ui.ctx().accesskit_node_builder(btn.id, |node| {
                node.set_label("Locate stress peak in 3D view");
            });
            if btn.clicked() {
                action = StructuralOutputAction::LocatePoint {
                    position: peak.point_m,
                    label: format!(
                        "Stress peak: {}",
                        wording::format_with_unit(peak.von_mises_pa, Some("Pa"))
                    ),
                };
            }
        });
    action
}

fn draw_frequency(
    ui: &mut Ui,
    found: &FrequencyEvidence,
    active_field: Option<&(Association, String)>,
    palette: Palette,
    compact: bool,
) -> StructuralOutputAction {
    draw_modes_table(
        ui,
        &found.frequencies_hz,
        &found.effective_mass_kg,
        found.moving_mass_kg,
        active_field,
        palette,
        compact,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_prestressed_modes(
    ui: &mut Ui,
    frequencies_hz: &[f64],
    effective_mass_kg: &[[f64; 3]],
    moving_mass_kg: [f64; 3],
    preload_net_force_n: f64,
    preload_force_scale_n: f64,
    operating_speed_hz: Option<f64>,
    is_cyclic_symmetry: bool,
    active_field: Option<&(Association, String)>,
    palette: Palette,
    compact: bool,
) -> StructuralOutputAction {
    let mut rows = vec![metric_row(
        "Preload net force",
        preload_net_force_n,
        Some("N"),
        palette.ink,
    )];
    if preload_force_scale_n > 0.0 {
        rows.push(metric_row(
            "Preload force scale",
            preload_force_scale_n,
            Some("N"),
            palette.ink,
        ));
    }
    if let Some(speed) = operating_speed_hz {
        let min_margin = frequencies_hz
            .iter()
            .filter(|f| f.is_finite() && **f > 0.0)
            .map(|&f| (f - speed).abs() / speed.max(1e-12))
            .fold(f64::INFINITY, f64::min);
        let speed_color = if min_margin.is_finite() && min_margin < 0.15 {
            palette.fault
        } else {
            palette.ink
        };
        rows.push(metric_row(
            "Operating speed",
            speed,
            Some("Hz"),
            speed_color,
        ));
    }
    if is_cyclic_symmetry {
        rows.push([
            ReviewCell::text("Symmetry").emphasis(),
            ReviewCell::text("Cyclic sector"),
            ReviewCell::text("—"),
        ]);
    }
    draw_metric_table(ui, &rows);
    ui.add_space(Metrics::UNIT);
    draw_modes_table(
        ui,
        frequencies_hz,
        effective_mass_kg,
        moving_mass_kg,
        active_field,
        palette,
        compact,
    )
}

fn draw_modes_table(
    ui: &mut Ui,
    frequencies_hz: &[f64],
    effective_mass_kg: &[[f64; 3]],
    moving_mass_kg: [f64; 3],
    active_field: Option<&(Association, String)>,
    palette: Palette,
    compact: bool,
) -> StructuralOutputAction {
    if frequencies_hz.is_empty() {
        return StructuralOutputAction::None;
    }
    let selected_mode = active_field
        .and_then(|(_, name)| wording::mode_of_shape(name))
        .and_then(|m| m.checked_sub(1));
    let limit = if compact {
        frequencies_hz.len().min(8)
    } else {
        frequencies_hz.len()
    };
    let rows: Vec<_> = frequencies_hz[..limit]
        .iter()
        .enumerate()
        .map(|(index, &freq)| {
            let mass = effective_mass_kg.get(index).copied().unwrap_or([0.0; 3]);
            let dominant_share = (0..3)
                .filter_map(|axis| {
                    (moving_mass_kg[axis] > 0.0).then_some(mass[axis] / moving_mass_kg[axis])
                })
                .fold(0.0_f64, f64::max);
            let mass_detail = format!(
                "Effective mass X={} kg, Y={} kg, Z={} kg",
                number(mass[0]),
                number(mass[1]),
                number(mass[2]),
            );
            [
                ReviewCell::text(format!("Mode {}", index + 1))
                    .detail(format!("Click to show mode_{:03}_shape", index + 1))
                    .emphasis(),
                ReviewCell::text(wording::format_number(freq))
                    .detail(wording::format_exact_with_unit(freq, Some("Hz"))),
                ReviewCell::text("Hz"),
                ReviewCell::text(format!(
                    "{}%",
                    wording::format_number(dominant_share * 100.0)
                ))
                .color(if dominant_share >= 0.05 {
                    palette.ink
                } else {
                    palette.secondary
                })
                .detail(mass_detail),
            ]
        })
        .collect();
    let names: Vec<_> = frequencies_hz[..limit]
        .iter()
        .enumerate()
        .map(|(index, &freq)| {
            format!(
                "Select mode {} ({})",
                index + 1,
                wording::format_with_unit(freq, Some("Hz"))
            )
        })
        .collect();
    let columns = [
        Column {
            label: "Mode",
            fraction: 1.0,
            kind: CellKind::Label,
        },
        Column {
            label: "Frequency",
            fraction: 1.1,
            kind: CellKind::Decimal(3),
        },
        Column {
            label: "Unit",
            fraction: 0.5,
            kind: CellKind::Unit,
        },
        Column {
            label: "Peak mass",
            fraction: 0.9,
            kind: CellKind::Text,
        },
    ];
    let mut action = StructuralOutputAction::None;
    if let Some(chosen) = review_table(ui, &columns, &rows, Some(&names), selected_mode) {
        action = StructuralOutputAction::SelectField(
            Association::Point,
            format!("mode_{:03}_shape", chosen + 1),
        );
    }
    if frequencies_hz.len() > limit {
        ui.weak(format!(
            "Showing first {limit} of {} modes. Open Verification for the full table.",
            frequencies_hz.len()
        ));
    }
    action
}

fn draw_buckling(
    ui: &mut Ui,
    found: &BucklingEvidence,
    active_field: Option<&(Association, String)>,
    palette: Palette,
) -> StructuralOutputAction {
    let selected_mode = active_field
        .and_then(|(_, name)| wording::mode_of_shape(name))
        .and_then(|m| m.checked_sub(1));
    let rows: Vec<_> = found
        .factors
        .iter()
        .enumerate()
        .map(|(index, &factor)| {
            let (direction, color) = if factor > 0.0 {
                ("Applied load", palette.ink)
            } else {
                ("Opposite load", palette.caution)
            };
            [
                ReviewCell::text(format!("Mode {}", index + 1)).emphasis(),
                ReviewCell::text(wording::format_number(factor)).detail(number(factor)),
                ReviewCell::text("× load"),
                ReviewCell::text(direction).color(color),
            ]
        })
        .collect();
    let names: Vec<_> = found
        .factors
        .iter()
        .enumerate()
        .map(|(index, &factor)| {
            format!(
                "Select buckling mode {} (factor {})",
                index + 1,
                wording::format_number(factor)
            )
        })
        .collect();
    let columns = [
        Column {
            label: "Mode",
            fraction: 0.9,
            kind: CellKind::Label,
        },
        Column {
            label: "Factor",
            fraction: 1.0,
            kind: CellKind::Decimal(4),
        },
        Column {
            label: "Unit",
            fraction: 0.6,
            kind: CellKind::Unit,
        },
        Column {
            label: "Direction",
            fraction: 1.1,
            kind: CellKind::Text,
        },
    ];
    let mut action = StructuralOutputAction::None;
    if !rows.is_empty()
        && let Some(chosen) = review_table(ui, &columns, &rows, Some(&names), selected_mode)
    {
        action = StructuralOutputAction::SelectField(
            Association::Point,
            format!("mode_{:03}_shape", chosen + 1),
        );
    }
    ui.add_space(Metrics::UNIT);
    ui.weak(format!(
        "Largest pre-buckling movement: {} · linear buckling assumes small pre-buckling deformation.",
        wording::format_with_unit(found.largest_movement_m, Some("m"))
    ));
    action
}

fn draw_harmonic(
    ui: &mut Ui,
    found: &HarmonicEvidence,
    palette: Palette,
    compact: bool,
) -> StructuralOutputAction {
    let peak = found
        .sweep_hz
        .iter()
        .copied()
        .zip(found.largest_amplitude_m.iter().copied())
        .filter(|(f, a)| f.is_finite() && a.is_finite())
        .max_by(|a, b| a.1.total_cmp(&b.1));
    let mut rows = Vec::new();
    if let Some((peak_hz, peak_amp)) = peak {
        rows.push(metric_row(
            "Peak amplitude",
            peak_amp,
            Some("m"),
            palette.ink,
        ));
        rows.push(metric_row(
            "Peak frequency",
            peak_hz,
            Some("Hz"),
            palette.ink,
        ));
    }
    if let (Some(&lo), Some(&hi)) = (found.sweep_hz.first(), found.sweep_hz.last()) {
        rows.push([
            ReviewCell::text("Sweep band").emphasis(),
            ReviewCell::text(format!(
                "{} .. {}",
                wording::format_number(lo),
                wording::format_number(hi)
            )),
            ReviewCell::text("Hz"),
        ]);
    }
    rows.push(metric_row(
        "Missing modal response",
        found.missing_part_of_response * 100.0,
        Some("%"),
        if found.missing_part_of_response > 0.05 {
            palette.caution
        } else {
            palette.ink
        },
    ));
    draw_metric_table(ui, &rows);
    if found.sweep_hz.len() >= 2 && found.sweep_hz.len() == found.largest_amplitude_m.len() {
        ui.add_space(Metrics::UNIT);
        draw_sweep_plot(
            ui,
            &found.sweep_hz,
            &found.largest_amplitude_m,
            palette,
            if compact { 120.0 } else { 164.0 },
        );
    }
    StructuralOutputAction::None
}

fn draw_sweep_plot(ui: &mut Ui, freq_hz: &[f64], amp_m: &[f64], palette: Palette, height: f32) {
    let width = ui.available_width().max(180.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, Metrics::CORNER, palette.field);
    painter.rect_stroke(
        rect,
        Metrics::CORNER,
        Stroke::new(Metrics::DIVIDER, palette.divider),
        StrokeKind::Inside,
    );
    let pad_l = 48.0;
    let pad_r = 12.0;
    let pad_t = 12.0;
    let pad_b = 24.0;
    let plot = Rect::from_min_max(
        pos2(rect.left() + pad_l, rect.top() + pad_t),
        pos2(
            (rect.right() - pad_r).max(rect.left() + pad_l + 20.0),
            (rect.bottom() - pad_b).max(rect.top() + pad_t + 20.0),
        ),
    );
    let f_min = freq_hz.iter().copied().fold(f64::INFINITY, f64::min);
    let f_max = freq_hz.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let a_max = amp_m.iter().copied().fold(0.0_f64, f64::max);
    if !f_min.is_finite() || !f_max.is_finite() || f_max <= f_min || a_max <= 0.0 {
        return;
    }
    for i in 0..=4 {
        let frac = i as f32 / 4.0;
        let y = plot.bottom() - frac * plot.height();
        painter.hline(
            plot.x_range(),
            y,
            Stroke::new(Metrics::DIVIDER, palette.divider),
        );
        let x = plot.left() + frac * plot.width();
        painter.vline(
            x,
            plot.y_range(),
            Stroke::new(Metrics::DIVIDER, palette.divider),
        );
    }
    let to_pt = |f: f64, a: f64| -> Pos2 {
        let tx = ((f - f_min) / (f_max - f_min)).clamp(0.0, 1.0) as f32;
        let ty = (a / a_max).clamp(0.0, 1.0) as f32;
        pos2(
            plot.left() + tx * plot.width(),
            plot.bottom() - ty * plot.height(),
        )
    };
    let pts: Vec<Pos2> = freq_hz
        .iter()
        .zip(amp_m)
        .filter(|(f, a)| f.is_finite() && a.is_finite())
        .map(|(&f, &a)| to_pt(f, a))
        .collect();
    if pts.len() >= 2 {
        painter.add(Shape::line(pts, Stroke::new(1.5, palette.accent)));
    }
    if let Some((peak_f, peak_a)) = freq_hz
        .iter()
        .copied()
        .zip(amp_m.iter().copied())
        .filter(|(f, a)| f.is_finite() && a.is_finite())
        .max_by(|a, b| a.1.total_cmp(&b.1))
    {
        let pt = to_pt(peak_f, peak_a);
        painter.circle_filled(pt, 3.0, palette.accent);
        resp.on_hover_text(format!(
            "Peak {} at {}",
            wording::format_exact_with_unit(peak_a, Some("m")),
            wording::format_exact_with_unit(peak_f, Some("Hz")),
        ));
    }
    let mono = egui::FontId::monospace(Metrics::CAPTION);
    painter.text(
        pos2(plot.left(), rect.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        format!("{} Hz", wording::format_number(f_min)),
        mono.clone(),
        palette.secondary,
    );
    painter.text(
        pos2(plot.right(), rect.bottom() - 6.0),
        Align2::RIGHT_BOTTOM,
        format!("{} Hz", wording::format_number(f_max)),
        mono.clone(),
        palette.secondary,
    );
    painter.text(
        pos2(plot.left() - 4.0, plot.top()),
        Align2::RIGHT_TOP,
        wording::format_number(a_max),
        mono.clone(),
        palette.secondary,
    );
    painter.text(
        pos2(plot.left() - 4.0, plot.bottom()),
        Align2::RIGHT_BOTTOM,
        "0",
        mono,
        palette.secondary,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_transient(
    ui: &mut Ui,
    mode_count: usize,
    time_step_s: f64,
    duration_s: f64,
    peak_displacement_m: f64,
    energy_balance_relative_error: Option<f64>,
    is_modal: bool,
    palette: Palette,
) {
    let mut rows = vec![
        [
            ReviewCell::text("Integration").emphasis(),
            ReviewCell::text(if is_modal {
                format!("Modal ({mode_count} modes)")
            } else {
                "Direct".to_owned()
            }),
            ReviewCell::text("—"),
        ],
        metric_row(
            "Peak displacement",
            peak_displacement_m,
            Some("m"),
            palette.ink,
        ),
        metric_row("Time step", time_step_s, Some("s"), palette.ink),
        metric_row("Duration", duration_s, Some("s"), palette.ink),
    ];
    if let Some(err) = energy_balance_relative_error {
        rows.push(metric_row(
            "Energy balance error",
            err * 100.0,
            Some("%"),
            if err > 0.05 {
                palette.caution
            } else {
                palette.pass
            },
        ));
    }
    draw_metric_table(ui, &rows);
}

#[allow(clippy::too_many_arguments)]
fn draw_random_vibration(
    ui: &mut Ui,
    mode_count: usize,
    peak_rms_displacement_m: f64,
    peak_3sigma_displacement_m: f64,
    peak_rms_stress_pa: f64,
    peak_3sigma_stress_pa: f64,
    min_psd: f64,
    max_psd: f64,
    palette: Palette,
) -> StructuralOutputAction {
    let rows = [
        metric_row(
            "Peak 3σ von Mises stress",
            peak_3sigma_stress_pa,
            Some("Pa"),
            palette.ink,
        ),
        metric_row(
            "Peak 1σ RMS stress",
            peak_rms_stress_pa,
            Some("Pa"),
            palette.ink,
        ),
        metric_row(
            "Peak 3σ displacement",
            peak_3sigma_displacement_m,
            Some("m"),
            palette.ink,
        ),
        metric_row(
            "Peak 1σ RMS displacement",
            peak_rms_displacement_m,
            Some("m"),
            palette.ink,
        ),
        [
            ReviewCell::text("PSD input range").emphasis(),
            ReviewCell::text(format!(
                "{} .. {}",
                wording::format_number(min_psd),
                wording::format_number(max_psd)
            )),
            ReviewCell::text("(m/s²)²/Hz"),
        ],
        [
            ReviewCell::text("Retained modes").emphasis(),
            ReviewCell::text(mode_count.to_string()),
            ReviewCell::text("—"),
        ],
    ];
    draw_metric_table(ui, &rows);
    let mut action = StructuralOutputAction::None;
    ui.add_space(Metrics::UNIT);
    ui.horizontal_wrapped(|ui| {
        for (label, field) in [
            ("Show 3σ stress", "von_mises_3sigma_pa"),
            ("Show 1σ stress", "von_mises_1sigma_pa"),
            ("Show RMS movement", "rms_displacement_magnitude_m"),
        ] {
            let btn = crate::design::Control {
                label,
                state: ControlState::Ready,
            }
            .show_kind(ui, palette, ControlKind::Secondary);
            if btn.clicked() {
                action = StructuralOutputAction::SelectField(Association::Point, field.to_owned());
            }
        }
    });
    action
}

fn draw_response_spectrum(
    ui: &mut Ui,
    mode_count: usize,
    captured_mass_fraction: f64,
    peak_displacement_m: f64,
    peak_stress_pa: f64,
    palette: Palette,
) -> StructuralOutputAction {
    let mass_pct = captured_mass_fraction * 100.0;
    let mass_color = if captured_mass_fraction < 0.85 {
        palette.caution
    } else {
        palette.pass
    };
    let rows = [
        metric_row(
            "Peak displacement",
            peak_displacement_m,
            Some("m"),
            palette.ink,
        ),
        metric_row("Peak stress", peak_stress_pa, Some("Pa"), palette.ink),
        metric_row("Captured effective mass", mass_pct, Some("%"), mass_color),
        [
            ReviewCell::text("Retained modes").emphasis(),
            ReviewCell::text(mode_count.to_string()),
            ReviewCell::text("—"),
        ],
    ];
    draw_metric_table(ui, &rows);
    StructuralOutputAction::None
}

#[allow(clippy::too_many_arguments)]
fn draw_fatigue(
    ui: &mut Ui,
    min_life_cycles: f64,
    median_life_cycles: f64,
    max_damage: f64,
    min_safety_factor: f64,
    critical_point_m: [f64; 3],
    critical_stress_pa: f64,
    is_singular_corner: bool,
    singular_cause: &str,
    survival_probability: f64,
    scatter_log10_std: Option<f64>,
    palette: Palette,
) -> StructuralOutputAction {
    let mut action = StructuralOutputAction::None;
    if is_singular_corner {
        egui::Frame::new()
            .fill(palette.chassis)
            .stroke(Stroke::new(Metrics::DIVIDER, palette.fault))
            .corner_radius(Metrics::CORNER)
            .inner_margin(egui::Margin::same(Metrics::GAP as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, Icon::Error, palette.fault);
                    ui.colored_label(
                        palette.fault,
                        "Fatigue life refused at singular corner",
                    );
                });
                ui.label(
                    egui::RichText::new(format!(
                        "Cause: {}. Peak stress increases with mesh refinement; add a fillet or evaluate a non-singular region.",
                        clean(singular_cause)
                    ))
                    .small()
                    .color(palette.secondary),
                );
            });
        ui.add_space(Metrics::UNIT);
    }
    let surv_label = format!(
        "Min life ({}% survival)",
        wording::format_number(survival_probability * 100.0)
    );
    let mut rows = vec![
        metric_row(
            &surv_label,
            min_life_cycles,
            Some("cycles"),
            if is_singular_corner {
                palette.fault
            } else {
                palette.ink
            },
        ),
        metric_row(
            "Median life (50%)",
            median_life_cycles,
            Some("cycles"),
            palette.ink,
        ),
        metric_row(
            "Max Miner damage",
            max_damage,
            None,
            if max_damage >= 1.0 {
                palette.fault
            } else {
                palette.ink
            },
        ),
        metric_row(
            "Min safety factor",
            min_safety_factor,
            None,
            if min_safety_factor < 1.0 {
                palette.fault
            } else if min_safety_factor < 1.5 {
                palette.caution
            } else {
                palette.pass
            },
        ),
        metric_row(
            "Critical stress",
            critical_stress_pa,
            Some("Pa"),
            palette.ink,
        ),
    ];
    if let Some(std_dev) = scatter_log10_std {
        rows.push(metric_row(
            "Scatter (log10 std)",
            std_dev,
            None,
            palette.ink,
        ));
    }
    draw_metric_table(ui, &rows);
    ui.add_space(Metrics::UNIT);
    ui.horizontal_wrapped(|ui| {
        ui.weak(format!(
            "Critical point: {}",
            format_point(critical_point_m)
        ));
        let btn = icon_label_button(
            ui,
            Icon::Probe,
            "Locate critical point",
            palette,
            ControlKind::Secondary,
            ControlState::Ready,
        );
        ui.ctx().accesskit_node_builder(btn.id, |node| {
            node.set_label("Locate fatigue critical point in 3D view");
        });
        if btn.clicked() {
            action = StructuralOutputAction::LocatePoint {
                position: critical_point_m,
                label: format!(
                    "Critical fatigue point: {}",
                    wording::format_with_unit(min_life_cycles, Some("cycles"))
                ),
            };
        }
    });
    action
}

fn draw_nonlinear(
    ui: &mut Ui,
    found: &NonlinearEvidence,
    palette: Palette,
    compact: bool,
) -> StructuralOutputAction {
    if !found.steps.is_empty() {
        draw_nonlinear_steps(ui, &found.steps, palette);
    }
    if let Some(last) = found.steps.last()
        && let Some(assembly) = &last.assembly
    {
        ui.add_space(Metrics::GAP);
        draw_assembly(ui, assembly, palette, compact);
    }
    if let Some(mesh) = &found.deformed_mesh {
        ui.add_space(Metrics::UNIT);
        ui.monospace(format!(
            "Deformed mesh quality · min Jacobian {} · max aspect {}",
            wording::format_number(mesh.minimum_scaled_jacobian),
            wording::format_number(mesh.maximum_aspect_ratio),
        ));
    }
    StructuralOutputAction::None
}

fn draw_nonlinear_steps(ui: &mut Ui, steps: &[StepEvidence], palette: Palette) {
    emphasis_label(ui, "Nonlinear steps", Metrics::BODY);
    let rows: Vec<_> = steps
        .iter()
        .map(|step| {
            let max_stress = step
                .maximum_von_mises_stress_pa
                .values()
                .copied()
                .fold(0.0_f64, f64::max);
            let max_plastic = step
                .maximum_plastic_strain
                .as_ref()
                .map(|map| map.values().copied().fold(0.0_f64, f64::max));
            let plastic_text = max_plastic.map_or_else(|| "—".to_owned(), wording::format_number);
            let plastic_detail = step
                .maximum_plastic_strain
                .as_ref()
                .map(|map| {
                    map.iter()
                        .map(|(body, &val)| format!("{}: {}", clean(body), number(val)))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_else(|| "Elastic step".to_owned());
            let stress_detail = step
                .maximum_von_mises_stress_pa
                .iter()
                .map(|(body, &val)| {
                    format!(
                        "{}: {}",
                        clean(body),
                        wording::format_exact_with_unit(val, Some("Pa"))
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            [
                ReviewCell::text(clean(&step.step))
                    .detail(format!("{} increments", step.increments))
                    .emphasis(),
                ReviewCell::text(step.increments.to_string()),
                ReviewCell::text(wording::format_with_unit(
                    step.maximum_displacement_m,
                    Some("m"),
                ))
                .detail(wording::format_exact_with_unit(
                    step.maximum_displacement_m,
                    Some("m"),
                )),
                ReviewCell::text(wording::format_with_unit(max_stress, Some("Pa")))
                    .detail(stress_detail),
                ReviewCell::text(plastic_text)
                    .color(if max_plastic.is_some_and(|v| v > 0.0) {
                        palette.caution
                    } else {
                        palette.ink
                    })
                    .detail(plastic_detail),
            ]
        })
        .collect();
    let columns = [
        Column {
            label: "Step",
            fraction: 1.0,
            kind: CellKind::Label,
        },
        Column {
            label: "Inc",
            fraction: 0.45,
            kind: CellKind::Decimal(0),
        },
        Column {
            label: "Max disp",
            fraction: 1.0,
            kind: CellKind::Text,
        },
        Column {
            label: "Peak stress",
            fraction: 1.0,
            kind: CellKind::Text,
        },
        Column {
            label: "Plastic strain",
            fraction: 0.85,
            kind: CellKind::Decimal(4),
        },
    ];
    review_table(ui, &columns, &rows, None, None);
}

fn draw_assembly(ui: &mut Ui, assembly: &AssemblyEvidence, palette: Palette, compact: bool) {
    if !assembly.undeclared_overlaps.is_empty() {
        egui::Frame::new()
            .fill(palette.chassis)
            .stroke(Stroke::new(Metrics::DIVIDER, palette.fault))
            .corner_radius(Metrics::CORNER)
            .inner_margin(egui::Margin::same(Metrics::GAP as i8))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (icon_rect, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    paint_icon(ui.painter(), icon_rect, Icon::Error, palette.fault);
                    ui.colored_label(palette.fault, "Undeclared part overlap detected");
                });
                for overlap in &assembly.undeclared_overlaps {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} and {}: depth {} (element edge {})",
                            clean(&overlap.first),
                            clean(&overlap.second),
                            wording::format_with_unit(overlap.depth_m, Some("m")),
                            wording::format_with_unit(overlap.element_edge_m, Some("m")),
                        ))
                        .small()
                        .color(palette.secondary),
                    );
                }
            });
        ui.add_space(Metrics::UNIT);
    }

    if !assembly.contacts.is_empty() {
        emphasis_label(ui, "Contacts", Metrics::BODY);
        let rows: Vec<_> = assembly
            .contacts
            .iter()
            .map(|contact| {
                let is_closed = contact.bonded || contact.largest_pressure_pa > 0.0;
                let (state_text, state_color) = if is_closed {
                    (
                        if contact.bonded { "Bonded" } else { "Closed" },
                        palette.pass,
                    )
                } else if contact.may_stay_open {
                    ("Open (allowed)", palette.secondary)
                } else {
                    ("Open", palette.fault)
                };
                let detail = format!(
                    "Force: ({}, {}, {}) N\nPeak pressure: {}\nSlip: {}\nPenetration: {}",
                    number(contact.force_on_first_n[0]),
                    number(contact.force_on_first_n[1]),
                    number(contact.force_on_first_n[2]),
                    wording::format_exact_with_unit(contact.largest_pressure_pa, Some("Pa")),
                    wording::format_exact_with_unit(contact.largest_slip_m, Some("m")),
                    wording::format_exact_with_unit(contact.penetration_m, Some("m")),
                );
                [
                    ReviewCell::text(clean(&contact.name))
                        .detail(detail)
                        .emphasis(),
                    ReviewCell::text(wording::format_with_unit(
                        contact.pressing_force_n,
                        Some("N"),
                    ))
                    .detail(wording::format_exact_with_unit(
                        contact.pressing_force_n,
                        Some("N"),
                    )),
                    ReviewCell::text(wording::format_with_unit(
                        contact.largest_pressure_pa,
                        Some("Pa"),
                    ))
                    .detail(wording::format_exact_with_unit(
                        contact.largest_pressure_pa,
                        Some("Pa"),
                    )),
                    ReviewCell::text(state_text).color(state_color),
                ]
            })
            .collect();
        let columns = [
            Column {
                label: "Contact",
                fraction: 1.3,
                kind: CellKind::Label,
            },
            Column {
                label: "Force",
                fraction: 1.0,
                kind: CellKind::Text,
            },
            Column {
                label: "Peak press.",
                fraction: 1.0,
                kind: CellKind::Text,
            },
            Column {
                label: "State",
                fraction: 0.9,
                kind: CellKind::Text,
            },
        ];
        review_table(ui, &columns, &rows, None, None);
    }

    if !assembly.bolts.is_empty() {
        ui.add_space(Metrics::UNIT);
        emphasis_label(ui, "Bolts", Metrics::BODY);
        let rows: Vec<_> = assembly
            .bolts
            .iter()
            .map(|bolt| {
                let peak_force = bolt.force_n.max(bolt.force_after_tightening_n);
                let mean_stress = if bolt.section_area_m2 > 0.0 {
                    peak_force / bolt.section_area_m2
                } else {
                    f64::NAN
                };
                let (util_text, util_color) = if !bolt.force_n.is_finite() || bolt.force_n <= 0.0 {
                    ("Loose".to_owned(), palette.fault)
                } else if let Some(strength) = bolt.strength_pa.filter(|&s| s > 0.0) {
                    let util = mean_stress / strength;
                    let preload_share = bolt.preload_n / bolt.section_area_m2 / strength;
                    if util > 1.0 {
                        (
                            format!("{}% over", wording::format_number(util * 100.0)),
                            palette.fault,
                        )
                    } else if preload_share < 0.05 {
                        (
                            format!("{}% (low preload)", wording::format_number(util * 100.0)),
                            palette.caution,
                        )
                    } else {
                        (
                            format!("{}%", wording::format_number(util * 100.0)),
                            palette.pass,
                        )
                    }
                } else {
                    ("No strength".to_owned(), palette.secondary)
                };
                [
                    ReviewCell::text(clean(&bolt.name))
                        .detail(format!(
                            "Preload: {}\nAfter tightening: {}\nFinal force: {}\nArea: {}",
                            wording::format_exact_with_unit(bolt.preload_n, Some("N")),
                            wording::format_exact_with_unit(
                                bolt.force_after_tightening_n,
                                Some("N")
                            ),
                            wording::format_exact_with_unit(bolt.force_n, Some("N")),
                            wording::format_exact_with_unit(bolt.section_area_m2, Some("m²")),
                        ))
                        .emphasis(),
                    ReviewCell::text(wording::format_with_unit(bolt.preload_n, Some("N"))),
                    ReviewCell::text(wording::format_with_unit(bolt.force_n, Some("N"))),
                    ReviewCell::text(util_text).color(util_color),
                ]
            })
            .collect();
        let columns = [
            Column {
                label: "Bolt",
                fraction: 1.1,
                kind: CellKind::Label,
            },
            Column {
                label: "Preload",
                fraction: 1.0,
                kind: CellKind::Text,
            },
            Column {
                label: "Final force",
                fraction: 1.0,
                kind: CellKind::Text,
            },
            Column {
                label: "Utilization",
                fraction: 1.0,
                kind: CellKind::Text,
            },
        ];
        review_table(ui, &columns, &rows, None, None);
    }

    if !compact && !assembly.parts.is_empty() {
        ui.add_space(Metrics::UNIT);
        emphasis_label(ui, "Part equilibrium & stabilisation", Metrics::BODY);
        let rows: Vec<_> = assembly
            .parts
            .iter()
            .map(|part| {
                let net_text = part.net_force_n.map_or_else(
                    || "Joint-held".to_owned(),
                    |v| wording::format_with_unit(v, Some("N")),
                );
                let share_pct = part.stabilisation_relative * 100.0;
                let share_color = if part.stabilisation_relative > 0.005 {
                    palette.fault
                } else {
                    palette.pass
                };
                [
                    ReviewCell::text(clean(&part.name)).emphasis(),
                    ReviewCell::text(net_text),
                    ReviewCell::text(wording::format_with_unit(part.stabilisation_n, Some("N"))),
                    ReviewCell::text(format!("{}%", wording::format_number(share_pct)))
                        .color(share_color),
                ]
            })
            .collect();
        let columns = [
            Column {
                label: "Part",
                fraction: 1.2,
                kind: CellKind::Label,
            },
            Column {
                label: "Net force",
                fraction: 1.0,
                kind: CellKind::Text,
            },
            Column {
                label: "Spring force",
                fraction: 1.0,
                kind: CellKind::Text,
            },
            Column {
                label: "Spring share",
                fraction: 0.9,
                kind: CellKind::Text,
            },
        ];
        review_table(ui, &columns, &rows, None, None);
    }
}

fn draw_thermal(ui: &mut Ui, found: &ThermalEvidence, palette: Palette) {
    let mut rows = vec![
        metric_row(
            "Minimum temperature",
            found.minimum_k,
            Some("K"),
            if found.minimum_k <= 0.0 {
                palette.fault
            } else {
                palette.ink
            },
        ),
        metric_row(
            "Maximum temperature",
            found.maximum_k,
            Some("K"),
            if found.maximum_k > 600.0 {
                palette.caution
            } else {
                palette.ink
            },
        ),
        metric_row(
            "Temperature span",
            found.maximum_k - found.minimum_k,
            Some("K"),
            palette.ink,
        ),
    ];
    if !found.stress_free_temperatures_k.is_empty() {
        let min_ref = found
            .stress_free_temperatures_k
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let listed = found
            .stress_free_temperatures_k
            .iter()
            .map(|&v| wording::format_number(v))
            .collect::<Vec<_>>()
            .join(", ");
        rows.push([
            ReviewCell::text("Stress-free ref.").emphasis(),
            ReviewCell::text(listed).color(if min_ref < 100.0 {
                palette.fault
            } else {
                palette.ink
            }),
            ReviewCell::text("K"),
        ]);
    }
    if let Some((imbalance, scale)) = found.thermal_balance {
        let unit = if found.transient { "J" } else { "W" };
        rows.push(metric_row(
            "Thermal residual",
            imbalance,
            Some(unit),
            palette.ink,
        ));
        rows.push(metric_row("Thermal scale", scale, Some(unit), palette.ink));
    }
    if let Some((net, scale)) = found.mechanical_balance_n {
        rows.push(metric_row(
            "Mechanical residual",
            net,
            Some("N"),
            palette.ink,
        ));
        rows.push(metric_row(
            "Mechanical scale",
            scale,
            Some("N"),
            palette.ink,
        ));
    }
    if found.transient {
        rows.push(metric_row(
            "Final time",
            found.final_time_s,
            Some("s"),
            palette.ink,
        ));
    }
    draw_metric_table(ui, &rows);
}

fn metric_row(
    label: &str,
    value: f64,
    unit: Option<&str>,
    color: egui::Color32,
) -> [ReviewCell; 3] {
    [
        ReviewCell::text(label).emphasis(),
        ReviewCell::text(wording::format_number(value))
            .color(color)
            .detail(wording::format_exact_with_unit(value, unit)),
        ReviewCell::text(unit.unwrap_or("—")),
    ]
}

fn draw_metric_table(ui: &mut Ui, rows: &[[ReviewCell; 3]]) {
    let columns = [
        Column {
            label: "Quantity",
            fraction: 1.8,
            kind: CellKind::Label,
        },
        Column {
            label: "Value",
            fraction: 1.1,
            kind: CellKind::Decimal(4),
        },
        Column {
            label: "Unit",
            fraction: 0.6,
            kind: CellKind::Unit,
        },
    ];
    review_table(ui, &columns, rows, None, None);
}

fn vector_norm([x, y, z]: [f64; 3]) -> f64 {
    (x * x + y * y + z * z).sqrt()
}

fn format_point([x, y, z]: [f64; 3]) -> String {
    format!(
        "({}, {}, {}) m",
        wording::format_number(x),
        wording::format_number(y),
        wording::format_number(z),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{FontSet, Theme};

    fn render_evidence(evidence: &GeneralEvidence, standings: &[OutputStanding]) -> String {
        let ctx = egui::Context::default();
        Theme::Light.install(&ctx, &FontSet::default());
        let mut texts = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 900.0))),
                ..Default::default()
            },
            |ui| {
                let _ = draw_full_summary(ui, evidence, standings, None);
            },
        );
        for clipped in &output.shapes {
            if let Shape::Text(text) = &clipped.shape {
                texts.push(text.galley.text().to_owned());
            }
        }
        output.textures_delta.clear();
        texts.join("\n")
    }

    #[test]
    fn nonlinear_assembly_outputs_display_contacts_bolts_and_plasticity() {
        let evidence: GeneralEvidence = serde_json::from_value(serde_json::json!({
            "capability": "bolted-joints",
            "outputs": {
                "bolt_tension": {"unit": "N", "value": 20484.34, "relative_accuracy": 0.02}
            },
            "analysis": "nonlinear",
            "steps": [{
                "step": "load",
                "increments": 8,
                "applied_force_n": [0.0, 0.0, 8000.0],
                "reaction_force_n": [0.0, 0.0, -8000.0],
                "force_scale_n": 20000.0,
                "moment_balance": {"applied_n_m": [0.0, 0.0, 0.0], "reaction_n_m": [0.0, 0.0, 0.0], "smallest_scale_n_m": 100.0},
                "maximum_displacement_m": 0.00012,
                "bend_within_element": 0.01,
                "maximum_von_mises_stress_pa": {"plate": 1.8e8},
                "maximum_plastic_strain": {"plate": 0.0025},
                "assembly": {
                    "contacts": [{
                        "name": "flange_seat",
                        "bonded": false,
                        "small_sliding": true,
                        "may_stay_open": false,
                        "force_on_first_n": [0.0, 0.0, 12484.0],
                        "pressing_force_n": 12484.0,
                        "largest_pressure_pa": 3.2e7,
                        "largest_slip_m": 1e-6,
                        "penetration_m": 2e-7,
                        "initial_overlap_m": 0.0,
                        "clearance_given": false,
                        "element_edge_m": 0.004
                    }],
                    "bolts": [{
                        "name": "m10_bolt",
                        "preload_n": 20000.0,
                        "force_after_tightening_n": 20000.0,
                        "force_n": 20484.34,
                        "section_area_m2": 5.8e-5,
                        "strength_pa": 6.4e8
                    }],
                    "parts": [{
                        "name": "plate",
                        "net_force_n": 0.2,
                        "stabilisation_n": 0.01,
                        "stabilisation_relative": 1e-6
                    }],
                    "undeclared_overlaps": []
                }
            }],
            "deformed_mesh": null
        }))
        .unwrap();
        let standings = vec![OutputStanding {
            name: "bolt_tension".into(),
            kind: "bolt_force".into(),
            level: 2,
            reasons: Vec::new(),
        }];
        let drawn = render_evidence(&evidence, &standings);
        assert!(drawn.contains("flange_seat"), "{drawn}");
        assert!(drawn.contains("m10_bolt"), "{drawn}");
        assert!(drawn.contains("Closed"), "{drawn}");
        assert!(drawn.contains("Level 2"), "{drawn}");
        assert!(drawn.contains("0.0025"), "{drawn}");
    }

    #[test]
    fn fatigue_singular_corner_is_flagged_explicitly() {
        let evidence: GeneralEvidence = serde_json::from_value(serde_json::json!({
            "capability": "fatigue-life",
            "outputs": {},
            "analysis": "fatigue",
            "min_life_cycles": 12000.0,
            "median_life_cycles": 18000.0,
            "max_damage": 0.85,
            "min_safety_factor": 1.1,
            "critical_point_m": [0.1, 0.0, 0.0],
            "critical_stress_pa": 3.5e8,
            "is_singular_corner": true,
            "singular_cause": "sharp support edge",
            "survival_probability": 0.95,
            "scatter_log10_std": 0.1
        }))
        .unwrap();
        let drawn = render_evidence(&evidence, &[]);
        assert!(
            drawn.contains("Fatigue life refused at singular corner"),
            "{drawn}"
        );
        assert!(drawn.contains("sharp support edge"), "{drawn}");
        assert!(drawn.contains("Locate critical point"), "{drawn}");
    }

    #[test]
    fn harmonic_and_prestressed_outputs_render_without_panicking() {
        let harmonic: GeneralEvidence = serde_json::from_value(serde_json::json!({
            "capability": "harmonic-response",
            "outputs": {},
            "analysis": "harmonic",
            "frequencies_hz": [50.0, 120.0],
            "effective_mass_kg": [[0.1, 0.0, 0.0], [0.0, 0.2, 0.0]],
            "moving_mass_kg": [0.3, 0.3, 0.3],
            "midside_deviation": [0.01, 0.01],
            "sweep_hz": [10.0, 50.0, 100.0],
            "largest_amplitude_m": [0.0001, 0.0042, 0.0002],
            "missing_part_of_response": 0.012
        }))
        .unwrap();
        let drawn = render_evidence(&harmonic, &[]);
        assert!(drawn.contains("Peak amplitude"), "{drawn}");
        assert!(drawn.contains("50"), "{drawn}");

        let prestressed: GeneralEvidence = serde_json::from_value(serde_json::json!({
            "capability": "prestressed-modes",
            "outputs": {},
            "analysis": "prestressed_modes",
            "frequencies_hz": [11.92, 74.6],
            "effective_mass_kg": [[0.0, 0.0, 0.5], [0.0, 0.0, 0.2]],
            "moving_mass_kg": [1.0, 1.0, 1.0],
            "midside_deviation": [0.01, 0.01],
            "preload_net_force_n": 0.02,
            "preload_force_scale_n": 1000.0,
            "operating_speed_hz": 11.5,
            "is_cyclic_symmetry": true
        }))
        .unwrap();
        let drawn = render_evidence(&prestressed, &[]);
        assert!(drawn.contains("Cyclic sector"), "{drawn}");
        assert!(drawn.contains("Mode 1"), "{drawn}");
    }
}
