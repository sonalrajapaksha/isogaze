use isogaze_core::flow::{Seeds, TraceDirection, TraceOptions, inlet_label};

use super::*;

pub(super) fn velocity_field(mesh: &Dataset) -> Option<(Association, String)> {
    mesh.fields
        .iter()
        .filter(|field| field.components == 3)
        .min_by_key(|field| match field.name.as_str() {
            "velocity_m_s" => 0,
            "velocity" | "U" => 1,
            _ => 2,
        })
        .map(|field| (field.association, field.name.clone()))
}

pub(super) fn settings(
    ui: &mut egui::Ui,
    mesh: Option<&Dataset>,
    association: &mut Association,
    field: &mut String,
    seeds: &mut Seeds,
    options: &mut TraceOptions,
) {
    super::model_tree::form_row(ui, "Velocity", |ui, field_w| {
        let shown = super::wording::field_display_name(field);
        let resp = egui::ComboBox::from_id_salt("streamlines_velocity_combo")
            .width(field_w)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if let Some(mesh) = mesh {
                    for candidate in mesh.fields.iter().filter(|field| field.components == 3) {
                        let selected =
                            *association == candidate.association && *field == candidate.name;
                        if ui
                            .selectable_label(
                                selected,
                                super::wording::field_display_name(&candidate.name),
                            )
                            .on_hover_text(super::wording::field_tooltip(candidate))
                            .clicked()
                        {
                            *association = candidate.association;
                            field.clone_from(&candidate.name);
                        }
                    }
                }
            })
            .response;
        label_accesskit_node(ui.ctx(), resp.id, "Velocity");
    });
    let bounds = mesh.and_then(Dataset::bounds).unwrap_or([[0.0, 1.0]; 3]);
    let center = bounds.map(|[lo, hi]| lo.midpoint(hi));
    let sizes = bounds.map(|[lo, hi]| hi - lo);
    let mut axes = [0, 1, 2];
    axes.sort_by(|&a, &b| sizes[b].total_cmp(&sizes[a]));
    let [long, middle, short] = axes;
    let mut a = center;
    let mut b = center;
    a[long] = bounds[long][0];
    b[long] = bounds[long][1];
    let mut origin = center;
    origin[long] = bounds[long][0];
    origin[middle] = bounds[middle][0];
    let axis = |direction| std::array::from_fn(|i| if direction == i { sizes[i] } else { 0.0 });
    let label = |mode: &Seeds| match mode {
        Seeds::Inlet { .. } => "Inlet",
        Seeds::Point(_) => "Point",
        Seeds::Line { .. } => "Line",
        Seeds::Plane { .. } => "Plane",
        Seeds::Sphere { .. } => "Sphere",
    };
    super::model_tree::form_row(ui, "Start from", |ui, field_w| {
        let resp = egui::ComboBox::from_id_salt("streamlines_seeds_combo")
            .width(field_w)
            .selected_text(label(seeds))
            .show_ui(ui, |ui| {
                for geometry in [
                    Seeds::default(),
                    Seeds::Point(center),
                    Seeds::Line {
                        start: a,
                        end: b,
                        samples: 16,
                    },
                    Seeds::Plane {
                        origin,
                        u: axis(long),
                        v: axis(middle),
                        samples: [12, 3],
                    },
                    Seeds::Sphere {
                        center,
                        radius: sizes[short].max(1e-9) * 0.25,
                        samples: 24,
                    },
                ] {
                    let selected = label(seeds) == label(&geometry);
                    if ui.selectable_label(selected, label(&geometry)).clicked() && !selected {
                        *seeds = geometry;
                    }
                }
            })
            .response;
        label_accesskit_node(ui.ctx(), resp.id, "Start from");
    });
    match seeds {
        Seeds::Inlet { samples } => {
            if let Some(label) = mesh.and_then(inlet_label) {
                ui.weak(format!("Inlet boundary: {label}"));
                let mut count = samples[0] * samples[1];
                integer(ui, "Start points", &mut count, 1..=4096);
                if count != samples[0] * samples[1] {
                    *samples = [count, 1];
                }
            } else {
                ui.label("Seeds start just inside the upstream side of the solid bounds, along the dominant mean flow axis.");
                integer(ui, "Inlet columns", &mut samples[0], 1..=64);
                integer(ui, "Inlet rows", &mut samples[1], 1..=64);
            }
        }
        Seeds::Point(seed) => vector(ui, "Seed point", seed),
        Seeds::Line {
            start,
            end,
            samples,
        } => {
            vector(ui, "Start", start);
            vector(ui, "End", end);
            integer(ui, "Line samples", samples, 1..=4096);
        }
        Seeds::Plane {
            origin,
            u,
            v,
            samples,
        } => {
            vector(ui, "Plane origin", origin);
            vector(ui, "Plane width vector", u);
            vector(ui, "Plane height vector", v);
            integer(ui, "Plane columns", &mut samples[0], 1..=64);
            integer(ui, "Plane rows", &mut samples[1], 1..=64);
        }
        Seeds::Sphere {
            center,
            radius,
            samples,
        } => {
            vector(ui, "Sphere center", center);
            number(ui, "Radius", radius, 1e-15..=f64::MAX);
            integer(ui, "Sphere samples", samples, 1..=4096);
        }
    }
    super::model_tree::form_row(ui, "Direction", |ui, field_w| {
        let resp = egui::ComboBox::from_id_salt("streamlines_direction_combo")
            .width(field_w)
            .selected_text(format!("{:?}", options.direction))
            .show_ui(ui, |ui| {
                for direction in [
                    TraceDirection::Both,
                    TraceDirection::Forward,
                    TraceDirection::Backward,
                ] {
                    ui.selectable_value(
                        &mut options.direction,
                        direction,
                        format!("{direction:?}"),
                    );
                }
            })
            .response;
        label_accesskit_node(ui.ctx(), resp.id, "Direction");
    });
    ui.collapsing("Integration limits", |ui| {
        number(
            ui,
            "Position tolerance",
            &mut options.tolerance,
            1e-15..=1.0,
        );
        number(ui, "Minimum speed", &mut options.min_speed, 0.0..=f64::MAX);
        number(ui, "Maximum time", &mut options.max_time, 1e-15..=f64::MAX);
        number(
            ui,
            "Maximum length",
            &mut options.max_length,
            1e-15..=f64::MAX,
        );
        number(
            ui,
            "Maximum time step",
            &mut options.max_step,
            1e-15..=f64::MAX,
        );
        integer(ui, "Maximum steps", &mut options.max_steps, 1..=100_000);
    });
}

fn vector(ui: &mut egui::Ui, name: &str, vector: &mut [f64; 3]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(name);
        for (axis, value) in ["X", "Y", "Z"].into_iter().zip(vector.iter_mut()) {
            let response = ui.add(
                egui::DragValue::new(value)
                    .speed(0.001)
                    .prefix(format!("{axis} ")),
            );
            label_accesskit_node(ui.ctx(), response.id, &format!("{name} {axis}"));
        }
    });
}

fn number(ui: &mut egui::Ui, name: &str, value: &mut f64, limits: std::ops::RangeInclusive<f64>) {
    ui.horizontal(|ui| {
        let label = ui.label(name);
        ui.add(egui::DragValue::new(value).range(limits).speed(0.0001))
            .labelled_by(label.id);
    });
}

fn integer(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut usize,
    limits: std::ops::RangeInclusive<usize>,
) {
    ui.horizontal(|ui| {
        let label = ui.label(name);
        ui.add(egui::DragValue::new(value).range(limits))
            .labelled_by(label.id);
    });
}
