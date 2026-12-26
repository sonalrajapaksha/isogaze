use isogaze_core::graph::{Node, NodeId, Operation};
use isogaze_core::{Association, Dataset, Field};

use crate::outline::NodeStatus;
use crate::render::field_unit;
use crate::review_text;

pub(crate) fn mode_of_shape(raw_name: &str) -> Option<usize> {
    raw_name
        .strip_prefix("mode_")?
        .strip_suffix("_shape")?
        .parse()
        .ok()
}

pub(crate) fn display_field_unit(raw_name: &str) -> Option<&'static str> {
    if let Some(unit) = field_unit(raw_name) {
        return Some(unit);
    }
    [
        ("_rad_s", "rad/s"),
        ("_cycles", "cycles"),
        ("_hz", "Hz"),
        ("_n", "N"),
        ("_j", "J"),
        ("_w", "W"),
    ]
    .into_iter()
    .find_map(|(suffix, unit)| raw_name.ends_with(suffix).then_some(unit))
}

pub(crate) fn field_display_name(raw_name: &str) -> String {
    if let Some(stem) = raw_name.strip_suffix("_vorticity") {
        return match field_unit(stem) {
            Some("m/s") => "Vorticity (1/s)".to_owned(),
            _ => "Vorticity".to_owned(),
        };
    }
    if let Some(stem) = raw_name.strip_suffix("_divergence") {
        return match field_unit(stem) {
            Some("m/s") => "Divergence (1/s)".to_owned(),
            _ => "Divergence".to_owned(),
        };
    }
    if let Some(stem) = raw_name.strip_suffix("_q_criterion") {
        return match field_unit(stem) {
            Some("m/s") => "Q-criterion (1/s²)".to_owned(),
            _ => "Q-criterion".to_owned(),
        };
    }
    if let Some(stem) = raw_name.strip_suffix("_gradient") {
        let base_unit = field_unit(stem);
        let base = if stem == "U" {
            "Velocity".into()
        } else {
            review_text::readable_parameter(stem, base_unit)
        };
        return match base_unit {
            Some("m/s") => format!("{base} gradient (1/s)"),
            Some(u) => format!("{base} gradient ({u}/m)"),
            None => format!("{base} gradient"),
        };
    }
    if let Some(mode) = mode_of_shape(raw_name) {
        return format!("Mode {mode} shape (scaled to 1)");
    }
    let unit = display_field_unit(raw_name);
    let base = match raw_name {
        "U" => "Velocity".to_owned(),
        "p" => "Pressure".to_owned(),
        "T" | "TEMP" | "NT" => "Temperature".to_owned(),
        "mag(U)" => "Speed".to_owned(),
        "DISP" => "Displacement".to_owned(),
        "STRESS" => "Stress".to_owned(),
        "TOSTRAIN" | "STRAIN" => "Strain".to_owned(),
        "FORC" => "Force".to_owned(),
        "PEEQ" | "plastic_strain" => "Plastic strain".to_owned(),
        "inelastic_strain" => "Inelastic strain".to_owned(),
        "MISES" | "Mises" | "von_mises_pa" | "von_mises" | "von_mises_stress_pa" => {
            "Von Mises stress".to_owned()
        }
        "contact_pressure_pa" => "Contact pressure".to_owned(),
        "fatigue_life_cycles" => "Fatigue life".to_owned(),
        "fatigue_log10_life" => "Fatigue life (log10 cycles)".to_owned(),
        "fatigue_damage" => "Fatigue damage".to_owned(),
        "von_mises_1sigma_pa" => "Von Mises stress 1σ".to_owned(),
        "von_mises_2sigma_pa" => "Von Mises stress 2σ".to_owned(),
        "von_mises_3sigma_pa" => "Von Mises stress 3σ".to_owned(),
        "rms_von_mises_stress_pa" => "RMS von Mises stress".to_owned(),
        "rms_displacement_m" | "rms_displacement_magnitude_m" => "RMS displacement".to_owned(),
        "rms_stress_pa" => "RMS stress".to_owned(),
        "spectrum_von_mises_stress_pa" => "Spectrum von Mises stress".to_owned(),
        "spectrum_displacement_m" | "spectrum_displacement_magnitude_m" => {
            "Spectrum displacement".to_owned()
        }
        "spectrum_stress_pa" => "Spectrum stress".to_owned(),
        "peak_von_mises_stress_pa" => "Peak von Mises stress".to_owned(),
        "peak_displacement_m" | "peak_displacement_magnitude_m" => "Peak displacement".to_owned(),
        "peak_stress_pa" => "Peak stress".to_owned(),
        "peak_amplitude_m" => "Peak amplitude".to_owned(),
        "nodal_force_n" => "Nodal force".to_owned(),
        _ => review_text::readable_parameter(raw_name, unit),
    };
    match unit {
        Some(u) if !u.is_empty() => format!("{base} ({u})"),
        _ => base,
    }
}

pub(crate) fn field_display_label(
    dataset: &Dataset,
    association: Association,
    raw_name: &str,
) -> String {
    let has_both = dataset.field(Association::Point, raw_name).is_some()
        && dataset.field(Association::Cell, raw_name).is_some();
    let label = field_display_name(raw_name);
    if !has_both {
        return label;
    }
    let assoc = match association {
        Association::Point => "points",
        Association::Cell => "cells",
    };
    format!("{label}, {assoc}")
}

pub(crate) fn association_note(association: Association) -> &'static str {
    match association {
        Association::Cell => "Cell values are what the solver computed.",
        Association::Point => "Point values are averaged for smooth colors.",
    }
}

pub(crate) fn field_tooltip(field: &Field) -> String {
    let association = match field.association {
        Association::Point => "Point field",
        Association::Cell => "Cell field",
    };
    let kind = match field.components {
        1 => "scalar".to_owned(),
        3 => "three-component vector".to_owned(),
        9 if field.name.ends_with("_gradient") => "3 × 3 tensor".to_owned(),
        count => format!("{count}-component field"),
    };
    format!(
        "{} · {association}, {kind}\n{}",
        review_text::clean(&field.name),
        association_note(field.association),
    )
}

pub(crate) fn format_number(value: f64) -> String {
    if !value.is_finite() {
        return review_text::number(value);
    }
    if value == 0.0 {
        return "0".to_owned();
    }
    let abs = value.abs();
    if (1e-3..1e5).contains(&abs) {
        let digits = 4usize;
        let magnitude = abs.log10().floor() as isize;
        let decimals = (digits as isize - 1 - magnitude).max(0) as usize;
        let formatted = format!("{value:.decimals$}");
        trim_decimal_zeros(&formatted)
    } else {
        let formatted = format!("{value:.3e}");
        clean_scientific(&formatted)
    }
}

fn trim_decimal_zeros(text: &str) -> String {
    if !text.contains('.') {
        return text.to_owned();
    }
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn clean_scientific(text: &str) -> String {
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return text.to_owned();
    };
    format!("{}e{exponent}", trim_decimal_zeros(mantissa))
}

pub(crate) fn format_with_unit(value: f64, unit: Option<&str>) -> String {
    let text = format_number(value);
    match unit {
        Some(u) if !u.is_empty() => format!("{text} {u}"),
        _ => text,
    }
}

pub(crate) fn format_exact_with_unit(value: f64, unit: Option<&str>) -> String {
    let text = review_text::number(value);
    match unit {
        Some(u) if !u.is_empty() => format!("{text} {u}"),
        _ => text,
    }
}

pub(crate) fn node_status_label(status: NodeStatus) -> &'static str {
    match status {
        NodeStatus::Committed => "Up to date",
        NodeStatus::Dirty | NodeStatus::Stale => "Needs to run",
        NodeStatus::Running => "Updating",
        NodeStatus::Failed => "Failed",
        NodeStatus::Skipped => "Skipped",
    }
}

pub(crate) fn node_kind_key(op: &Operation) -> &'static str {
    match op {
        Operation::Source { .. } => "source",
        Operation::Surface => "surface",
        Operation::Slice { .. } => "slice",
        Operation::Clip(_) => "clip",
        Operation::Contour { .. } => "contour",
        Operation::Threshold { .. } => "threshold",
        Operation::Streamlines { .. } => "streamlines",
        Operation::Calculator(_) => "calculator",
        Operation::Derivative(_) => "derivative",
        Operation::Convert { .. } => "convert",
        Operation::Integrate => "integrate",
        Operation::Warp(_) => "warp",
        Operation::Probe { .. } => "probe",
    }
}

pub(crate) fn clean_node_label(
    node: &Node,
    all_nodes: &[Node],
    source_name: Option<&str>,
) -> String {
    let key = node_kind_key(&node.operation);
    let mut same_kind_before = 0usize;
    let mut same_kind_total = 0usize;
    for candidate in all_nodes {
        if node_kind_key(&candidate.operation) == key {
            if candidate.id == node.id {
                same_kind_before = same_kind_total;
            }
            same_kind_total += 1;
        }
    }
    let index = same_kind_before + 1;
    let numbered = |name: &str, always_number: bool| {
        if always_number || same_kind_total > 1 {
            format!("{name} {index}")
        } else {
            name.to_owned()
        }
    };
    match &node.operation {
        Operation::Source { .. } => source_name
            .filter(|name| !name.is_empty())
            .map_or_else(|| "Model".to_owned(), str::to_owned),
        Operation::Surface => numbered("Surface", false),
        Operation::Slice { .. } => numbered("Slice", true),
        Operation::Clip(_) => numbered("Clip", true),
        Operation::Contour { .. } => numbered("Contour", true),
        Operation::Threshold { .. } => numbered("Threshold", true),
        Operation::Streamlines { .. } => numbered("Streamlines", false),
        Operation::Calculator(calc) => {
            if calc.name.trim().is_empty() {
                numbered("Calculator", true)
            } else {
                calc.name.clone()
            }
        }
        Operation::Derivative(deriv) => {
            let kind = match deriv.quantity {
                isogaze_core::operators::DerivativeKind::Gradient => "Gradient",
                isogaze_core::operators::DerivativeKind::Divergence => "Divergence",
                isogaze_core::operators::DerivativeKind::Vorticity => "Vorticity",
                isogaze_core::operators::DerivativeKind::QCriterion => "Q-criterion",
            };
            numbered(kind, false)
        }
        Operation::Convert { to } => match to {
            Association::Point => numbered("Cells to Points", false),
            Association::Cell => numbered("Points to Cells", false),
        },
        Operation::Integrate => numbered("Integrate", false),
        Operation::Warp(_) => numbered("Deformed shape", false),
        Operation::Probe { .. } => numbered("Probe", true),
    }
}

pub(crate) fn clean_node_tooltip(node: &Node, dataset: Option<&Dataset>) -> String {
    match &node.operation {
        Operation::Source { generation } => {
            if let Some(ds) = dataset {
                format!(
                    "Source data · {} points, {} cells (generation {generation})",
                    ds.points.len(),
                    ds.cells.types.len()
                )
            } else {
                format!("Source data (generation {generation})")
            }
        }
        Operation::Surface => "Outer boundary surface".to_owned(),
        Operation::Slice {
            field,
            normal,
            offset,
        } => {
            let label = if field.is_empty() {
                "Slice plane".into()
            } else {
                format!("Slice on {}", field_display_name(field))
            };
            format!(
                "{label} · normal [{}, {}, {}], offset {}",
                format_number(normal[0]),
                format_number(normal[1]),
                format_number(normal[2]),
                format_with_unit(*offset, Some("m")),
            )
        }
        Operation::Contour { field, value } => format!(
            "Contour on {} = {}",
            field_display_name(field),
            format_with_unit(*value, field_unit(field)),
        ),
        Operation::Threshold {
            field,
            minimum,
            maximum,
        } => {
            let unit = field_unit(field);
            format!(
                "Threshold on {} from {} to {}",
                field_display_name(field),
                format_with_unit(*minimum, unit),
                format_with_unit(*maximum, unit),
            )
        }
        Operation::Streamlines { field, .. } => {
            format!("Streamlines traced along {}", field_display_name(field))
        }
        Operation::Clip(_) => "Clip model by plane, box, or sphere".to_owned(),
        Operation::Calculator(calc) => format!("Compute {} = {}", calc.name, calc.formula),
        Operation::Derivative(deriv) => format!(
            "Derivative of {} → {}",
            field_display_name(&deriv.field),
            deriv.output_name()
        ),
        Operation::Convert { to } => match to {
            Association::Point => "Average cell values onto points".to_owned(),
            Association::Cell => "Average point values onto cells".to_owned(),
        },
        Operation::Integrate => "Integrate fields over volume, area, or length".to_owned(),
        Operation::Warp(_) => "Warp geometry by vector or scalar field".to_owned(),
        Operation::Probe { point } => format!(
            "Point probe at ({}, {}, {}) m",
            format_number(point[0]),
            format_number(point[1]),
            format_number(point[2]),
        ),
    }
}

pub(crate) fn node_label_by_id(
    id: NodeId,
    all_nodes: &[Node],
    source_name: Option<&str>,
) -> String {
    all_nodes.iter().find(|n| n.id == id).map_or_else(
        || "Missing".to_owned(),
        |n| clean_node_label(n, all_nodes, source_name),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_names_show_human_label_and_units() {
        assert_eq!(field_display_name("velocity_m_s"), "Velocity (m/s)");
        assert_eq!(field_display_name("speed_m_s"), "Speed (m/s)");
        assert_eq!(field_display_name("pressure_pa"), "Pressure (Pa)");
        assert_eq!(field_display_name("von_mises_pa"), "Von Mises stress (Pa)");
        assert_eq!(
            field_display_name("mode_003_shape"),
            "Mode 3 shape (scaled to 1)"
        );
        assert_eq!(field_display_name("U"), "Velocity");
        assert_eq!(field_display_name("p"), "Pressure");
        assert_eq!(
            field_display_name("fatigue_life_cycles"),
            "Fatigue life (cycles)"
        );
        assert_eq!(
            field_display_name("von_mises_3sigma_pa"),
            "Von Mises stress 3σ (Pa)"
        );
        assert_eq!(
            field_display_name("contact_pressure_pa"),
            "Contact pressure (Pa)"
        );
        assert_eq!(field_display_name("nodal_force_n"), "Nodal force (N)");
    }

    #[test]
    fn field_display_label_disambiguates_point_and_cell_pairs() {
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
                Field {
                    name: "speed_m_s".into(),
                    association: Association::Point,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F64(vec![0.1, 0.2, 0.3].into()),
                },
                Field {
                    name: "speed_m_s".into(),
                    association: Association::Cell,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F64(vec![0.25].into()),
                },
                Field {
                    name: "pressure_pa".into(),
                    association: Association::Point,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F64(vec![1.0, 2.0, 3.0].into()),
                },
            ]
            .into(),
        };
        assert_eq!(
            field_display_label(&ds, Association::Point, "speed_m_s"),
            "Speed (m/s), points"
        );
        assert_eq!(
            field_display_label(&ds, Association::Cell, "speed_m_s"),
            "Speed (m/s), cells"
        );
        assert_eq!(
            field_display_label(&ds, Association::Point, "pressure_pa"),
            "Pressure (Pa)"
        );
    }

    #[test]
    fn numbers_avoid_scientific_in_common_engineering_range() {
        assert_eq!(format_number(0.01682), "0.01682");
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(13.5), "13.5");
        assert_eq!(format_number(170.26), "170.3");
        assert_eq!(format_number(100.0), "100");
        assert_eq!(format_number(50000.0), "50000");
        assert_eq!(format_number(0.001), "0.001");
        assert_eq!(format_number(6.68e-5), "6.68e-5");
        assert_eq!(format_number(125000.0), "1.25e5");
    }
}
