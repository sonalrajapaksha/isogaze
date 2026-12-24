use std::collections::BTreeSet;

use eframe::egui::{self, Color32, Sense, Stroke, StrokeKind, vec2};
use isogaze_pipeline::{Edge, Face, Part, PartId};

use crate::design::{
    Control, ControlKind, ControlState, Icon, Metrics, Palette, emphasis_label, icon_button,
};

use super::model::{CadModel, Picked, part_name};

const INDENT: f32 = 12.;

#[derive(Debug, Default)]
pub struct TreeState {
    toggled: BTreeSet<Group>,
    reveal: Option<Picked>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Part(PartId),
    Faces(PartId),
    Edges(PartId),
}

enum Row<'a> {
    Part(&'a Part),
    Group(Group, &'static str, usize),
    Face(&'a Face),
    Edge(&'a Edge),
}

impl TreeState {
    pub fn reveal(&mut self, model: &CadModel, picked: &Picked) {
        if let Some(part) = model.part_of(picked) {
            let mut parent = part.parent.as_ref();
            self.toggled.remove(&Group::Part(part.id.clone()));
            while let Some(id) = parent {
                self.toggled.remove(&Group::Part(id.clone()));
                parent = model
                    .document
                    .part(id)
                    .and_then(|part| part.parent.as_ref());
            }
            match picked {
                Picked::Part(_) => {}
                Picked::Face(_) => {
                    self.toggled.insert(Group::Faces(part.id.clone()));
                }
                Picked::Edge(_) => {
                    self.toggled.insert(Group::Edges(part.id.clone()));
                }
            }
        }
        self.reveal = Some(picked.clone());
    }

    fn is_open(&self, group: &Group) -> bool {
        self.toggled.contains(group) != matches!(group, Group::Part(_))
    }

    fn toggle(&mut self, group: &Group) {
        if !self.toggled.remove(group) {
            self.toggled.insert(group.clone());
        }
    }

    fn rows<'a>(&self, model: &'a CadModel) -> Vec<(usize, Row<'a>)> {
        let mut rows = Vec::new();
        for part in &model.document.parts {
            if part.parent.is_none() {
                self.add_part(model, part, 0, &mut rows);
            }
        }
        rows
    }

    fn add_part<'a>(
        &self,
        model: &'a CadModel,
        part: &'a Part,
        depth: usize,
        rows: &mut Vec<(usize, Row<'a>)>,
    ) {
        rows.push((depth, Row::Part(part)));
        if !self.is_open(&Group::Part(part.id.clone())) {
            return;
        }
        for child in &model.document.parts {
            if child.parent.as_ref() == Some(&part.id) {
                self.add_part(model, child, depth + 1, rows);
            }
        }
        let bodies: BTreeSet<_> = model.bodies_of(&part.id).map(|body| &body.id).collect();
        let faces: Vec<_> = model
            .document
            .faces
            .iter()
            .filter(|face| bodies.contains(&face.body))
            .collect();
        if !faces.is_empty() {
            let group = Group::Faces(part.id.clone());
            let open = self.is_open(&group);
            rows.push((depth + 1, Row::Group(group, "Faces", faces.len())));
            if open {
                rows.extend(faces.into_iter().map(|face| (depth + 2, Row::Face(face))));
            }
        }
        let edges: Vec<_> = model
            .document
            .edges
            .iter()
            .filter(|edge| bodies.contains(&edge.body))
            .collect();
        if !edges.is_empty() {
            let group = Group::Edges(part.id.clone());
            let open = self.is_open(&group);
            rows.push((depth + 1, Row::Group(group, "Edges", edges.len())));
            if open {
                rows.extend(edges.into_iter().map(|edge| (depth + 2, Row::Edge(edge))));
            }
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        model: &mut CadModel,
        picked: &[Picked],
    ) -> Option<(Picked, bool)> {
        let palette = Palette::for_ui(ui);
        emphasis_label(ui, "Parts", Metrics::SECTION);
        ui.label(
            egui::RichText::new(&model.document.source.name)
                .size(Metrics::CAPTION)
                .color(palette.secondary),
        );
        ui.add_space(Metrics::UNIT);
        let mut chosen = None;
        let mut toggled = None;
        let mut hide = None;
        let rows = self.rows(model);
        let height = Metrics::CONTROL;
        let mut area = egui::ScrollArea::both()
            .id_salt("studio-parts")
            .auto_shrink([false, false]);
        if let Some(target) = self.reveal.take()
            && let Some(at) = rows
                .iter()
                .position(|(_, row)| picked_of(row).as_ref() == Some(&target))
        {
            let above = 0.4 * ui.available_height();
            area = area.vertical_scroll_offset(
                (at as f32 * (height + ui.spacing().item_spacing.y) - above).max(0.),
            );
        }
        area.show_rows(ui, height, rows.len(), |ui, range| {
            for (depth, row) in &rows[range] {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = Metrics::UNIT;
                    ui.add_space(*depth as f32 * INDENT);
                    let group = match row {
                        Row::Part(part) => Some(Group::Part(part.id.clone())),
                        Row::Group(group, ..) => Some(group.clone()),
                        _ => None,
                    };
                    let name = match row {
                        Row::Part(part) => part_name(&part.name).to_owned(),
                        Row::Group(_, name, count) => format!("{name} ({count})"),
                        Row::Face(face) => model.face_title(face),
                        Row::Edge(edge) => model.edge_title(edge),
                    };
                    match &group {
                        Some(group) => {
                            let open = self.is_open(group);
                            let (icon, verb) = if open {
                                (Icon::ChevronDown, "Close")
                            } else {
                                (Icon::ChevronRight, "Open")
                            };
                            if icon_button(ui, icon, &format!("{verb} {name}"), palette, false)
                                .clicked()
                            {
                                toggled = Some(group.clone());
                            }
                        }
                        None => ui.add_space(Metrics::CONTROL),
                    }
                    if let Row::Part(part) = row {
                        let shown = !model.hidden.contains(&part.id);
                        let (icon, verb) = if shown {
                            (Icon::EyeOpen, "Hide")
                        } else {
                            (Icon::EyeClosed, "Show")
                        };
                        if icon_button(ui, icon, &format!("{verb} {name}"), palette, false)
                            .clicked()
                        {
                            hide = Some(part.id.clone());
                        }
                        if let Some([red, green, blue]) = model.part_colour(part) {
                            swatch(ui, Color32::from_rgb(red, green, blue), palette);
                        }
                    }
                    let item = picked_of(row);
                    let state = if item.as_ref().is_some_and(|item| picked.contains(item)) {
                        ControlState::Selected
                    } else {
                        ControlState::Ready
                    };
                    let response = Control {
                        label: &name,
                        state,
                    }
                    .show_kind(ui, palette, ControlKind::Tree);
                    if response.clicked() {
                        match (item, group) {
                            (Some(item), _) => {
                                let add = ui.input(|input| {
                                    input.modifiers.shift || input.modifiers.command
                                });
                                chosen = Some((item, add));
                            }
                            (None, Some(group)) => toggled = Some(group),
                            (None, None) => {}
                        }
                    }
                });
            }
        });
        drop(rows);
        if let Some(group) = toggled {
            self.toggle(&group);
        }
        if let Some(part) = hide
            && !model.hidden.remove(&part)
        {
            model.hidden.insert(part);
        }
        chosen
    }
}

fn picked_of(row: &Row<'_>) -> Option<Picked> {
    match row {
        Row::Part(part) => Some(Picked::Part(part.id.clone())),
        Row::Group(..) => None,
        Row::Face(face) => Some(Picked::Face(face.id.clone())),
        Row::Edge(edge) => Some(Picked::Edge(edge.id.clone())),
    }
}

fn swatch(ui: &mut egui::Ui, colour: Color32, palette: Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(12., 12.), Sense::hover());
    ui.painter().rect(
        rect,
        2.,
        colour,
        Stroke::new(1., palette.edge),
        StrokeKind::Inside,
    );
}
