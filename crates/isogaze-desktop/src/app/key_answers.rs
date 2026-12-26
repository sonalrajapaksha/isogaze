use std::sync::{
    Arc, Weak,
    mpsc::{Receiver, channel},
};

use isogaze_core::{Association, Dataset, Field, flow::BoundaryFlow};
use isogaze_pipeline::AnalysisEvidence;

use super::wording;
use crate::native_open::SourceKind;
use crate::render::{Camera, VectorDisplay, field_unit};

const SUMMARIZED_AT_ONCE: usize = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyAnswer {
    pub(crate) label: String,
    pub(crate) value_text: String,
    pub(crate) exact_tooltip: String,
    pub(crate) location: Option<[f64; 3]>,
    pub(crate) field_binding: Option<(Association, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FocusMarker {
    pub(crate) position: [f64; 3],
    pub(crate) label: String,
}

struct FieldExtremes {
    min: f64,
    max: f64,
    min_pos: Option<[f64; 3]>,
    max_pos: Option<[f64; 3]>,
}

fn sample_position(dataset: &Dataset, association: Association, index: usize) -> Option<[f64; 3]> {
    match association {
        Association::Point => dataset.points.get(index).copied(),
        Association::Cell => {
            let start = if index == 0 {
                0
            } else {
                *dataset.cells.offsets.get(index - 1)? as usize
            };
            let end = *dataset.cells.offsets.get(index)? as usize;
            let conn = dataset.cells.connectivity.get(start..end)?;
            if conn.is_empty() {
                return None;
            }
            let mut sum = [0.0; 3];
            let mut count = 0usize;
            for &pid in conn {
                if let Some(p) = dataset.points.get(pid as usize) {
                    sum[0] += p[0];
                    sum[1] += p[1];
                    sum[2] += p[2];
                    count += 1;
                }
            }
            (count > 0).then(|| {
                [
                    sum[0] / count as f64,
                    sum[1] / count as f64,
                    sum[2] / count as f64,
                ]
            })
        }
    }
}

fn field_extremes(
    dataset: &Dataset,
    field: &Field,
    display: VectorDisplay,
) -> Option<FieldExtremes> {
    let n = field.tuple_count();
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut min_idx = None;
    let mut max_idx = None;
    for i in 0..n {
        let Some(val) = tuple_scalar(field, i, display) else {
            continue;
        };
        if !val.is_finite() {
            continue;
        }
        if val < min {
            min = val;
            min_idx = Some(i);
        }
        if val > max {
            max = val;
            max_idx = Some(i);
        }
    }
    if !min.is_finite() || !max.is_finite() {
        return None;
    }
    Some(FieldExtremes {
        min,
        max,
        min_pos: min_idx.and_then(|i| sample_position(dataset, field.association, i)),
        max_pos: max_idx.and_then(|i| sample_position(dataset, field.association, i)),
    })
}

fn tuple_scalar(field: &Field, index: usize, display: VectorDisplay) -> Option<f64> {
    let c = field.components.max(1);
    let base = index * c;
    let at = |offset: usize| -> Option<f64> { field.values.value_f64(base + offset) };
    if c == 1 {
        return at(0);
    }
    if !display.fits(c) {
        return None;
    }
    match display {
        VectorDisplay::Magnitude => {
            let mut sq = 0.0;
            for k in 0..c {
                let v = at(k)?;
                sq += v * v;
            }
            Some(sq.sqrt())
        }
        VectorDisplay::X => at(0),
        VectorDisplay::Y => at(1),
        VectorDisplay::Z => at(2),
    }
}

fn find_field_preferring_cell<'a>(
    dataset: &'a Dataset,
    patterns: &[&str],
    components: Option<usize>,
) -> Option<&'a Field> {
    for pattern in patterns {
        if let Some(found) = dataset.fields.iter().find(|f| {
            f.association == Association::Cell
                && {
                    let lower = f.name.to_ascii_lowercase();
                    lower == *pattern || lower.contains(pattern)
                }
                && components.is_none_or(|c| f.components == c)
        }) {
            return Some(found);
        }
    }
    find_field(dataset, patterns, components)
}

fn find_field<'a>(
    dataset: &'a Dataset,
    patterns: &[&str],
    components: Option<usize>,
) -> Option<&'a Field> {
    for pattern in patterns {
        if let Some(found) = dataset.fields.iter().find(|f| {
            let lower = f.name.to_ascii_lowercase();
            (lower == *pattern || lower.contains(pattern))
                && components.is_none_or(|c| f.components == c)
        }) {
            return Some(found);
        }
    }
    None
}

fn exact_field<'a>(
    dataset: &'a Dataset,
    names: &[&str],
    components: &[usize],
) -> Option<&'a Field> {
    dataset
        .fields
        .iter()
        .filter_map(|field| {
            if !components.contains(&field.components) {
                return None;
            }
            let normalized: String = field
                .name
                .chars()
                .filter(|c| !c.is_whitespace() && *c != '_')
                .map(|c| c.to_ascii_lowercase())
                .collect();
            let rank = names.iter().position(|name| *name == normalized)?;
            Some((rank, field.association != Association::Cell, field))
        })
        .min_by_key(|(rank, point, _)| (*rank, *point))
        .map(|(_, _, field)| field)
}

fn maximum_answer(dataset: &Dataset, field: &Field, label: String) -> Option<KeyAnswer> {
    let ext = field_extremes(dataset, field, VectorDisplay::Magnitude)?;
    let unit = wording::display_field_unit(&field.name);
    let mut exact_tooltip = format!(
        "{}: {}",
        field.name,
        wording::format_exact_with_unit(ext.max, unit),
    );
    if unit.is_none() {
        exact_tooltip.push_str("\nThe file does not give units.");
        if ext.max_pos.is_some() {
            exact_tooltip.push_str(" Click to locate the maximum.");
        }
    } else {
        exact_tooltip.push_str(&coord_tooltip(ext.max_pos));
    }
    Some(KeyAnswer {
        label,
        value_text: wording::format_with_unit(ext.max, unit),
        exact_tooltip,
        location: ext.max_pos,
        field_binding: Some((field.association, field.name.clone())),
    })
}

fn coord_tooltip(pos: Option<[f64; 3]>) -> String {
    match pos {
        Some([x, y, z]) => format!(
            "\nAt ({}, {}, {}) m — click to locate",
            wording::format_number(x),
            wording::format_number(y),
            wording::format_number(z)
        ),
        None => String::new(),
    }
}

#[derive(Default)]
pub(super) struct AnswersCache {
    dataset: Weak<Dataset>,
    field: Option<(Association, String)>,
    boundary: Option<BoundaryFlow>,
    source: Option<SourceKind>,
    answers: Arc<[KeyAnswer]>,
    pending: Option<Receiver<Vec<KeyAnswer>>>,
}

impl AnswersCache {
    pub(super) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub(super) fn answers(
        &mut self,
        dataset: &Arc<Dataset>,
        field: Option<&(Association, String)>,
        boundary: Option<&BoundaryFlow>,
        source: Option<SourceKind>,
    ) -> Arc<[KeyAnswer]> {
        let identity = Arc::downgrade(dataset);
        if !self.dataset.ptr_eq(&identity)
            || self.field.as_ref() != field
            || self.boundary.as_ref() != boundary
            || self.source != source
        {
            if dataset.points.len().max(dataset.cells.types.len()) > SUMMARIZED_AT_ONCE {
                let (sender, receiver) = channel();
                let (dataset, field) = (Arc::clone(dataset), field.cloned());
                let boundary = boundary.cloned();
                std::thread::spawn(move || {
                    let _ = sender.send(summarize_dataset(
                        &dataset,
                        field.as_ref(),
                        boundary.as_ref(),
                        source,
                    ));
                });
                self.answers = Arc::default();
                self.pending = Some(receiver);
            } else {
                self.answers = summarize_dataset(dataset, field, boundary, source).into();
                self.pending = None;
            }
            self.dataset = identity;
            self.field = field.cloned();
            self.boundary = boundary.cloned();
            self.source = source;
        }
        if let Some(pending) = &self.pending
            && let Ok(answers) = pending.try_recv()
        {
            self.answers = answers.into();
            self.pending = None;
        }
        Arc::clone(&self.answers)
    }
}

pub(super) struct CameraChange {
    before: Camera,
    after: Camera,
    filter_edit: u64,
}

pub(crate) fn requested_answers(
    evidence: &isogaze_pipeline::GeneralEvidence,
    active_field: Option<&(Association, String)>,
) -> Vec<KeyAnswer> {
    let row = |label: String, value: f64, unit: &str| {
        let unit = (unit != "1" && !unit.is_empty()).then_some(unit);
        KeyAnswer {
            exact_tooltip: format!("{label}: {}", wording::format_exact_with_unit(value, unit)),
            label,
            value_text: wording::format_with_unit(value, unit),
            location: None,
            field_binding: None,
        }
    };
    let modes = match &evidence.details {
        AnalysisEvidence::Frequency(found) => Some((&found.frequencies_hz, "Hz")),
        AnalysisEvidence::PrestressedModes(found) => Some((&found.frequencies_hz, "Hz")),
        AnalysisEvidence::Buckling(found) => Some((&found.factors, "× the given load")),
        _ => None,
    };
    let shown_mode = active_field
        .and_then(|(_, name)| wording::mode_of_shape(name))
        .zip(modes)
        .and_then(|(mode, (values, unit))| {
            let value = values.get(mode.checked_sub(1)?)?;
            Some(row(format!("Mode {mode}, size is relative"), *value, unit))
        });
    let mut answers: Vec<KeyAnswer> = shown_mode
        .into_iter()
        .chain(evidence.outputs.iter().map(|(name, output)| {
            let label = crate::review_text::readable_parameter(name, None);
            row(label, output.value, &output.unit)
        }))
        .collect();

    match &evidence.details {
        AnalysisEvidence::PrestressedModes(found) => {
            if let Some(speed) = found.operating_speed_hz {
                answers.push(row("Operating speed".to_owned(), speed, "Hz"));
            }
        }
        AnalysisEvidence::Harmonic(found) => {
            if let Some((peak_hz, peak_amp)) = found
                .sweep_hz
                .iter()
                .copied()
                .zip(found.largest_amplitude_m.iter().copied())
                .filter(|(f, a)| f.is_finite() && a.is_finite())
                .max_by(|a, b| a.1.total_cmp(&b.1))
            {
                answers.push(KeyAnswer {
                    label: "Peak harmonic amplitude".to_owned(),
                    value_text: wording::format_with_unit(peak_amp, Some("m")),
                    exact_tooltip: format!(
                        "Peak amplitude: {} at {}",
                        wording::format_exact_with_unit(peak_amp, Some("m")),
                        wording::format_exact_with_unit(peak_hz, Some("Hz")),
                    ),
                    location: None,
                    field_binding: None,
                });
            }
        }
        AnalysisEvidence::Transient(found) => {
            answers.push(row(
                "Peak transient movement".to_owned(),
                found.peak_displacement_m,
                "m",
            ));
        }
        AnalysisEvidence::RandomVibration(found) => {
            answers.push(row(
                "Peak 3σ stress".to_owned(),
                found.peak_3sigma_stress_pa,
                "Pa",
            ));
            answers.push(row(
                "Peak RMS movement".to_owned(),
                found.peak_rms_displacement_m,
                "m",
            ));
        }
        AnalysisEvidence::ResponseSpectrum(found) => {
            answers.push(row(
                "Spectrum peak stress".to_owned(),
                found.peak_stress_pa,
                "Pa",
            ));
            answers.push(row(
                "Captured effective mass".to_owned(),
                found.captured_mass_fraction * 100.0,
                "%",
            ));
        }
        AnalysisEvidence::Fatigue(found) => {
            let label = if found.is_singular_corner {
                "Min fatigue life (singular — refused)".to_owned()
            } else {
                format!(
                    "Min fatigue life ({}% survival)",
                    wording::format_number(found.survival_probability * 100.0)
                )
            };
            let mut tooltip = format!(
                "Survival life: {}\nMedian life: {}\nMax damage: {}\nMin safety factor: {}{}",
                wording::format_exact_with_unit(found.min_life_cycles, Some("cycles")),
                wording::format_exact_with_unit(found.median_life_cycles, Some("cycles")),
                crate::review_text::number(found.max_damage),
                crate::review_text::number(found.min_safety_factor),
                coord_tooltip(Some(found.critical_point_m)),
            );
            if found.is_singular_corner {
                tooltip.push_str(&format!(
                    "\nRefused at singular corner: {}",
                    found.singular_cause
                ));
            }
            answers.push(KeyAnswer {
                label,
                value_text: wording::format_with_unit(found.min_life_cycles, Some("cycles")),
                exact_tooltip: tooltip,
                location: Some(found.critical_point_m),
                field_binding: None,
            });
            answers.push(row(
                "Min safety factor".to_owned(),
                found.min_safety_factor,
                "1",
            ));
        }
        AnalysisEvidence::Nonlinear(found) => {
            if let Some(last) = found.steps.last()
                && let Some(assembly) = &last.assembly
            {
                if let Some(max_bolt) = assembly
                    .bolts
                    .iter()
                    .filter(|b| b.force_n.is_finite())
                    .max_by(|a, b| a.force_n.total_cmp(&b.force_n))
                {
                    answers.push(row(
                        format!("Bolt {} force", max_bolt.name),
                        max_bolt.force_n,
                        "N",
                    ));
                }
                if let Some(max_contact) = assembly
                    .contacts
                    .iter()
                    .filter(|c| c.largest_pressure_pa.is_finite() && c.largest_pressure_pa > 0.0)
                    .max_by(|a, b| a.largest_pressure_pa.total_cmp(&b.largest_pressure_pa))
                {
                    answers.push(row(
                        format!("Contact {} pressure", max_contact.name),
                        max_contact.largest_pressure_pa,
                        "Pa",
                    ));
                }
            }
        }
        AnalysisEvidence::Static(found) => {
            if let Some(peak) = &found.stress_peak {
                answers.push(KeyAnswer {
                    label: "Peak stress location".to_owned(),
                    value_text: wording::format_with_unit(peak.von_mises_pa, Some("Pa")),
                    exact_tooltip: format!(
                        "Stress peak: {}{}",
                        wording::format_exact_with_unit(peak.von_mises_pa, Some("Pa")),
                        coord_tooltip(Some(peak.point_m)),
                    ),
                    location: Some(peak.point_m),
                    field_binding: None,
                });
            }
        }
        AnalysisEvidence::Thermal(found) => {
            answers.push(row("Peak temperature".to_owned(), found.maximum_k, "K"));
            answers.push(row("Minimum temperature".to_owned(), found.minimum_k, "K"));
        }
        AnalysisEvidence::Frequency(_)
        | AnalysisEvidence::Buckling(_)
        | AnalysisEvidence::Flow { .. }
        | AnalysisEvidence::NaturalConvection { .. } => {}
    }

    answers
}

pub(crate) fn summarize_dataset(
    dataset: &Dataset,
    active_field: Option<&(Association, String)>,
    boundary_flow: Option<&isogaze_core::flow::BoundaryFlow>,
    source: Option<SourceKind>,
) -> Vec<KeyAnswer> {
    let mut answers = Vec::new();

    if let Some(speed) = find_field_preferring_cell(dataset, &["speed", "mag(u)"], Some(1))
        .or_else(|| find_field_preferring_cell(dataset, &["velocity"], Some(3)))
        && let Some(unit) = field_unit(&speed.name)
        && let Some(ext) = field_extremes(dataset, speed, VectorDisplay::Magnitude)
    {
        let other_note = if speed.association == Association::Cell {
            dataset
                .field(Association::Point, &speed.name)
                .and_then(|point_field| {
                    field_extremes(dataset, point_field, VectorDisplay::Magnitude)
                })
                .map(|point_ext| {
                    format!(
                        "Highest of the cell values, as solved ({}). Averaged at the points: {}.",
                        wording::format_exact_with_unit(ext.max, Some(unit)),
                        wording::format_with_unit(point_ext.max, Some(unit)),
                    )
                })
        } else {
            None
        };
        let exact_tooltip = match other_note {
            Some(note) => format!("{note}{}", coord_tooltip(ext.max_pos)),
            None => format!(
                "{}: {}{}",
                wording::field_display_label(dataset, speed.association, &speed.name),
                wording::format_exact_with_unit(ext.max, Some(unit)),
                coord_tooltip(ext.max_pos),
            ),
        };
        answers.push(KeyAnswer {
            label: "Highest speed".to_owned(),
            value_text: wording::format_with_unit(ext.max, Some(unit)),
            exact_tooltip,
            location: ext.max_pos,
            field_binding: Some((speed.association, speed.name.clone())),
        });
    }

    if let Some(balance) = boundary_flow {
        let pressure = (Association::Point, "pressure_pa".to_owned());
        let velocity = (Association::Point, "velocity_m_s".to_owned());
        let row = |label: &str, value_text: String, exact_tooltip, field_binding| KeyAnswer {
            label: label.to_owned(),
            value_text,
            exact_tooltip,
            location: None,
            field_binding: Some(field_binding),
        };
        answers.push(row(
            "Pressure drop",
            wording::format_with_unit(balance.pressure_drop_pa, Some("Pa")),
            format!(
                "Inlet {}: {} Pa (area-weighted mean)\nOutlet {}: {} Pa (area-weighted mean)",
                balance.inlet.name,
                balance.inlet.mean_pressure_pa,
                balance.outlet.name,
                balance.outlet.mean_pressure_pa,
            ),
            pressure,
        ));
        for (opening, inlet, label) in [
            (&balance.inlet, true, "Flow in"),
            (&balance.outlet, false, "Flow out"),
        ] {
            if let Some(outward) = opening.outward_flow_m3_s {
                let signed = if inlet { -outward } else { outward };
                let direction = if outward < 0.0 {
                    "into domain"
                } else if outward > 0.0 {
                    "out of domain"
                } else {
                    ""
                };
                let position = if inlet { "Inlet" } else { "Outlet" };
                let tooltip = format!(
                    "{position} {}: {}",
                    opening.name,
                    wording::format_exact_with_unit(outward.abs(), Some("m³/s"))
                );
                let tooltip = if direction.is_empty() {
                    tooltip
                } else {
                    format!("{tooltip} {direction}")
                };
                answers.push(row(
                    label,
                    wording::format_with_unit(signed, Some("m³/s")),
                    tooltip,
                    velocity.clone(),
                ));
            }
        }
        if let Some(relative) = balance.relative_imbalance {
            let pct = (relative * 100.0).abs();
            let net_note = balance
                .net_outward_flow_m3_s
                .map_or_else(String::new, |net| format!("\nNet outward flow: {net} m³/s"));
            answers.push(row(
                "Balance",
                format!("{}%", wording::format_number(pct)),
                format!("Relative flow difference: {:.4}%{net_note}", pct),
                velocity,
            ));
        }
    } else if let Some(pressure) = find_field(dataset, &["pressure"], Some(1))
        && let Some(unit) = field_unit(&pressure.name)
        && let Some(ext) = field_extremes(dataset, pressure, VectorDisplay::Magnitude)
    {
        let drop = ext.max - ext.min;
        if drop > 0.0 {
            answers.push(KeyAnswer {
                label: "Pressure range".to_owned(),
                value_text: wording::format_with_unit(drop, Some(unit)),
                exact_tooltip: format!(
                    "Range: {} to {}\nSpread (max − min): {}{}",
                    wording::format_exact_with_unit(ext.min, Some(unit)),
                    wording::format_exact_with_unit(ext.max, Some(unit)),
                    wording::format_exact_with_unit(drop, Some(unit)),
                    coord_tooltip(ext.max_pos),
                ),
                location: ext.max_pos,
                field_binding: Some((pressure.association, pressure.name.clone())),
            });
        } else {
            answers.push(KeyAnswer {
                label: "Pressure".to_owned(),
                value_text: wording::format_with_unit(ext.max, Some(unit)),
                exact_tooltip: wording::format_exact_with_unit(ext.max, Some(unit)),
                location: ext.max_pos,
                field_binding: Some((pressure.association, pressure.name.clone())),
            });
        }
    }

    let stress = exact_field(
        dataset,
        &[
            "stressvonmises",
            "vonmisesstresspa",
            "vonmisespa",
            "vonmises",
            "smises",
            "stresspa",
            "stress",
        ],
        &[1],
    );
    if let Some(stress) = stress
        && let Some(answer) = maximum_answer(dataset, stress, "Highest stress".into())
    {
        answers.push(answer);
    }

    let has_flow = boundary_flow.is_some()
        || source == Some(SourceKind::OpenFoam)
        || exact_field(
            dataset,
            &[
                "p",
                "prgh",
                "pressure",
                "pressurepa",
                "velocity",
                "velocityms",
                "ums",
                "speed",
                "speedms",
                "mag(u)",
            ],
            &[1, 2, 3],
        )
        .is_some();
    let movement = exact_field(
        dataset,
        &[
            "dispmagnitude",
            "displacementmagnitudem",
            "displacementmagnitude",
            "displacementm",
            "displacement",
            "disp",
        ],
        &[1, 2, 3],
    )
    .or_else(|| {
        (stress.is_some() && !has_flow)
            .then_some(())
            .and_then(|()| exact_field(dataset, &["u"], &[2, 3]))
            .filter(|field| field.association == Association::Point)
    });
    if let Some(mode) = dataset.mode_shape {
        let frequency = mode
            .frequency
            .map_or_else(String::new, |frequency| format!("Frequency {frequency}"));
        answers.push(KeyAnswer {
            label: "Mode shape, size is relative".into(),
            value_text: frequency,
            exact_tooltip: format!("Mode {}. The file does not give units.", mode.number),
            location: None,
            field_binding: None,
        });
    } else if let Some(disp) = movement
        && let Some(answer) = maximum_answer(dataset, disp, "Max movement".into())
    {
        answers.push(answer);
    }

    if let Some(temp) = dataset.fields.iter().find(|f| {
        let lower = f.name.to_ascii_lowercase();
        f.components == 1
            && (lower == "temperature"
                || lower.starts_with("temperature_")
                || lower.starts_with("temp_"))
            && field_unit(&f.name).is_some()
    }) && let Some(unit) = field_unit(&temp.name)
        && let Some(ext) = field_extremes(dataset, temp, VectorDisplay::Magnitude)
    {
        answers.push(KeyAnswer {
            label: "Peak temperature".to_owned(),
            value_text: wording::format_with_unit(ext.max, Some(unit)),
            exact_tooltip: format!(
                "Range: {} to {}{}",
                wording::format_exact_with_unit(ext.min, Some(unit)),
                wording::format_exact_with_unit(ext.max, Some(unit)),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: Some((temp.association, temp.name.clone())),
        });
    }

    if let Some(contact_p) = exact_field(
        dataset,
        &["contactpressurepa", "contactpressure", "cpress"],
        &[1],
    ) && let Some(answer) = maximum_answer(dataset, contact_p, "Peak contact pressure".into())
    {
        answers.push(answer);
    }

    if let Some(bolt) = exact_field(dataset, &["boltforcen", "boltforce", "boltloadn"], &[1])
        && let Some(answer) = maximum_answer(dataset, bolt, "Peak bolt force".into())
    {
        answers.push(answer);
    }

    if let Some(life) = exact_field(
        dataset,
        &["fatiguelifecycles", "fatiguelife", "lifecycles"],
        &[1],
    ) && let Some(ext) = field_extremes(dataset, life, VectorDisplay::Magnitude)
    {
        answers.push(KeyAnswer {
            label: "Minimum fatigue life".to_owned(),
            value_text: wording::format_with_unit(ext.min, Some("cycles")),
            exact_tooltip: format!(
                "{}: {}{}",
                life.name,
                wording::format_exact_with_unit(ext.min, Some("cycles")),
                coord_tooltip(ext.min_pos),
            ),
            location: ext.min_pos,
            field_binding: Some((life.association, life.name.clone())),
        });
    }

    if let Some(damage) = exact_field(dataset, &["fatiguedamage", "damage"], &[1])
        && let Some(answer) = maximum_answer(dataset, damage, "Peak fatigue damage".into())
    {
        answers.push(answer);
    }

    if let Some(inelastic) = exact_field(
        dataset,
        &["inelasticstrain", "plasticstrain", "creepstrain", "peeq"],
        &[1],
    ) && let Some(answer) = maximum_answer(dataset, inelastic, "Peak inelastic strain".into())
    {
        answers.push(answer);
    }

    if let Some(sigma3) = exact_field(dataset, &["vonmises3sigmapa"], &[1])
        && let Some(answer) = maximum_answer(dataset, sigma3, "Peak 3σ stress".into())
    {
        answers.push(answer);
    } else if let Some(rms_stress) =
        exact_field(dataset, &["rmsvonmisesstresspa", "vonmises1sigmapa"], &[1])
        && let Some(answer) = maximum_answer(dataset, rms_stress, "Peak RMS stress".into())
    {
        answers.push(answer);
    }

    if let Some(spec_stress) = exact_field(dataset, &["spectrumvonmisesstresspa"], &[1])
        && let Some(answer) = maximum_answer(dataset, spec_stress, "Peak spectrum stress".into())
    {
        answers.push(answer);
    }

    if let Some(peak_stress) = exact_field(dataset, &["peakvonmisesstresspa"], &[1])
        && let Some(answer) = maximum_answer(dataset, peak_stress, "Peak transient stress".into())
    {
        answers.push(answer);
    }

    if let Some(rms_disp) = exact_field(
        dataset,
        &["rmsdisplacementmagnitudem", "rmsdisplacementm"],
        &[1, 3],
    ) && let Some(answer) = maximum_answer(dataset, rms_disp, "Peak RMS movement".into())
    {
        answers.push(answer);
    }

    if let Some(spec_disp) = exact_field(
        dataset,
        &["spectrumdisplacementmagnitudem", "spectrumdisplacementm"],
        &[1, 3],
    ) && let Some(answer) = maximum_answer(dataset, spec_disp, "Peak spectrum movement".into())
    {
        answers.push(answer);
    }

    if let Some(peak_disp) = exact_field(
        dataset,
        &["peakdisplacementmagnitudem", "peakdisplacementm"],
        &[1, 3],
    ) && let Some(answer) = maximum_answer(dataset, peak_disp, "Peak transient movement".into())
    {
        answers.push(answer);
    }

    if let Some(amp) = exact_field(dataset, &["peakamplitudem"], &[1, 3])
        && let Some(answer) = maximum_answer(dataset, amp, "Peak harmonic amplitude".into())
    {
        answers.push(answer);
    }

    if answers.is_empty()
        && let Some((assoc, name)) = active_field
        && wording::mode_of_shape(name).is_none()
        && let Some(field) = dataset.field(*assoc, name)
        && let Some(answer) = maximum_answer(dataset, field, format!("Highest {}", field.name))
    {
        answers.push(answer);
    }

    answers
}

impl super::DesktopApp {
    fn recent_camera_change(&self, change: &CameraChange) -> bool {
        change.filter_edit == self.outline.edit_epoch() && change.after == self.camera
    }

    pub(super) fn can_undo(&self) -> bool {
        self.outline.can_undo()
            || self
                .camera_undo
                .last()
                .is_some_and(|change| self.recent_camera_change(change))
    }

    pub(super) fn perform_undo(&mut self) {
        if let Some(change) = self.camera_undo.pop() {
            if self.recent_camera_change(&change) {
                self.camera = change.before;
                self.render_dirty = true;
                return;
            }
            self.camera_undo.clear();
        }
        if self.outline.undo() {
            self.refresh_filter_history();
        }
    }

    pub(super) fn focus_camera_on_point(&mut self, world: [f64; 3]) {
        let Some(snapshot) = self.render_snapshot.as_ref() else {
            return;
        };
        let Some(bounds) = snapshot.bounds else {
            return;
        };
        let rel = [
            (world[0] - bounds.centroid[0]) as f32,
            (world[1] - bounds.centroid[1]) as f32,
            (world[2] - bounds.centroid[2]) as f32,
        ];
        let horiz = (rel[0] * rel[0] + rel[1] * rel[1]).sqrt();
        let dist = (horiz * horiz + rel[2] * rel[2]).sqrt();
        if dist <= 1e-6 {
            return;
        }
        let eye_dir = [
            self.camera.pitch.cos() * self.camera.yaw.cos(),
            self.camera.pitch.cos() * self.camera.yaw.sin(),
            self.camera.pitch.sin(),
        ];
        let facing = (rel[0] * eye_dir[0] + rel[1] * eye_dir[1] + rel[2] * eye_dir[2]) / dist;
        let size = self
            .picture_view
            .shown()
            .or(self.viewport_raster.shown)
            .map_or(self.viewport_raster.physical_size, |texture| texture.size)
            .map(|side| side.max(1) as f32);
        let projected = crate::render::world_projection(&self.camera, snapshot, size)(world);
        let in_frame = projected.is_some_and(|[x, y]| {
            x >= size[0] * 0.08 && x <= size[0] * 0.92 && y >= size[1] * 0.08 && y <= size[1] * 0.92
        });
        if facing >= 0.25 && in_frame {
            return;
        }
        if self
            .camera_undo
            .last()
            .is_some_and(|change| !self.recent_camera_change(change))
        {
            self.camera_undo.clear();
        }
        let before = self.camera;
        self.camera.yaw = rel[1].atan2(rel[0]);
        let raw_pitch = rel[2].atan2(horiz.max(1e-6)).clamp(-1.2, 1.2);
        self.camera.pitch = if raw_pitch.abs() < 0.28 {
            0.38
        } else {
            raw_pitch
        };
        self.camera.distance = self.camera.distance.max(snapshot.radius * 2.2);
        self.camera_undo.push(CameraChange {
            before,
            after: self.camera,
            filter_edit: self.outline.edit_epoch(),
        });
        if self.camera_undo.len() > 16 {
            self.camera_undo.remove(0);
        }
        self.render_dirty = true;
    }
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use crate::app::{inside::tests::opened, tests::wait_desktop_idle};
    use eframe::egui;

    fn result_fixture(path: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures")
            .join(path)
    }

    fn assert_result(answer: &KeyAnswer, label: &str, value: &str) {
        assert_eq!(answer.label, label);
        assert_eq!(answer.value_text, value);
        assert!(
            answer
                .exact_tooltip
                .contains("The file does not give units.")
        );
    }

    #[test]
    fn static_frd_reports_stress_and_movement() {
        for name in ["curved-static.frd", "curved-static-binary.frd"] {
            let file = result_fixture(&format!("frd/quadratic/{name}"));
            let frames = isogaze_core::formats::read_frd_frames(&file, 1).unwrap();
            let answers = summarize_dataset(&frames[0].dataset, None, None, None);
            assert_eq!(answers.len(), 2);
            assert_result(&answers[0], "Highest stress", "33.5");
            assert_result(&answers[1], "Max movement", "2.213e-4");
        }
    }

    #[test]
    fn a_unit_in_a_field_name_is_shown_for_every_source() {
        let mut dataset = isogaze_core::vtk_xml::parse_vtu_ascii(
            include_str!("../../../../fixtures/phase-02/f-cube.vtu"),
            1,
        )
        .unwrap();
        let points = dataset.points.len();
        let field = |name: &str, components: usize, value: f64| Field {
            name: name.into(),
            association: Association::Point,
            components,
            values: isogaze_core::NumericBuffer::F64(vec![value; points * components].into()),
        };
        dataset.fields = vec![
            field("von_mises_pa", 1, 3.35e7),
            field("displacement_m", 3, 0.001),
        ]
        .into();
        for source in [
            None,
            Some(SourceKind::VtuAscii),
            Some(SourceKind::SolverResult),
        ] {
            let answers = summarize_dataset(&dataset, None, None, source);
            for (answer, label, unit) in [
                (&answers[0], "Highest stress", " Pa"),
                (&answers[1], "Max movement", " m"),
            ] {
                assert_eq!(answer.label, label);
                assert!(answer.value_text.ends_with(unit), "{}", answer.value_text);
                assert!(!answer.exact_tooltip.contains("does not give units"));
            }
        }
    }

    #[test]
    fn static_frd_answers_change_with_each_result_step() {
        for name in ["tetra-ascii.frd", "tetra-binary.frd"] {
            let file = result_fixture(&format!("frd/{name}"));
            let frames = isogaze_core::formats::read_frd_frames(&file, 1).unwrap();
            assert_eq!(frames.len(), 2);
            let mut cache = AnswersCache::default();
            for (frame, (stress, movement)) in frames.iter().zip([("4", "0.005"), ("8", "0.01")]) {
                let answers = cache.answers(&frame.dataset, None, None, None);
                assert_eq!(answers.len(), 2);
                assert_result(&answers[0], "Highest stress", stress);
                assert_result(&answers[1], "Max movement", movement);
            }
        }
    }

    #[test]
    fn key_results_follow_the_displayed_frd_step_in_the_window() {
        let mut app = opened("../frd/tetra-ascii.frd");
        let context = egui::Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        let mut paint = |app: &mut crate::app::DesktopApp| {
            let screen = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            };
            context.run_ui(screen, |ui| eframe::App::ui(app, ui, &mut frame))
        };
        let first = Arc::clone(&app.time.series().unwrap().frames[0].dataset);
        let second = Arc::clone(&app.time.series().unwrap().frames[1].dataset);
        paint(&mut app).textures_delta.clear();
        assert!(
            app.key_answers_cache
                .dataset
                .ptr_eq(&Arc::downgrade(&first))
        );

        let (index, time, request) = app.time.request_index(1).unwrap();
        app.seek_to_time_frame(index, time, request, std::time::Duration::ZERO);
        wait_desktop_idle(&mut app, 20);
        paint(&mut app).textures_delta.clear();
        assert!(
            app.key_answers_cache
                .dataset
                .ptr_eq(&Arc::downgrade(&second))
        );
        assert_result(&app.key_answers_cache.answers[0], "Highest stress", "8");
        assert_result(&app.key_answers_cache.answers[1], "Max movement", "0.01");
    }

    #[test]
    fn a_solved_mode_shows_its_frequency_and_the_requested_outputs() {
        let evidence: isogaze_pipeline::GeneralEvidence =
            serde_json::from_value(serde_json::json!({
                "capability": "natural-frequencies",
                "outputs": {"first_bending": {
                    "unit": "Hz", "value": 26.27, "relative_accuracy": 0.02
                }},
                "analysis": "frequency",
                "frequencies_hz": [26.27, 49.2],
                "effective_mass_kg": [[0.0, 0.0, 0.1], [0.0, 0.1, 0.0]],
                "moving_mass_kg": [0.2, 0.2, 0.2],
                "midside_deviation": [0.01, 0.01]
            }))
            .unwrap();
        let shown = (Association::Point, "mode_002_shape".into());
        let answers = requested_answers(&evidence, Some(&shown));
        assert_eq!(answers.len(), 2);
        assert_eq!(answers[0].label, "Mode 2, size is relative");
        assert_eq!(answers[0].value_text, "49.2 Hz");
        assert_eq!(answers[1].value_text, "26.27 Hz");
    }

    #[test]
    fn real_frd_modes_report_their_own_frequency_and_have_no_absolute_movement() {
        let file = result_fixture("frd/quadratic/curved-modal.frd");
        let frames = isogaze_core::formats::read_frd_frames(&file, 1).unwrap();
        assert_eq!(frames.len(), 3);
        for (frame, frequency) in frames
            .iter()
            .zip(["410403.1549", "539119.4498", "568926.4009"])
        {
            let active = (Association::Point, "DISP magnitude".into());
            let answers = summarize_dataset(&frame.dataset, Some(&active), None, None);
            assert_eq!(answers.len(), 1);
            assert_result(
                &answers[0],
                "Mode shape, size is relative",
                &format!("Frequency {frequency}"),
            );
            assert!(answers[0].field_binding.is_none());
        }
    }

    #[test]
    fn exact_stress_and_displacement_aliases_include_structural_u() {
        let app = opened("f-cube.vtu");
        let mut mesh = app.active_dataset.as_deref().unwrap().clone();
        for (stress, movement) in [
            ("von Mises", "DISP"),
            ("vonMises", "Displacement"),
            ("S_Mises", "U"),
            ("SMises", "displacement_Magnitude"),
        ] {
            mesh.fields = vec![
                Field {
                    name: stress.into(),
                    association: Association::Cell,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F64(
                        vec![42.0; mesh.cells.types.len()].into(),
                    ),
                },
                Field {
                    name: movement.into(),
                    association: Association::Point,
                    components: 3,
                    values: isogaze_core::NumericBuffer::F64(
                        [3.0, 4.0, 0.0].repeat(mesh.points.len()).into(),
                    ),
                },
            ]
            .into();
            let answers = summarize_dataset(&mesh, None, None, None);
            assert_eq!(answers.len(), 2);
            assert_result(&answers[0], "Highest stress", "42");
            assert_result(&answers[1], "Max movement", "5");
        }
    }

    #[test]
    fn shear_strain_and_ambiguous_u_keep_their_field_names() {
        let app = opened("f-cube.vtu");
        let mut mesh = app.active_dataset.as_deref().unwrap().clone();
        for (name, components, sample) in [
            ("Von Mises Strain", 1, &[7.0][..]),
            ("stress_xy", 1, &[7.0][..]),
            ("U", 3, &[2.0, 3.0, 6.0][..]),
            ("Velocity_U", 3, &[2.0, 3.0, 6.0][..]),
        ] {
            mesh.fields = vec![Field {
                name: name.into(),
                association: Association::Point,
                components,
                values: isogaze_core::NumericBuffer::F64(sample.repeat(mesh.points.len()).into()),
            }]
            .into();
            let active = (Association::Point, name.into());
            let answers = summarize_dataset(&mesh, Some(&active), None, None);
            assert_eq!(answers.len(), 1);
            assert_result(&answers[0], &format!("Highest {name}"), "7");
        }
    }

    #[test]
    fn vtk_and_gmsh_read_named_fields_used_in_key_results() {
        use isogaze_core::formats::{Format, read_mesh_bytes};

        let vtk = br#"<?xml version="1.0"?>
<VTKFile type="UnstructuredGrid" version="1.0" byte_order="LittleEndian"><UnstructuredGrid>
<Piece NumberOfPoints="3" NumberOfCells="1">
<PointData><DataArray type="Float64" Name="Displacement" NumberOfComponents="3" format="ascii">3 4 0 0 0 0 0 0 1</DataArray></PointData>
<CellData><DataArray type="Float64" Name="Von Mises" format="ascii">42</DataArray></CellData>
<Points><DataArray type="Float64" NumberOfComponents="3" format="ascii">0 0 0 1 0 0 0 1 0</DataArray></Points>
<Cells><DataArray type="Int64" Name="connectivity" format="ascii">0 1 2</DataArray>
<DataArray type="Int64" Name="offsets" format="ascii">3</DataArray>
<DataArray type="UInt8" Name="types" format="ascii">5</DataArray></Cells>
</Piece></UnstructuredGrid></VTKFile>"#;
        let gmsh = br#"$MeshFormat
2.2 0 8
$EndMeshFormat
$Nodes
3
3 0 0 0
8 1 0 0
16 0 1 0
$EndNodes
$Elements
1
20 2 0 3 8 16
$EndElements
$NodeData
1
"U"
1
0.0
3
0
3
3
16 0 0 1
3 3 4 0
8 0 0 0
$EndNodeData
$ElementData
1
"S_Mises"
1
0.0
3
0
1
1
20 42
$EndElementData
$ElementData
1
"S_Mises"
1
1.0
3
1
1
1
20 420
$EndElementData
"#;
        for (format, contents) in [
            (Format::Vtu, vtk.as_slice()),
            (Format::Msh, gmsh.as_slice()),
        ] {
            let dataset = read_mesh_bytes(contents, format, 1).unwrap();
            let answers = summarize_dataset(&dataset, None, None, None);
            assert_eq!(answers.len(), 2, "{format:?}");
            assert_result(&answers[0], "Highest stress", "42");
            assert_result(&answers[1], "Max movement", "5");
        }
    }

    #[test]
    fn exodus_import_reports_stress_and_displacement() {
        if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
            isogaze_test_support::skip("the Exodus Key results test: set ISOGAZE_VTK_PYTHON");
            return;
        }
        let mut app = opened("../phase-04/tetra-stress.e");
        app.wait_for_the_picture();
        assert_eq!(
            app.source_kind,
            Some(SourceKind::Exodus),
            "{:?}",
            app.status_banner
        );
        let dataset = app.active_dataset.as_deref().unwrap();
        let answers = summarize_dataset(dataset, None, None, app.source_kind);
        assert_eq!(answers.len(), 2);
        assert_result(&answers[0], "Highest stress", "42");
        assert_result(&answers[1], "Max movement", "5");
    }

    #[test]
    fn review_5_a_marker_clears_when_the_displayed_dataset_changes() {
        let mut app = opened("f-cube.vtu");
        app.focus_marker = Some(FocusMarker {
            position: [0.0; 3],
            label: "Highest stress: 170 MPa".into(),
        });
        let mut next = app.active_dataset.as_ref().unwrap().as_ref().clone();
        next.source_generation += 1;
        app.replace_display_dataset(std::sync::Arc::new(next));
        assert!(app.focus_marker.is_none());
    }

    #[test]
    fn review_20_undo_prefers_the_newer_filter_edit_over_old_camera_focus() {
        let mut app = opened("f-cube.vtu");
        app.camera.yaw = 0.0;
        app.focus_camera_on_point([0.0, 0.5, 0.5]);
        assert!(!app.camera_undo.is_empty());
        app.camera.orbit(0.12, 0.06);
        let camera = app.camera;
        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 10);
        assert_eq!(app.outline.nodes().len(), 2);
        app.perform_undo();
        wait_desktop_idle(&mut app, 10);
        assert_eq!(app.outline.nodes().len(), 1);
        assert_eq!(app.camera, camera);
    }

    #[test]
    fn review_21_reversed_boundaries_keep_their_flow_direction() {
        let app = opened("f-cube.vtu");
        let opening = |name: &str, flow| isogaze_core::flow::FlowOpening {
            name: name.into(),
            area_m2: 1.0,
            mean_pressure_pa: 1.0,
            outward_flow_m3_s: Some(flow),
        };
        let balance =
            isogaze_core::flow::boundary_flow(opening("inlet", 0.01), opening("outlet", -0.01))
                .unwrap();
        let answers = summarize_dataset(
            app.active_dataset.as_deref().unwrap(),
            None,
            Some(&balance),
            None,
        );
        let inlet = answers
            .iter()
            .find(|answer| answer.label == "Flow in")
            .unwrap();
        let outlet = answers
            .iter()
            .find(|answer| answer.label == "Flow out")
            .unwrap();
        assert_eq!(inlet.value_text, "-0.01 m³/s");
        assert_eq!(outlet.value_text, "-0.01 m³/s");
        assert!(inlet.exact_tooltip.contains("out of domain"));
        assert!(outlet.exact_tooltip.contains("into domain"));
    }

    #[test]
    fn review_22_shear_and_hydrostatic_tensors_are_not_labeled_as_scalar_stress() {
        let app = opened("f-cube.vtu");
        for stress in [
            [0., 0., 0., 100e6, 0., 0.],
            [100e6, 100e6, 100e6, 0., 0., 0.],
        ] {
            let mut mesh = app.active_dataset.as_ref().unwrap().as_ref().clone();
            let mut fields = mesh.fields.to_vec();
            fields.push(Field {
                name: "stress_pa".into(),
                association: Association::Point,
                components: 6,
                values: isogaze_core::NumericBuffer::F64(stress.repeat(mesh.points.len()).into()),
            });
            mesh.fields = fields.into();
            let answers = summarize_dataset(&mesh, None, None, None);
            assert!(
                answers
                    .iter()
                    .all(|answer| answer.label != "Highest stress")
            );
        }
    }

    #[test]
    fn review_25_repaints_reuse_answers_until_the_dataset_field_or_boundary_changes() {
        let app = opened("f-cube.vtu");
        let mesh = app.active_dataset.as_ref().unwrap();
        let mut cache = AnswersCache::default();
        let first = cache.answers(mesh, None, None, None);
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &cache.answers(mesh, None, None, None)
        ));
        let next = std::sync::Arc::new(mesh.as_ref().clone());
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &cache.answers(&next, None, None, None)
        ));
        let field = (Association::Point, "pressure".to_owned());
        let old = cache.answers(&next, None, None, None);
        assert!(!std::sync::Arc::ptr_eq(
            &old,
            &cache.answers(&next, Some(&field), None, None)
        ));
        let opening = |name: &str, flow| isogaze_core::flow::FlowOpening {
            name: name.into(),
            area_m2: 1.0,
            mean_pressure_pa: 1.0,
            outward_flow_m3_s: Some(flow),
        };
        let balance =
            isogaze_core::flow::boundary_flow(opening("inlet", -0.01), opening("outlet", 0.01))
                .unwrap();
        let old = cache.answers(&next, Some(&field), None, None);
        assert!(!Arc::ptr_eq(
            &old,
            &cache.answers(&next, Some(&field), Some(&balance), None)
        ));
    }

    #[test]
    fn key_results_describe_the_selected_model_while_a_filter_replaces_it_in_the_view() {
        let mut app = opened("f-cube.vtu");
        let model = Arc::clone(app.active_dataset.as_ref().unwrap());
        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 10);
        assert!(!Arc::ptr_eq(
            &app.render_snapshot.as_ref().unwrap().dataset,
            &model
        ));
        let source = app.outline.source_node_id().unwrap();
        app.outline.select_node(source);
        let screen = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        };
        let mut frame = eframe::Frame::_new_kittest();
        let mut output =
            egui::Context::default().run_ui(screen, |ui| eframe::App::ui(&mut app, ui, &mut frame));
        output.textures_delta.clear();
        assert!(
            app.key_answers_cache
                .dataset
                .ptr_eq(&Arc::downgrade(&model))
        );
    }

    #[test]
    fn key_results_stay_fixed_when_coloring_switches_between_point_and_cell() {
        let ds = Dataset {
            pieces_of: None,
            schema_version: 1,
            source_generation: 1,
            mode_shape: None,
            points: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into(),
            cells: isogaze_core::CellBlock {
                types: vec![5].into(),
                offsets: vec![3].into(),
                connectivity: vec![0, 1, 2].into(),
            },
            fields: vec![
                isogaze_core::Field {
                    name: "speed_m_s".into(),
                    association: Association::Point,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F64(
                        vec![6.68032e-5, 0.008, 0.0168229].into(),
                    ),
                },
                isogaze_core::Field {
                    name: "speed_m_s".into(),
                    association: Association::Cell,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F64(vec![0.0174956].into()),
                },
            ]
            .into(),
        };
        let point_active = (Association::Point, "speed_m_s".to_owned());
        let cell_active = (Association::Cell, "speed_m_s".to_owned());
        let point_answers = summarize_dataset(&ds, Some(&point_active), None, None);
        let cell_answers = summarize_dataset(&ds, Some(&cell_active), None, None);
        assert_eq!(point_answers[0].label, "Highest speed");
        assert_eq!(point_answers[0].value_text, "0.0175 m/s");
        assert_eq!(cell_answers[0].label, "Highest speed");
        assert_eq!(cell_answers[0].value_text, "0.0175 m/s");
        assert!(point_answers[0].exact_tooltip.contains("cell values"));
        assert!(point_answers[0].exact_tooltip.contains("0.01682 m/s"));
    }

    #[test]
    fn minimum_fatigue_life_locates_the_lowest_life_point() {
        let ds = Dataset {
            pieces_of: None,
            schema_version: 1,
            source_generation: 1,
            mode_shape: None,
            points: vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [4.0, 5.0, 6.0]].into(),
            cells: isogaze_core::CellBlock {
                types: vec![5].into(),
                offsets: vec![3].into(),
                connectivity: vec![0, 1, 2].into(),
            },
            fields: vec![Field {
                name: "fatigue_life_cycles".into(),
                association: Association::Point,
                components: 1,
                values: isogaze_core::NumericBuffer::F64(vec![1e7, 5000.0, 9e7].into()),
            }]
            .into(),
        };
        let answers = summarize_dataset(&ds, None, None, None);
        assert_eq!(answers[0].label, "Minimum fatigue life");
        assert_eq!(answers[0].value_text, "5000 cycles");
        assert_eq!(answers[0].location, Some([1.0, 2.0, 3.0]));
    }

    #[test]
    fn phase14_requested_answers_cover_prestressed_fatigue_and_vibration() {
        let prestressed: isogaze_pipeline::GeneralEvidence =
            serde_json::from_value(serde_json::json!({
                "capability": "prestressed-modes",
                "outputs": {},
                "analysis": "prestressed_modes",
                "frequencies_hz": [11.92, 74.6],
                "effective_mass_kg": [[0.0, 0.0, 0.5], [0.0, 0.0, 0.2]],
                "moving_mass_kg": [1.0, 1.0, 1.0],
                "midside_deviation": [0.01, 0.01],
                "preload_net_force_n": 0.01,
                "preload_force_scale_n": 1000.0,
                "operating_speed_hz": 8.0,
                "is_cyclic_symmetry": false
            }))
            .unwrap();
        let shown = (Association::Point, "mode_001_shape".into());
        let answers = requested_answers(&prestressed, Some(&shown));
        assert_eq!(answers[0].label, "Mode 1, size is relative");
        assert_eq!(answers[0].value_text, "11.92 Hz");
        assert!(answers.iter().any(|a| a.label == "Operating speed"));

        let fatigue: isogaze_pipeline::GeneralEvidence =
            serde_json::from_value(serde_json::json!({
                "capability": "fatigue-life",
                "outputs": {},
                "analysis": "fatigue",
                "min_life_cycles": 701156.0,
                "median_life_cycles": 1024000.0,
                "max_damage": 0.12,
                "min_safety_factor": 1.8,
                "critical_point_m": [0.25, 0.0, 0.01],
                "critical_stress_pa": 1.25e8,
                "is_singular_corner": true,
                "singular_cause": "support edge",
                "survival_probability": 0.95,
                "scatter_log10_std": 0.1
            }))
            .unwrap();
        let answers = requested_answers(&fatigue, None);
        assert!(answers[0].label.contains("singular"));
        assert_eq!(answers[0].location, Some([0.25, 0.0, 0.01]));
    }
}
