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
        .or_else(|| find_field(dataset, &["velocity"], Some(3)))
        && let Some(unit) = field_unit(&speed.name)
        && let Some(ext) = field_extremes(dataset, speed, VectorDisplay::Magnitude)
    {
        answers.push(KeyAnswer {
            label: "Highest speed".to_owned(),
            value_text: wording::format_with_unit(ext.max, Some(unit)),
            exact_tooltip: format!(
                "{}: {}{}",
                wording::field_display_name(&speed.name),
                wording::format_exact_with_unit(ext.max, Some(unit)),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (speed.association, speed.name.clone()),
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
            field_binding,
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
        if let Some(inward) = balance.inlet.outward_flow_m3_s.map(|f| (-f).abs()) {
            answers.push(row(
                "Flow in",
                wording::format_with_unit(inward, Some("m³/s")),
                format!("Inlet {}: {inward} m³/s into domain", balance.inlet.name),
                velocity.clone(),
            ));
        }
        if let Some(outward) = balance.outlet.outward_flow_m3_s.map(f64::abs) {
            answers.push(row(
                "Flow out",
                wording::format_with_unit(outward, Some("m³/s")),
                format!(
                    "Outlet {}: {outward} m³/s out of domain",
                    balance.outlet.name
                ),
                velocity.clone(),
            ));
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
                field_binding: (pressure.association, pressure.name.clone()),
            });
        } else {
            answers.push(KeyAnswer {
                label: "Pressure".to_owned(),
                value_text: wording::format_with_unit(ext.max, Some(unit)),
                exact_tooltip: wording::format_exact_with_unit(ext.max, Some(unit)),
                location: ext.max_pos,
                field_binding: (pressure.association, pressure.name.clone()),
            });
        }
    }

    if let Some(stress) = find_field(dataset, &["von_mises", "stress"], None)
        && let Some(unit) = field_unit(&stress.name)
        && let Some(ext) = field_extremes(dataset, stress, VectorDisplay::Magnitude)
    {
        answers.push(KeyAnswer {
            label: "Highest stress".to_owned(),
            value_text: wording::format_with_unit(ext.max, Some(unit)),
            exact_tooltip: format!(
                "{}: {}{}",
                wording::field_display_name(&stress.name),
                wording::format_exact_with_unit(ext.max, Some(unit)),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (stress.association, stress.name.clone()),
        });
    }

    if let Some(disp) = find_field(dataset, &["displacement"], None)
        && let Some(unit) = field_unit(&disp.name)
        && let Some(ext) = field_extremes(dataset, disp, VectorDisplay::Magnitude)
    {
        answers.push(KeyAnswer {
            label: "Max movement".to_owned(),
            value_text: wording::format_with_unit(ext.max, Some(unit)),
            exact_tooltip: format!(
                "{}: {}{}",
                wording::field_display_name(&disp.name),
                wording::format_exact_with_unit(ext.max, Some(unit)),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (disp.association, disp.name.clone()),
        });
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
            field_binding: (temp.association, temp.name.clone()),
        });
    }

    if answers.is_empty()
        && let Some((assoc, name)) = active_field
        && let Some(field) = dataset.field(*assoc, name)
        && let Some(unit) = field_unit(&field.name)
        && let Some(ext) = field_extremes(dataset, field, VectorDisplay::Magnitude)
    {
        answers.push(KeyAnswer {
            label: format!("Highest {}", wording::field_display_name(&field.name)),
            value_text: wording::format_with_unit(ext.max, Some(unit)),
            exact_tooltip: format!(
                "Min: {}\nMax: {}{}",
                wording::format_exact_with_unit(ext.min, Some(unit)),
                wording::format_exact_with_unit(ext.max, Some(unit)),
                coord_tooltip(ext.max_pos),
            ),
            location: ext.max_pos,
            field_binding: (field.association, field.name.clone()),
        });
    }

    answers
}

impl super::DesktopApp {
    pub(super) fn can_undo(&self) -> bool {
        self.outline.can_undo() || !self.camera_undo.is_empty()
    }

    pub(super) fn perform_undo(&mut self) {
        if let Some(previous) = self.camera_undo.pop() {
            self.camera = previous;
            self.render_dirty = true;
            return;
        }
        self.outline.undo();
        self.rebuild_render_snapshot();
    }

    pub(super) fn focus_camera_on_point(&mut self, world: [f64; 3]) {
        let Some(snapshot) = self.render_snapshot.as_ref() else {
            return;
        };
        let Some(bounds) = crate::render::dataset_bounds(&snapshot.dataset) else {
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
        let size = [
            self.viewport_raster.physical_size[0].max(1) as f32,
            self.viewport_raster.physical_size[1].max(1) as f32,
        ];
        let projected = crate::render::world_projection(&self.camera, snapshot, size)(world);
        let in_frame = projected.is_some_and(|[x, y]| {
            x >= size[0] * 0.08 && x <= size[0] * 0.92 && y >= size[1] * 0.08 && y <= size[1] * 0.92
        });
        if facing >= 0.25 && in_frame {
            return;
        }
        self.camera_undo.push(self.camera);
        if self.camera_undo.len() > 16 {
            self.camera_undo.remove(0);
        }
        self.camera.yaw = rel[1].atan2(rel[0]);
        let raw_pitch = rel[2].atan2(horiz.max(1e-6)).clamp(-1.2, 1.2);
        self.camera.pitch = if raw_pitch.abs() < 0.28 {
            0.38
        } else {
            raw_pitch
        };
        self.camera.distance = self.camera.distance.max(snapshot.radius * 2.2);
        self.render_dirty = true;
    }
}
