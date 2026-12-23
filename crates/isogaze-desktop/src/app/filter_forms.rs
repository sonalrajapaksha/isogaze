use super::*;
use crate::design::Metrics;
use isogaze_core::operators::{
    Calculator, Clip, ClipShape, ClipSide, Derivative, DerivativeKind, Warp, WarpBy,
};

pub(super) const DEFORMED_SHAPE: &str = "deformed_shape";
const DRAG_STEPS: f64 = 200.0;
const DISPLACEMENT_WORDS: [&str; 2] = ["displacement", "deformation"];

pub(super) struct FormContext<'a> {
    pub(super) input: Option<&'a Dataset>,
}

struct Frame {
    low: [f64; 3],
    high: [f64; 3],
    middle: [f64; 3],
    size: f64,
}

impl Frame {
    fn of(input: Option<&Dataset>) -> Self {
        let bounds = input.and_then(Dataset::bounds).unwrap_or([[0.0, 1.0]; 3]);
        let side = bounds.map(|[low, high]| high - low);
        Self {
            low: bounds.map(|[low, _]| low),
            high: bounds.map(|[_, high]| high),
            middle: bounds.map(|[low, high]| 0.5 * (low + high)),
            size: side.into_iter().fold(0.0, f64::max).max(f64::MIN_POSITIVE),
        }
    }

    fn middle_box(&self) -> ClipShape {
        let quarter: [f64; 3] = std::array::from_fn(|axis| {
            (0.25 * (self.high[axis] - self.low[axis])).max(1e-3 * self.size)
        });
        ClipShape::Box {
            low: std::array::from_fn(|axis| self.middle[axis] - quarter[axis]),
            high: std::array::from_fn(|axis| self.middle[axis] + quarter[axis]),
        }
    }

    fn middle_sphere(&self) -> ClipShape {
        ClipShape::Sphere {
            center: self.middle,
            radius: 0.25 * self.size,
        }
    }
}

pub(super) fn displacement_field(mesh: &Dataset) -> Option<String> {
    mesh.fields
        .iter()
        .filter(|field| field.association == Association::Point && field.components == 3)
        .find(|field| {
            let name = field.name.to_lowercase();
            DISPLACEMENT_WORDS.iter().any(|word| name.contains(word))
        })
        .map(|field| field.name.clone())
}

fn first_field(mesh: Option<&Dataset>, association: Association, components: usize) -> String {
    mesh.and_then(|mesh| {
        mesh.fields
            .iter()
            .find(|field| field.association == association && field.components == components)
    })
    .map(|field| field.name.clone())
    .unwrap_or_default()
}

pub(super) fn default_filter(
    id: &str,
    input: Option<&Dataset>,
    (normal, offset): ([f64; 3], f64),
) -> Option<Operation> {
    Some(match id {
        "clip" => Operation::Clip(Clip {
            shape: ClipShape::Plane { normal, offset },
            side: ClipSide::Inside,
            whole_cells: false,
        }),
        "clip_box" => Operation::Clip(Clip {
            shape: Frame::of(input).middle_box(),
            side: ClipSide::Inside,
            whole_cells: false,
        }),
        "clip_sphere" => Operation::Clip(Clip {
            shape: Frame::of(input).middle_sphere(),
            side: ClipSide::Inside,
            whole_cells: false,
        }),
        "calculator" => {
            let vector = first_field(input, Association::Point, 3);
            let number = first_field(input, Association::Point, 1);
            let formula = if !vector.is_empty() {
                format!("mag(\"{vector}\")")
            } else if !number.is_empty() {
                format!("\"{number}\"")
            } else {
                "mag(coords)".into()
            };
            Operation::Calculator(Calculator {
                name: "result".into(),
                association: Association::Point,
                formula,
            })
        }
        "derivative" | "divergence" | "vorticity" | "q_criterion" => {
            let quantity = match id {
                "divergence" => DerivativeKind::Divergence,
                "vorticity" => DerivativeKind::Vorticity,
                "q_criterion" => DerivativeKind::QCriterion,
                _ => DerivativeKind::Gradient,
            };
            let (association, field) = input
                .and_then(streamlines::velocity_field)
                .or_else(|| {
                    (quantity == DerivativeKind::Gradient)
                        .then(|| {
                            [Association::Point, Association::Cell]
                                .into_iter()
                                .map(|association| {
                                    (association, first_field(input, association, 1))
                                })
                                .find(|(_, name)| !name.is_empty())
                        })
                        .flatten()
                })
                .unwrap_or((Association::Point, String::new()));
            Operation::Derivative(Derivative {
                field,
                association,
                quantity,
            })
        }
        "cell_to_point" => Operation::Convert {
            to: Association::Point,
        },
        "point_to_cell" => Operation::Convert {
            to: Association::Cell,
        },
        "integrate" => Operation::Integrate,
        "warp" => Operation::Warp(Warp {
            by: WarpBy::Vector {
                field: input
                    .and_then(displacement_field)
                    .unwrap_or_else(|| first_field(input, Association::Point, 3)),
            },
            scale: None,
        }),
        "warp_scalar" => Operation::Warp(Warp {
            by: WarpBy::Scalar {
                field: first_field(input, Association::Point, 1),
                direction: normal,
            },
            scale: None,
        }),
        _ => return None,
    })
}

fn row(ui: &mut egui::Ui, label: &str, add: impl FnOnce(&mut egui::Ui, f32) -> egui::Response) {
    let clean = label.trim_end_matches(':');
    super::model_tree::form_row(ui, clean, |ui, field_w| {
        let _ = add(ui, field_w);
    });
}

fn choice<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    choices: &[(T, &str)],
) {
    let clean = label.trim_end_matches(':');
    let shown = choices
        .iter()
        .find(|(choice, _)| choice == value)
        .map_or("", |(_, name)| name);
    row(ui, label, |ui, field_w| {
        let resp = egui::ComboBox::from_id_salt(label)
            .width(field_w)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                for (choice, name) in choices {
                    ui.selectable_value(value, *choice, *name);
                }
            })
            .response;
        label_accesskit_node(ui.ctx(), resp.id, clean);
        resp
    });
}

fn field_choice(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut String,
    input: Option<&Dataset>,
    fits: impl Fn(&isogaze_core::Field) -> bool,
) {
    let clean = label.trim_end_matches(':');
    let selected_text = if value.is_empty() {
        "No matching field".to_owned()
    } else {
        super::wording::field_display_name(value)
    };
    row(ui, label, |ui, field_w| {
        let resp = egui::ComboBox::from_id_salt(label)
            .width(field_w)
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                for field in input.into_iter().flat_map(|mesh| mesh.fields.iter()) {
                    if fits(field) {
                        let shown = super::wording::field_display_name(&field.name);
                        ui.selectable_value(value, field.name.clone(), shown)
                            .on_hover_text(super::wording::field_tooltip(field));
                    }
                }
            })
            .response;
        label_accesskit_node(ui.ctx(), resp.id, clean);
        resp
    });
}

fn place(ui: &mut egui::Ui, label: &str, value: &mut [f64; 3], speed: f64) {
    let clean = label.trim_end_matches(':');
    ui.label(clean);
    super::model_tree::editable_number_scope(ui, |ui| {
        ui.horizontal(|ui| {
            let each_w = ((ui.available_width() - 12.0) / 3.0).max(52.0);
            for (part, axis) in value.iter_mut().zip(["X", "Y", "Z"]) {
                let response = ui.add_sized(
                    [each_w, Metrics::CONTROL],
                    egui::DragValue::new(part)
                        .speed(speed)
                        .prefix(format!("{axis} ")),
                );
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::SpinButton,
                        true,
                        format!("{clean} {axis}"),
                    )
                });
            }
        });
    });
}

fn amount(ui: &mut egui::Ui, label: &str, value: &mut f64, speed: f64) {
    row(ui, label, |ui, field_w| {
        super::model_tree::editable_number_scope(ui, |ui| {
            ui.add_sized(
                [field_w, Metrics::CONTROL],
                egui::DragValue::new(value).speed(speed),
            )
        })
        .inner
    });
}

const PLACES: [(Association, &str); 2] =
    [(Association::Point, "Points"), (Association::Cell, "Cells")];

pub(super) fn settings(ui: &mut egui::Ui, operation: &mut Operation, context: &FormContext<'_>) {
    match operation {
        Operation::Clip(clip) => clip_settings(ui, clip, &Frame::of(context.input)),
        Operation::Calculator(calculator) => calculator_settings(ui, calculator, context.input),
        Operation::Derivative(derivative) => {
            let previous = derivative.clone();
            choice(ui, "Quantity:", &mut derivative.quantity, &DERIVATIVES);
            choice(ui, "Values on:", &mut derivative.association, &PLACES);
            let takes_numbers = derivative.quantity == DerivativeKind::Gradient;
            let valid_components = |field: &isogaze_core::Field| {
                field.components == 3 || (takes_numbers && field.components == 1)
            };
            let quantity_changed = previous.quantity != derivative.quantity;
            if (quantity_changed || previous.association != derivative.association)
                && let Some(mesh) = context.input
                && !mesh
                    .field(derivative.association, &derivative.field)
                    .is_some_and(valid_components)
            {
                let replacement = mesh
                    .fields
                    .iter()
                    .find(|field| {
                        field.association == derivative.association && valid_components(field)
                    })
                    .or_else(|| {
                        quantity_changed
                            .then(|| mesh.fields.iter().find(|field| valid_components(field)))
                            .flatten()
                    });
                if let Some(field) = replacement {
                    derivative.association = field.association;
                    derivative.field.clone_from(&field.name);
                } else {
                    derivative.field.clear();
                }
            }
            let association = derivative.association;
            field_choice(
                ui,
                "Field:",
                &mut derivative.field,
                context.input,
                |field| field.association == association && valid_components(field),
            );
        }
        Operation::Convert { to } => {
            choice(ui, "Put values on:", to, &PLACES);
            ui.weak(match to {
                Association::Point => {
                    "Each point gets the mean of the cells around it. This smooths the field."
                }
                Association::Cell => {
                    "Each cell gets its average of the point field. The total stays the same."
                }
            });
        }
        Operation::Integrate => {
            ui.label(
                "Integral and average of every field over the volume, area or length. A surface also gives the flow of each vector field.",
            );
        }
        Operation::Warp(warp) => warp_settings(ui, warp, context.input),
        _ => {}
    }
}

const DERIVATIVES: [(DerivativeKind, &str); 4] = [
    (DerivativeKind::Gradient, "Gradient"),
    (DerivativeKind::Divergence, "Divergence"),
    (DerivativeKind::Vorticity, "Vorticity"),
    (DerivativeKind::QCriterion, "Q-criterion"),
];

#[derive(Clone, Copy, PartialEq)]
enum ClipKind {
    Plane,
    Box,
    Sphere,
}

fn clip_settings(ui: &mut egui::Ui, clip: &mut Clip, frame: &Frame) {
    let before = match clip.shape {
        ClipShape::Plane { .. } => ClipKind::Plane,
        ClipShape::Box { .. } => ClipKind::Box,
        ClipShape::Sphere { .. } => ClipKind::Sphere,
    };
    let mut kind = before;
    choice(
        ui,
        "Clip with:",
        &mut kind,
        &[
            (ClipKind::Plane, "Plane"),
            (ClipKind::Box, "Box"),
            (ClipKind::Sphere, "Sphere"),
        ],
    );
    if kind != before {
        clip.shape = match kind {
            ClipKind::Plane => ClipShape::Plane {
                normal: [1.0, 0.0, 0.0],
                offset: frame.middle[0],
            },
            ClipKind::Box => frame.middle_box(),
            ClipKind::Sphere => frame.middle_sphere(),
        };
    }
    let sides = if kind == ClipKind::Plane {
        [
            (ClipSide::Inside, "Behind"),
            (ClipSide::Outside, "In front"),
        ]
    } else {
        [(ClipSide::Inside, "Inside"), (ClipSide::Outside, "Outside")]
    };
    choice(ui, "Keep:", &mut clip.side, &sides);
    let speed = frame.size / DRAG_STEPS;
    match &mut clip.shape {
        ClipShape::Plane { normal, offset } => {
            let palette = crate::design::Palette::for_ui(ui);
            super::model_tree::form_row(ui, "Axis", |ui, _| {
                for (label, axis) in [
                    ("X", [1.0, 0.0, 0.0]),
                    ("Y", [0.0, 1.0, 0.0]),
                    ("Z", [0.0, 0.0, 1.0]),
                ] {
                    let active = (normal[0] - axis[0]).abs() < 1e-3
                        && (normal[1] - axis[1]).abs() < 1e-3
                        && (normal[2] - axis[2]).abs() < 1e-3;
                    let state = if active {
                        crate::design::ControlState::Selected
                    } else {
                        crate::design::ControlState::Ready
                    };
                    if (crate::design::Control { label, state })
                        .show_kind(ui, palette, crate::design::ControlKind::Segment)
                        .clicked()
                    {
                        *normal = axis;
                        *offset = frame.middle[0] * axis[0]
                            + frame.middle[1] * axis[1]
                            + frame.middle[2] * axis[2];
                    }
                }
            });
            amount(ui, "Offset (m)", offset, speed);
            ui.collapsing("Plane normal", |ui| {
                place(ui, "Normal", normal, 0.05);
            });
        }
        ClipShape::Box { low, high } => {
            place(ui, "Low corner (m)", low, speed);
            place(ui, "High corner (m)", high, speed);
        }
        ClipShape::Sphere { center, radius } => {
            place(ui, "Center (m)", center, speed);
            amount(ui, "Radius (m)", radius, speed);
            if !clip.whole_cells {
                ui.weak("The round face is approximate. It gets closer as the mesh becomes finer.");
            }
        }
    }
    ui.scope(|ui| {
        let edge = crate::design::Palette::for_ui(ui).edge;
        ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, edge);
        ui.checkbox(&mut clip.whole_cells, "Keep whole cells");
    });
}

fn calculator_settings(ui: &mut egui::Ui, calculator: &mut Calculator, input: Option<&Dataset>) {
    row(ui, "Name", |ui, field_w| {
        let resp = ui.add_sized(
            [field_w, Metrics::CONTROL],
            egui::TextEdit::singleline(&mut calculator.name),
        );
        label_accesskit_node(ui.ctx(), resp.id, "Field name");
        resp
    });
    choice(ui, "Values on", &mut calculator.association, &PLACES);
    row(ui, "Formula", |ui, field_w| {
        let resp = ui.add_sized(
            [field_w, Metrics::CONTROL * 2.0],
            egui::TextEdit::multiline(&mut calculator.formula)
                .desired_rows(2)
                .code_editor(),
        );
        label_accesskit_node(ui.ctx(), resp.id, "Formula");
        resp
    });
    ui.menu_button("Insert field", |ui| {
        for field in input.into_iter().flat_map(|mesh| mesh.fields.iter()) {
            if field.association == calculator.association && ui.button(&field.name).clicked() {
                calculator.formula.push_str(&format!("\"{}\"", field.name));
                ui.close();
            }
        }
    });
    if let Some(error) = input.and_then(|mesh| calculator.problem(mesh)) {
        ui.colored_label(crate::design::Palette::for_ui(ui).fault, sentence(&error));
    }
    ui.weak("x, y, z and coords are the position. Use mag, dot, cross, vec, sqrt, if and others.");
}

fn warp_settings(ui: &mut egui::Ui, warp: &mut Warp, input: Option<&Dataset>) {
    match &mut warp.by {
        WarpBy::Vector { field } => {
            field_choice(ui, "Vector field:", field, input, |field| {
                field.association == Association::Point && field.components == 3
            });
        }
        WarpBy::Scalar { field, direction } => {
            field_choice(ui, "Scalar field:", field, input, |field| {
                field.association == Association::Point && field.components == 1
            });
            place(ui, "Direction:", direction, 0.05);
        }
    }
    let mut automatic = warp.scale.is_none();
    let changed = ui
        .scope(|ui| {
            let edge = crate::design::Palette::for_ui(ui).edge;
            ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, edge);
            ui.checkbox(&mut automatic, "Automatic scale")
                .on_hover_text("The largest shift becomes a tenth of the diagonal of the model")
                .changed()
        })
        .inner;
    if changed {
        warp.scale = (!automatic).then_some(1.0);
    }
    if let Some(scale) = &mut warp.scale {
        let speed = (scale.abs() / DRAG_STEPS).max(1e-6);
        amount(ui, "Scale factor:", scale, speed);
    }
}

pub(super) fn results(ui: &mut egui::Ui, output: &ExecutionOutput) {
    let ExecutionOutput::Filtered(filtered) = output else {
        return;
    };
    if filtered.measures.is_empty() {
        return;
    }
    ui.separator();
    crate::design::emphasis_label(ui, "Result", Metrics::SECTION);
    for measure in &filtered.measures {
        let unit = measure_unit(&measure.name);
        let shown: Vec<String> = measure
            .values
            .iter()
            .copied()
            .map(short)
            .map(|text| group_digits(&text))
            .collect();
        let exact: Vec<String> = measure
            .values
            .iter()
            .map(|value| crate::review_text::number(*value))
            .collect();
        let display = match unit {
            Some("×") => format!("{}×", shown.join(", ")),
            Some(u) => format!("{} {u}", shown.join(", ")),
            None => shown.join(", "),
        };
        let tip = match unit {
            Some(u) => format!("Full value: {} {u}", exact.join(", ")),
            None => format!("Full value: {}", exact.join(", ")),
        };
        let label = sentence(&measure.name);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), Metrics::CONTROL - 4.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let job = tabular_value(ui, &display);
                ui.add(egui::Label::new(job).truncate()).on_hover_text(tip);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(egui::RichText::new(&label).weak()).truncate())
                        .on_hover_text(label.as_str());
                });
            },
        );
    }
}

fn tabular_value(ui: &egui::Ui, text: &str) -> egui::text::LayoutJob {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let widths = ui.fonts_mut(|fonts| {
        std::array::from_fn::<_, 10, _>(|i| fonts.glyph_width(&font, char::from(b'0' + i as u8)))
    });
    let advance = widths.iter().copied().fold(0.0_f32, f32::max);
    let mut job = egui::text::LayoutJob::default();
    let format = egui::TextFormat {
        font_id: font,
        color: crate::design::Palette::for_ui(ui).ink,
        ..Default::default()
    };
    let mut trailing = 0.0;
    for letter in text.chars() {
        let padding = letter
            .to_digit(10)
            .map_or(0.0, |i| (advance - widths[i as usize]) * 0.5);
        job.append(
            letter.encode_utf8(&mut [0; 4]),
            trailing + padding,
            format.clone(),
        );
        trailing = padding;
    }
    job
}

fn group_digits(text: &str) -> String {
    let (sign, digits) = text
        .strip_prefix('-')
        .map_or(("", text), |digits| ("-", digits));
    let end = digits.find(['.', 'e']).unwrap_or(digits.len());
    if end <= 3 || !digits[..end].bytes().all(|digit| digit.is_ascii_digit()) {
        return text.to_owned();
    }
    let mut grouped = sign.to_owned();
    for (index, digit) in digits[..end].char_indices() {
        if index > 0 && (end - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped.push_str(&digits[end..]);
    grouped
}

fn measure_unit(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if lower == "volume" || lower.ends_with(" volume") {
        return Some("m³");
    }
    if lower == "area" || lower.ends_with(" area") {
        return Some("m²");
    }
    if lower == "length" || lower.ends_with(" length") || lower == "largest shift before scaling" {
        return Some("m");
    }
    if lower == "scale factor" {
        return Some("×");
    }
    for prefix in ["average of ", "mean of "] {
        if let Some(field) = lower.strip_prefix(prefix) {
            return crate::render::field_unit(field);
        }
    }
    None
}

fn sentence(name: &str) -> String {
    let mut letters = name.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

fn short(value: f64) -> String {
    let size = value.abs();
    if value == 0.0 || !value.is_finite() {
        return value.to_string();
    }
    if value.fract() == 0.0 && size < 1e6 {
        return format!("{value:.0}");
    }
    let rounded: f64 = format!("{value:.3e}").parse().unwrap_or(value);
    if (1e-4..1e6).contains(&size) {
        rounded.to_string()
    } else {
        format!("{rounded:e}")
    }
}

pub(super) fn picture_note(
    ui: &mut egui::Ui,
    picture: egui::Rect,
    note: &str,
    palette: crate::design::Palette,
) {
    let corner = picture.min + egui::Vec2::splat(Metrics::GAP);
    let area = egui::Rect::from_min_max(corner, picture.max);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(area)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::Frame::new()
        .fill(palette.panel)
        .inner_margin(Metrics::UNIT)
        .show(&mut child, |ui| {
            ui.colored_label(palette.ink, note).on_hover_text(
                "The shape is drawn with this scale factor. Choose 1 for the true shape.",
            );
        });
}

fn scale_of_the_shape(
    outline: &PipelineOutline,
    outputs: &GraphOutputs,
    shown: NodeId,
) -> Option<f64> {
    let mut scale = None;
    let mut next = Some(shown);
    for _ in 0..=outline.nodes().len() {
        let Some(id) = next else { break };
        if let Some(ExecutionOutput::Filtered(filtered)) = outputs.get(&id)
            && filtered.filter == "warp"
            && let Some(measure) = filtered
                .measures
                .iter()
                .find(|measure| measure.name == "scale factor")
        {
            scale = Some(scale.unwrap_or(1.0) * measure.values[0]);
        }
        next = outline.input_of(id);
    }
    scale
}

pub(super) fn exaggeration(outline: &PipelineOutline, outputs: &GraphOutputs) -> Option<String> {
    outline
        .rows()
        .iter()
        .filter(|row| row.visible)
        .find_map(|row| scale_of_the_shape(outline, outputs, row.node.id))
        .map(|scale| format!("Movement shown {}×", short(scale)))
}

pub(super) fn results_of_a_bent_shape(
    outline: &PipelineOutline,
    outputs: &GraphOutputs,
    node: &Node,
) -> Option<String> {
    if matches!(node.operation, Operation::Warp(_)) {
        return None;
    }
    scale_of_the_shape(outline, outputs, node.id)
        .filter(|scale| *scale != 1.0)
        .map(|scale| {
            format!(
                "The input shape has its movement scaled {}×. Sizes, integrals and derivatives are those of the scaled shape.",
                short(scale)
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::graph::CancellationToken;

    fn cube(size: f64) -> Dataset {
        let across = 2_u64;
        let step = size / across as f64;
        let mut points = Vec::new();
        for z in 0..=across {
            for y in 0..=across {
                for x in 0..=across {
                    points.push([x as f64 * step, y as f64 * step, z as f64 * step]);
                }
            }
        }
        let id = |x: u64, y: u64, z: u64| x + 3 * (y + 3 * z);
        let mut connectivity = Vec::new();
        for z in 0..across {
            for y in 0..across {
                for x in 0..across {
                    for z in [z, z + 1] {
                        connectivity.extend([
                            id(x, y, z),
                            id(x + 1, y, z),
                            id(x + 1, y + 1, z),
                            id(x, y + 1, z),
                        ]);
                    }
                }
            }
        }
        let field = |name: &str, association, components, values: Vec<f64>| isogaze_core::Field {
            name: name.into(),
            association,
            components,
            values: isogaze_core::NumericBuffer::F64(values.into()),
        };
        let fields = vec![
            field(
                "pressure",
                Association::Point,
                1,
                points.iter().map(|point| point[0]).collect(),
            ),
            field("displacement_m", Association::Point, 3, points.concat()),
            field("U", Association::Cell, 3, [1.0, 0.5, 0.25].repeat(8)),
            field(
                "number",
                Association::Cell,
                1,
                (0..8).map(f64::from).collect(),
            ),
        ];
        let cells = isogaze_core::CellBlock {
            types: vec![12; 8].into(),
            offsets: (1..=8).map(|cell| cell * 8).collect(),
            connectivity: connectivity.into(),
        };
        Dataset::new(1, points, cells, fields).unwrap()
    }

    #[test]
    fn result_numbers_keep_precision_and_group_thousands() {
        assert_eq!(group_digits(&short(44208.0)), "44,208");
        assert_eq!(group_digits(&short(1.547e-5)), "1.547e-5");
        assert_eq!(group_digits("-12345.625"), "-12,345.625");
        assert_eq!(group_digits("4321000"), "4,321,000");
    }

    #[test]
    fn every_filter_in_the_catalog_has_a_default_that_runs() {
        for size in [1e-6, 1.0, 1e3] {
            let mesh = Arc::new(cube(size));
            for spec in FILTER_CATALOG {
                let operation = filter_chain::default_operation(spec.id, Some(&mesh))
                    .unwrap_or_else(|| panic!("{} has no default", spec.id));
                let node = Node {
                    id: NodeId(7),
                    operation,
                    inputs: vec![NodeId(1)],
                };
                let source = Node {
                    id: NodeId(1),
                    operation: Operation::Source {
                        generation: mesh.source_generation,
                    },
                    inputs: vec![],
                };
                assert!(!node_summary(&node).is_empty());
                let graph =
                    isogaze_core::graph::GraphRevision::build(1, vec![source, node]).unwrap();
                isogaze_core::execution::execute_graph(
                    &graph,
                    Arc::clone(&mesh),
                    1,
                    &CancellationToken::default(),
                )
                .unwrap_or_else(|error| panic!("{} at {size}: {error}", spec.id));
            }
        }
    }

    #[test]
    fn results_have_sensible_digits() {
        for (value, text) in [
            (25.33395529627274, "25.33"),
            (0.002022374841615668, "0.002022"),
            (-120.00000000000003, "-120"),
            (3.0, "3"),
            (1.23456e-9, "1.235e-9"),
            (1.2e8, "1.2e8"),
            (0.0, "0"),
        ] {
            assert_eq!(short(value), text);
        }
        assert_eq!(measure_unit("largest shift before scaling"), Some("m"));
    }

    #[test]
    fn a_new_clip_shape_fits_the_model() {
        for size in [1e-6, 1e3] {
            let mesh = cube(size);
            let frame = Frame::of(Some(&mesh));
            for shape in [frame.middle_box(), frame.middle_sphere()] {
                let clip = Clip {
                    shape,
                    side: ClipSide::Inside,
                    whole_cells: false,
                };
                let (_, piece) = clip.apply(&mesh, &CancellationToken::default()).unwrap();
                assert!(!piece.cells.types.is_empty());
            }
        }
    }

    struct Beam(PathBuf);

    impl Beam {
        fn write() -> Self {
            let folder = std::env::temp_dir().join(format!(
                "isogaze-beam-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            std::fs::create_dir_all(&folder).unwrap();
            let (long, wide) = (10_i32, 2_i32);
            let mut points = String::new();
            let mut shifts = String::new();
            let mut stresses = String::new();
            for x in 0..=long {
                for y in 0..=wide {
                    for z in 0..=wide {
                        points += &format!("{x} {y} {z} ");
                        stresses += &format!("{} ", (long - x) * (z - 1).abs());
                        shifts += &format!("0 0 {} ", -1e-5 * f64::from(x * x));
                    }
                }
            }
            let id = |x: i32, y: i32, z: i32| z + (wide + 1) * (y + (wide + 1) * x);
            let mut corners = String::new();
            for x in 0..long {
                for y in 0..wide {
                    for z in 0..wide {
                        for z in [z, z + 1] {
                            for (x, y) in [(x, y), (x + 1, y), (x + 1, y + 1), (x, y + 1)] {
                                corners += &format!("{} ", id(x, y, z));
                            }
                        }
                    }
                }
            }
            let cells = long * wide * wide;
            let offsets: String = (1..=cells).map(|cell| format!("{} ", cell * 8)).collect();
            let types = "12 ".repeat(cells as usize);
            let count = (long + 1) * (wide + 1) * (wide + 1);
            std::fs::write(
                folder.join("beam.vtu"),
                format!(
                    r#"<?xml version="1.0"?>
<VTKFile type="UnstructuredGrid" version="1.0" byte_order="LittleEndian"><UnstructuredGrid>
<Piece NumberOfPoints="{count}" NumberOfCells="{cells}">
<PointData><DataArray type="Float64" Name="displacement_m" NumberOfComponents="3" format="ascii">{shifts}</DataArray>
<DataArray type="Float64" Name="von_mises_pa" format="ascii">{stresses}</DataArray></PointData>
<CellData></CellData>
<Points><DataArray type="Float64" Name="Points" NumberOfComponents="3" format="ascii">{points}</DataArray></Points>
<Cells><DataArray type="Int64" Name="connectivity" format="ascii">{corners}</DataArray>
<DataArray type="Int64" Name="offsets" format="ascii">{offsets}</DataArray>
<DataArray type="UInt8" Name="types" format="ascii">{types}</DataArray></Cells>
</Piece></UnstructuredGrid></VTKFile>"#
                ),
            )
            .unwrap();
            Self(folder)
        }
    }

    impl Drop for Beam {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run(app: &mut DesktopApp, filter: &str) {
        app.add_default_filter(filter);
        app.run_pipeline_with_options(
            RenderQuality::Exact,
            None,
            Duration::ZERO,
            "Run Exact".into(),
        );
        crate::app::tests::wait_desktop_idle(app, 15);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
    }

    #[test]
    fn one_click_bends_the_model_and_keeps_the_original_outline() {
        let beam = Beam::write();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.open_path(beam.0.join("beam.vtu"), Duration::ZERO);
        crate::app::tests::wait_desktop_idle(&mut app, 15);
        let straight = app.active_dataset.clone().unwrap();
        assert_eq!(
            displacement_field(&straight).as_deref(),
            Some("displacement_m")
        );
        app.add_default_filter("slice");
        run(&mut app, DEFORMED_SHAPE);
        let shown = Arc::clone(&app.render_snapshot.as_ref().unwrap().dataset);
        let largest = straight
            .points
            .iter()
            .zip(shown.points.iter())
            .map(|(from, to)| from[2] - to[2])
            .fold(0.0, f64::max);
        let diagonal = (100.0_f64 + 4.0 + 4.0).sqrt();
        assert!((largest - 0.1 * diagonal).abs() < 1e-9, "{largest}");
        let outputs = &app.committed_outputs.as_ref().unwrap().output;
        let note = exaggeration(&app.outline, outputs).unwrap();
        assert_eq!(note, "Movement shown 1039×");
        let outlines = app.undeformed_outlines();
        assert_eq!(outlines.len(), 1);
        assert_eq!(outlines[0].cells.types.len(), 4 * (10 + 2 + 2));
        let again = app.undeformed_outlines();
        assert!(Arc::ptr_eq(&outlines[0], &again[0]));
        run(&mut app, "clip");
        let outputs = &app.committed_outputs.as_ref().unwrap().output;
        assert_eq!(
            exaggeration(&app.outline, outputs).as_deref(),
            Some("Movement shown 1039×")
        );
        let clip = app.outline.selected_node_ref().unwrap();
        assert!(results_of_a_bent_shape(&app.outline, outputs, clip).is_some());
        assert!(app.undeformed_outlines().is_empty());
    }
}
