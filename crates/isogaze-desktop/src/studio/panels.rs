use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Sense, Stroke, vec2};
use isogaze_pipeline::{
    Change, ChangeId, ChangeKind, ChangeState, Curve, EdgeJoin, Face, FaceId, FindingKind,
    SourceFormat, Surface,
};

use crate::design::{
    Control, ControlKind, ControlState, Icon, Metrics, Palette, emphasis_label, icon_button,
    paint_icon,
};

use super::model::{CadModel, Picked, Units, number};

pub fn button(ui: &mut egui::Ui, label: &str, kind: ControlKind, enabled: bool) -> bool {
    let palette = Palette::for_ui(ui);
    let state = if enabled {
        ControlState::Ready
    } else {
        ControlState::Disabled
    };
    Control { label, state }
        .show_kind(ui, palette, kind)
        .clicked()
        && enabled
}

pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.add_space(Metrics::GAP);
    emphasis_label(ui, text, Metrics::SECTION);
    ui.add_space(Metrics::UNIT);
}

pub fn help(ui: &mut egui::Ui, text: &str) {
    let colour = Palette::for_ui(ui).secondary;
    ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
}

pub fn status(ui: &mut egui::Ui, icon: Icon, colour: Color32, text: &str) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(16., 16.), Sense::hover());
        paint_icon(ui.painter(), rect, icon, colour);
        ui.add(egui::Label::new(egui::RichText::new(text).color(colour)).wrap());
    });
}

pub fn card<R>(ui: &mut egui::Ui, selected: bool, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let palette = Palette::for_ui(ui);
    let (fill, line) = if selected {
        (palette.selected, palette.accent)
    } else {
        (palette.field, palette.divider)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1., line))
        .corner_radius(Metrics::CORNER)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

pub fn fact(ui: &mut egui::Ui, label: &str, value: &str) {
    let palette = Palette::for_ui(ui);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(84., 18.),
            egui::Layout::left_to_right(egui::Align::Min),
            |ui| {
                ui.set_min_width(84.);
                ui.label(egui::RichText::new(label).color(palette.secondary));
            },
        );
        ui.add(egui::Label::new(egui::RichText::new(value).monospace()).wrap());
    });
}

fn direction(axis: [f64; 3]) -> String {
    axis.map(|value| format!("{value:.4}")).join(", ")
}

pub fn properties(
    ui: &mut egui::Ui,
    model: &mut CadModel,
    picked: &[Picked],
    region_name: &mut String,
) -> Option<Result<String, String>> {
    let palette = Palette::for_ui(ui);
    let units = model.units();
    match picked {
        [] => {
            heading(ui, "Whole shape");
            let source = &model.document.source;
            fact(ui, "File", &source.name);
            fact(
                ui,
                "Made from",
                match source.format {
                    SourceFormat::Step => "STEP file",
                    SourceFormat::Build123d => "Parametric part",
                },
            );
            fact(
                ui,
                "Volume",
                &model
                    .volume_m3()
                    .map_or_else(|| "none, a body is open".into(), |it| units.volume(it)),
            );
            fact(ui, "Area", &units.area(model.area_m2()));
            fact(ui, "Parts", &model.document.parts.len().to_string());
            ui.add_space(Metrics::GAP);
            help(
                ui,
                "Click a face or an edge to see its size. Shift-click adds to the selection.",
            );
            if !model.document.not_read.is_empty() {
                heading(ui, "Not read from the file");
                for item in &model.document.not_read {
                    status(
                        ui,
                        Icon::Info,
                        palette.caution,
                        &format!("{} ({}): {}", item.entity, item.count, item.meaning),
                    );
                }
            }
        }
        [one] => {
            heading(ui, &model.title(one).unwrap_or_default());
            if let Some(part) = model
                .part_of(one)
                .filter(|_| !matches!(one, Picked::Part(_)))
            {
                fact(ui, "Part", &part.name);
            }
            measures(ui, model, one);
            for finding in model.findings_of(one) {
                status(ui, Icon::Warning, palette.caution, &finding.message);
            }
        }
        several => {
            heading(ui, &format!("{} selected", several.len()));
            let faces: Vec<_> = several
                .iter()
                .filter_map(|item| match item {
                    Picked::Face(id) => model.face(id),
                    _ => None,
                })
                .collect();
            if !faces.is_empty() {
                fact(
                    ui,
                    "Area",
                    &units.area(faces.iter().map(|face| face.area_m2).sum()),
                );
            }
            if let (2, [a, b]) = (several.len(), &*faces)
                && let Some((label, value)) = between(a, b, units)
            {
                fact(ui, label, &value);
            }
        }
    }
    let faces: Vec<FaceId> = picked
        .iter()
        .filter_map(|item| match item {
            Picked::Face(id) => Some(id.clone()),
            _ => None,
        })
        .collect();
    if faces.is_empty() {
        return None;
    }
    heading(ui, "Name this region");
    help(ui, "A load or a support refers to this name.");
    ui.add_space(Metrics::UNIT);
    let mut saved = None;
    ui.horizontal(|ui| {
        let field = ui.add(
            egui::TextEdit::singleline(region_name)
                .desired_width(150.)
                .hint_text("Name"),
        );
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Region name"));
        let entered = field.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        if button(
            ui,
            "Save name",
            ControlKind::Primary,
            !region_name.trim().is_empty(),
        ) || entered
        {
            let name = region_name.trim().to_owned();
            saved = Some(
                model
                    .name_region(&name, &faces)
                    .map(|()| format!("{name} is saved with {} faces.", faces.len())),
            );
        }
    });
    if matches!(saved, Some(Ok(_))) {
        region_name.clear();
    }
    saved
}

fn measures(ui: &mut egui::Ui, model: &CadModel, picked: &Picked) {
    let units = model.units();
    match picked {
        Picked::Part(id) => {
            let bodies: Vec<_> = model.bodies_of(id).collect();
            if let Some(volume) = bodies
                .iter()
                .map(|body| body.volume_m3)
                .sum::<Option<f64>>()
                .filter(|_| !bodies.is_empty())
            {
                fact(ui, "Volume", &units.volume(volume));
            }
            if !bodies.is_empty() {
                fact(
                    ui,
                    "Area",
                    &units.area(bodies.iter().map(|body| body.area_m2).sum()),
                );
            }
            if let Some(part) = model.document.part(id) {
                fact(ui, "Position", &units.point(part.placement.translation_m));
            }
        }
        Picked::Face(id) => {
            let Some(face) = model.face(id) else { return };
            fact(ui, "Area", &units.area(face.area_m2));
            match &face.surface {
                Surface::Plane {} => fact(ui, "Facing", &direction(face.normal)),
                Surface::Cylinder { axis, radius_m, .. } => {
                    fact(ui, "Diameter", &units.length(2. * radius_m));
                    fact(ui, "Axis", &direction(*axis));
                }
                Surface::Cone {
                    axis,
                    half_angle_rad,
                    ..
                } => {
                    fact(
                        ui,
                        "Half angle",
                        &format!("{}°", number(half_angle_rad.to_degrees())),
                    );
                    fact(ui, "Axis", &direction(*axis));
                }
                Surface::Sphere { radius_m, .. } => {
                    fact(ui, "Diameter", &units.length(2. * radius_m));
                }
                Surface::Torus {
                    major_radius_m,
                    minor_radius_m,
                    ..
                } => {
                    fact(ui, "Ring radius", &units.length(*major_radius_m));
                    fact(ui, "Tube radius", &units.length(*minor_radius_m));
                }
                Surface::Freeform { kernel_type } => fact(ui, "Type", kernel_type),
            }
            fact(ui, "Centre", &units.point(face.centre_m));
            fact(ui, "Neighbours", &face.neighbours.len().to_string());
            for tolerance in &model.document.tolerances {
                if !tolerance.faces.contains(id) {
                    continue;
                }
                let value = match (tolerance.value_m, tolerance.lower_m, tolerance.upper_m) {
                    (Some(value), ..) => units.length(value),
                    (None, Some(lower), Some(upper)) => {
                        format!("{} to {}", units.length(lower), units.length(upper))
                    }
                    _ => "no value in the file".into(),
                };
                fact(ui, "Tolerance", &format!("{} {value}", tolerance.kind));
            }
        }
        Picked::Edge(id) => {
            let Some(edge) = model.edge(id) else { return };
            fact(ui, "Length", &units.length(edge.length_m));
            match &edge.curve {
                Curve::Line { direction: along } => fact(ui, "Direction", &direction(*along)),
                Curve::Circle { axis, radius_m, .. } => {
                    fact(ui, "Diameter", &units.length(2. * radius_m));
                    fact(ui, "Axis", &direction(*axis));
                }
                Curve::Freeform { kernel_type } => fact(ui, "Type", kernel_type),
            }
            fact(ui, "Centre", &units.point(edge.centre_m));
            fact(
                ui,
                "Join",
                match edge.join {
                    EdgeJoin::Convex => "outer corner",
                    EdgeJoin::Concave => "inner corner",
                    EdgeJoin::Smooth => "smooth",
                    EdgeJoin::Seam => "seam of one face",
                    EdgeJoin::Open => "open, no second face",
                    EdgeJoin::Crowded => "more than two faces",
                },
            );
        }
    }
}

pub fn between(a: &Face, b: &Face, units: Units) -> Option<(&'static str, String)> {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let offset = |to: [f64; 3], from: [f64; 3]| std::array::from_fn(|axis| to[axis] - from[axis]);
    match (&a.surface, &b.surface) {
        (Surface::Plane {}, Surface::Plane {}) => {
            let cosine = dot(a.normal, b.normal).clamp(-1., 1.);
            Some(if cosine.abs() > 1. - 1e-9 {
                (
                    "Distance",
                    units.length(dot(a.normal, offset(b.centre_m, a.centre_m)).abs()),
                )
            } else {
                ("Angle", format!("{}°", number(cosine.acos().to_degrees())))
            })
        }
        (
            Surface::Cylinder {
                axis,
                origin_m: from,
                ..
            },
            Surface::Cylinder {
                axis: other,
                origin_m: to,
                ..
            },
        ) if dot(*axis, *other).abs() > 1. - 1e-9 => {
            let offset: [f64; 3] = offset(*to, *from);
            let along = dot(*axis, offset);
            Some((
                "Axis distance",
                units.length((dot(offset, offset) - along * along).max(0.).sqrt()),
            ))
        }
        _ => None,
    }
}

pub fn regions(ui: &mut egui::Ui, model: &mut CadModel, shown: &mut Option<String>) {
    let palette = Palette::for_ui(ui);
    heading(ui, "Regions");
    if model.regions.is_empty() {
        help(ui, "None yet. Pick a face and give it a name.");
        return;
    }
    let mut removed = None;
    for region in &model.regions {
        ui.horizontal(|ui| {
            let selected = shown.as_ref() == Some(&region.name);
            let row = Control {
                label: &format!("{} ({})", region.name, region.faces.len()),
                state: if selected {
                    ControlState::Selected
                } else {
                    ControlState::Ready
                },
            }
            .show_kind(ui, palette, ControlKind::Tree);
            if row.clicked() {
                *shown = (!selected).then(|| region.name.clone());
            }
            let name = format!("Remove the name {}", region.name);
            if icon_button(ui, Icon::Trash, &name, palette, false).clicked() {
                removed = Some(region.name.clone());
            }
        });
    }
    if let Some(name) = removed {
        model.regions.retain(|region| region.name != name);
    }
}

pub fn change_name(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::CloseGap => "Close gap",
        ChangeKind::RemoveSliverFace => "Remove sliver face",
        ChangeKind::RemoveSmallEdge => "Remove small edge",
        ChangeKind::RemoveDuplicateFace => "Remove duplicate face",
        ChangeKind::RemoveHole => "Remove hole",
        ChangeKind::RemoveFillet => "Remove fillet",
    }
}

fn finding_name(kind: FindingKind) -> &'static str {
    match kind {
        FindingKind::Gap => "Gap",
        FindingKind::OpenShell => "Open shell",
        FindingKind::SliverFace => "Sliver face",
        FindingKind::SmallEdge => "Small edge",
        FindingKind::SmallHole => "Small hole",
        FindingKind::SmallFillet => "Small fillet",
        FindingKind::ThinWall => "Thin wall",
        FindingKind::DuplicateFace => "Duplicate face",
        FindingKind::SelfIntersection => "Self-intersection",
        FindingKind::InvalidShape => "Invalid shape",
        FindingKind::UnlikelySize => "Unlikely size",
        FindingKind::SizeMismatch => "Size mismatch",
    }
}

pub fn changes(
    ui: &mut egui::Ui,
    model: &mut CadModel,
    shown: &mut Option<ChangeId>,
    picked: &mut Vec<Picked>,
) {
    let palette = Palette::for_ui(ui);
    heading(ui, "Proposed repairs");
    if model.document.changes.is_empty() {
        help(ui, "Nothing was proposed for this shape.");
    } else {
        help(
            ui,
            "Accept or refuse each one. Select one to see it in the view. The shape stays as it is until the accepted ones are applied.",
        );
    }
    let mut kinds: BTreeMap<ChangeKind, Vec<Change>> = BTreeMap::new();
    for change in &model.document.changes {
        kinds.entry(change.kind).or_default().push(change.clone());
    }
    for (kind, changes) in kinds {
        ui.add_space(Metrics::GAP);
        ui.horizontal_wrapped(|ui| {
            emphasis_label(
                ui,
                &format!("{} ({})", change_name(kind), changes.len()),
                Metrics::BODY,
            );
            if changes.len() > 1 {
                for (verb, state) in [
                    ("Accept all", ChangeState::Accepted),
                    ("Refuse all", ChangeState::Refused),
                ] {
                    let name = format!("{verb}: {}", change_name(kind));
                    let response = Control {
                        label: verb,
                        state: ControlState::Ready,
                    }
                    .show_kind(ui, palette, ControlKind::Secondary);
                    response
                        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                    if response.clicked() {
                        model.decide_kind(kind, state);
                    }
                }
            }
        });
        ui.add_space(Metrics::UNIT);
        for change in &changes {
            change_card(ui, model, change, shown);
            ui.add_space(Metrics::UNIT);
        }
    }
    let accepted = model
        .document
        .changes
        .iter()
        .filter(|change| {
            change.state == ChangeState::Proposed && model.state_of(change) == ChangeState::Accepted
        })
        .count();
    if !model.document.changes.is_empty() {
        ui.add_space(Metrics::GAP);
        button(
            ui,
            &format!("Apply accepted ({accepted})"),
            ControlKind::Primary,
            false,
        );
        help(
            ui,
            "Applying needs the geometry service, which this build does not have yet.",
        );
    }
    if !model.document.findings.is_empty() {
        heading(ui, "Found in the shape");
        for finding in model.document.findings.clone() {
            card(ui, false, |ui| {
                status(
                    ui,
                    Icon::Warning,
                    palette.caution,
                    finding_name(finding.kind),
                );
                ui.add(egui::Label::new(&finding.message).wrap());
                if (!finding.faces.is_empty() || !finding.edges.is_empty())
                    && button(ui, "Show", ControlKind::Quiet, true)
                {
                    *picked = finding
                        .faces
                        .iter()
                        .cloned()
                        .map(Picked::Face)
                        .chain(finding.edges.iter().cloned().map(Picked::Edge))
                        .collect();
                }
            });
            ui.add_space(Metrics::UNIT);
        }
    }
}

fn change_card(
    ui: &mut egui::Ui,
    model: &mut CadModel,
    change: &Change,
    shown: &mut Option<ChangeId>,
) {
    let palette = Palette::for_ui(ui);
    let units = model.units();
    let state = model.state_of(change);
    let selected = shown.as_ref() == Some(&change.id);
    let title = format!("{} {}", change_name(change.kind), change.id);
    card(ui, selected, |ui| {
        ui.horizontal(|ui| {
            let row = Control {
                label: &title,
                state: if selected {
                    ControlState::Selected
                } else {
                    ControlState::Ready
                },
            }
            .show_kind(ui, palette, ControlKind::Quiet);
            if row.clicked() {
                *shown = (!selected).then(|| change.id.clone());
            }
        });
        ui.add(egui::Label::new(&change.reason).wrap());
        fact(ui, "Size", &units.length(change.size_m));
        match &change.effect {
            Some(effect) => {
                fact(
                    ui,
                    "Volume",
                    &format!(
                        "{} → {}",
                        units.volume(effect.volume_before_m3),
                        units.volume(effect.volume_after_m3)
                    ),
                );
                fact(
                    ui,
                    "Area",
                    &format!(
                        "{} → {}",
                        units.area(effect.area_before_m2),
                        units.area(effect.area_after_m2)
                    ),
                );
            }
            None => fact(ui, "Effect", "measured when it is applied"),
        }
        let (icon, colour, text) = match state {
            ChangeState::Proposed => (Icon::Info, palette.caution, "Waiting for you"),
            ChangeState::Accepted => (Icon::Check, palette.pass, "Accepted"),
            ChangeState::Refused => (Icon::Close, palette.secondary, "Refused"),
        };
        status(ui, icon, colour, text);
        if change.state != ChangeState::Proposed {
            return;
        }
        ui.horizontal(|ui| {
            for (verb, chosen) in [
                ("Accept", ChangeState::Accepted),
                ("Refuse", ChangeState::Refused),
            ] {
                let response = Control {
                    label: verb,
                    state: if state == chosen {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    },
                }
                .show_kind(ui, palette, ControlKind::Secondary);
                response.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::Button,
                        true,
                        state == chosen,
                        format!("{verb} {title}"),
                    )
                });
                if response.clicked() {
                    let next = if state == chosen {
                        ChangeState::Proposed
                    } else {
                        chosen
                    };
                    model.decide(&change.id, next);
                    *shown = Some(change.id.clone());
                }
            }
        });
    });
}
