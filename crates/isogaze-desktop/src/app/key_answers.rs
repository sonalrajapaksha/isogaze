use isogaze_core::{Association, Dataset, Field};

use super::wording;
use crate::render::{VectorDisplay, field_unit};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyAnswer {
    pub(crate) label: String,
    pub(crate) value_text: String,
    pub(crate) exact_tooltip: String,
    pub(crate) location: Option<[f64; 3]>,
    pub(crate) field_binding: (Association, String),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FocusMarker {
    pub(crate) position: [f64; 3],
    pub(crate) label: String,
}

struct FieldExtremes {
    min: f64,
    max: f64,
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
        VectorDisplay::Y => at(1.min(c - 1)),
        VectorDisplay::Z => at(2.min(c - 1)),
    }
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

pub(crate) fn summarize_dataset(
    dataset: &Dataset,
    active_field: Option<&(Association, String)>,
    boundary_flow: Option<&isogaze_core::flow::BoundaryFlow>,
) -> Vec<KeyAnswer> {
    let mut answers = Vec::new();

    if let Some(speed) = find_field(dataset, &["speed", "mag(u)"], Some(1))
        .or_else(|| find_field(dataset, &["velocity", "u"], Some(3)))
        && let Some(ext) = field_extremes(dataset, speed, VectorDisplay::Magnitude)
    {
        let unit = field_unit(&speed.name).or(Some("m/s"));
        answers.push(KeyAnswer {
            label: "Highest speed".to_owned(),
            value_text: wording::format_with_unit(ext.max, unit),
            exact_tooltip: format!(
                "{}: {}{}",
                wording::field_display_name(&speed.name),
                wording::format_exact_with_unit(ext.max, unit),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (speed.association, speed.name.clone()),
        });
    }

    if let Some(balance) = boundary_flow {
        let pressure = (Association::Point, "pressure_pa".to_owned());
        let velocity = (Association::Point, "velocity_m_s".to_owned());
        let row = |label: &str, value, unit, exact_tooltip, field_binding| KeyAnswer {
            label: label.to_owned(),
            value_text: wording::format_with_unit(value, Some(unit)),
            exact_tooltip,
            location: None,
            field_binding,
        };
        answers.push(row(
            "Pressure drop",
            balance.pressure_drop_pa,
            "Pa",
            format!(
                "Inlet {}: {} Pa (area-weighted mean)\nOutlet {}: {} Pa (area-weighted mean)",
                balance.inlet.name,
                balance.inlet.mean_pressure_pa,
                balance.outlet.name,
                balance.outlet.mean_pressure_pa,
            ),
            pressure,
        ));
        for (label, opening) in [
            ("Inlet flow", &balance.inlet),
            ("Outlet flow", &balance.outlet),
        ] {
            if let Some(flow) = opening.outward_flow_m3_s {
                answers.push(row(
                    label,
                    flow,
                    "m³/s",
                    format!("{}: {flow} m³/s, positive outward", opening.name),
                    velocity.clone(),
                ));
            }
        }
        if let Some(net) = balance.net_outward_flow_m3_s {
            answers.push(row(
                "Net outward flow",
                net,
                "m³/s",
                match balance.relative_imbalance {
                    Some(relative) => format!(
                        "Inlet and outlet sum: {net} m³/s\nRelative imbalance: {}%",
                        100. * relative
                    ),
                    None => format!("Inlet and outlet sum: {net} m³/s"),
                },
                velocity,
            ));
        }
    } else if let Some(pressure) = find_field(dataset, &["pressure", "p"], Some(1))
        && let Some(ext) = field_extremes(dataset, pressure, VectorDisplay::Magnitude)
    {
        let unit = field_unit(&pressure.name);
        answers.push(KeyAnswer {
            label: "Pressure range".to_owned(),
            value_text: wording::format_with_unit(ext.max - ext.min, unit),
            exact_tooltip: format!(
                "Minimum {}\nMaximum {}{}",
                wording::format_exact_with_unit(ext.min, unit),
                wording::format_exact_with_unit(ext.max, unit),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (pressure.association, pressure.name.clone()),
        });
    }

    if let Some(stress) = find_field(dataset, &["von_mises", "stress"], None)
        && let Some(ext) = field_extremes(dataset, stress, VectorDisplay::Magnitude)
    {
        let unit = field_unit(&stress.name);
        answers.push(KeyAnswer {
            label: "Highest stress".to_owned(),
            value_text: wording::format_with_unit(ext.max, unit),
            exact_tooltip: format!(
                "{}: {}{}",
                wording::field_display_name(&stress.name),
                wording::format_exact_with_unit(ext.max, unit),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (stress.association, stress.name.clone()),
        });
    }

    if let Some(disp) = find_field(dataset, &["displacement", "disp"], None)
        && let Some(ext) = field_extremes(dataset, disp, VectorDisplay::Magnitude)
    {
        let unit = field_unit(&disp.name);
        answers.push(KeyAnswer {
            label: "Max movement".to_owned(),
            value_text: wording::format_with_unit(ext.max, unit),
            exact_tooltip: format!(
                "{}: {}{}",
                wording::field_display_name(&disp.name),
                wording::format_exact_with_unit(ext.max, unit),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (disp.association, disp.name.clone()),
        });
    }

    if let Some(temp) = find_field(dataset, &["temperature", "temp", "t"], Some(1))
        && (temp.name.len() != 1 || temp.name == "T")
        && let Some(ext) = field_extremes(dataset, temp, VectorDisplay::Magnitude)
    {
        let unit = field_unit(&temp.name);
        answers.push(KeyAnswer {
            label: "Peak temperature".to_owned(),
            value_text: wording::format_with_unit(ext.max, unit),
            exact_tooltip: format!(
                "Range: {} to {}{}",
                wording::format_exact_with_unit(ext.min, unit),
                wording::format_exact_with_unit(ext.max, unit),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (temp.association, temp.name.clone()),
        });
    }

    if answers.is_empty()
        && let Some((assoc, name)) = active_field
        && let Some(field) = dataset.field(*assoc, name)
        && let Some(ext) = field_extremes(dataset, field, VectorDisplay::Magnitude)
    {
        let unit = field_unit(&field.name);
        answers.push(KeyAnswer {
            label: format!("Highest {}", wording::field_display_name(&field.name)),
            value_text: wording::format_with_unit(ext.max, unit),
            exact_tooltip: format!(
                "Min: {}\nMax: {}{}",
                wording::format_exact_with_unit(ext.min, unit),
                wording::format_exact_with_unit(ext.max, unit),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (field.association, field.name.clone()),
        });
    }

    answers
}
