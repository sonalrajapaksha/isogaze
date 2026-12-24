use std::sync::{
    Arc, Weak,
    mpsc::{Receiver, channel},
};

use isogaze_core::{Association, Dataset, Field, flow::BoundaryFlow};

use super::wording;
use crate::render::{Camera, VectorDisplay, field_unit};

const SUMMARIZED_AT_ONCE: usize = 100_000;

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
    ) -> Arc<[KeyAnswer]> {
        let identity = Arc::downgrade(dataset);
        if !self.dataset.ptr_eq(&identity)
            || self.field.as_ref() != field
            || self.boundary.as_ref() != boundary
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
                    ));
                });
                self.answers = Arc::default();
                self.pending = Some(receiver);
            } else {
                self.answers = summarize_dataset(dataset, field, boundary).into();
                self.pending = None;
            }
            self.dataset = identity;
            self.field = field.cloned();
            self.boundary = boundary.cloned();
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

pub(crate) fn summarize_dataset(
    dataset: &Dataset,
    active_field: Option<&(Association, String)>,
    boundary_flow: Option<&isogaze_core::flow::BoundaryFlow>,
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

    if let Some(stress) = find_field(dataset, &["von_mises", "stress"], Some(1))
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
        let answers =
            summarize_dataset(app.active_dataset.as_deref().unwrap(), None, Some(&balance));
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
            let answers = summarize_dataset(&mesh, None, None);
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
        let first = cache.answers(mesh, None, None);
        assert!(std::sync::Arc::ptr_eq(
            &first,
            &cache.answers(mesh, None, None)
        ));
        let next = std::sync::Arc::new(mesh.as_ref().clone());
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &cache.answers(&next, None, None)
        ));
        let field = (Association::Point, "pressure".to_owned());
        let old = cache.answers(&next, None, None);
        assert!(!std::sync::Arc::ptr_eq(
            &old,
            &cache.answers(&next, Some(&field), None)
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
        let old = cache.answers(&next, Some(&field), None);
        assert!(!Arc::ptr_eq(
            &old,
            &cache.answers(&next, Some(&field), Some(&balance))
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
        let point_answers = summarize_dataset(&ds, Some(&point_active), None);
        let cell_answers = summarize_dataset(&ds, Some(&cell_active), None);
        assert_eq!(point_answers[0].label, "Highest speed");
        assert_eq!(point_answers[0].value_text, "0.0175 m/s");
        assert_eq!(cell_answers[0].label, "Highest speed");
        assert_eq!(cell_answers[0].value_text, "0.0175 m/s");
        assert!(point_answers[0].exact_tooltip.contains("cell values"));
        assert!(point_answers[0].exact_tooltip.contains("0.01682 m/s"));
    }
}
