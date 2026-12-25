use eframe::egui::{self, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, pos2, vec2};
use isogaze_pipeline::sketch::{Constraint, Curve, Operation, Plane, Sketch};
use isogaze_pipeline::sketch_solver::{
    SketchError, Solved, check_profile, circle_through, points_of, solve,
};

use crate::design::{
    Control, ControlKind, ControlState, Icon, Metrics, Palette, icon_button, segmented_control,
};

use super::model::number;
use super::panels::{button, fact, heading, help, status};

const REACH: f32 = 9.;
const SNAP_MM: f64 = 1.;
const MOST_UNDO: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Select,
    Line,
    Rectangle,
    Circle,
    Arc,
}

impl Tool {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Select, "Select"),
        (Self::Line, "Line"),
        (Self::Rectangle, "Rectangle"),
        (Self::Circle, "Circle"),
        (Self::Arc, "Arc"),
    ];

    fn hint(self) -> &'static str {
        match self {
            Self::Select => "Click a point or a curve. Shift-click adds. Drag a point to move it.",
            Self::Line => "Click point after point. Escape ends the chain.",
            Self::Rectangle => "Click two opposite corners.",
            Self::Circle => "Click the centre, then a place on the circle.",
            Self::Arc => "Click the start, a place on the arc, then the end.",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Point(usize),
    Curve(usize),
}

pub struct SketchEditor {
    pub sketch: Sketch,
    pub tool: Tool,
    pub selected: Vec<Item>,
    pending: Vec<[f64; 2]>,
    undo: Vec<Sketch>,
    solved: Result<Solved, SketchError>,
    dimension_mm: f64,
    dragged: Option<usize>,
    view: Option<([f64; 2], f64)>,
}

impl Default for SketchEditor {
    fn default() -> Self {
        Self::new(Sketch {
            plane: Plane::Xy,
            points_mm: Vec::new(),
            curves: Vec::new(),
            constraints: Vec::new(),
            operation: Operation::ExtrudeMm(10.),
        })
    }
}

impl SketchEditor {
    pub fn load(&mut self, sketch: Sketch) -> Result<(), String> {
        let loaded = Self::new(sketch);
        if let Err(error) = &loaded.solved
            && !matches!(error, SketchError::Conflict { .. })
        {
            return Err(error.to_string());
        }
        *self = loaded;
        Ok(())
    }

    fn new(sketch: Sketch) -> Self {
        Self {
            solved: solve(&sketch),
            sketch,
            tool: Tool::Select,
            selected: Vec::new(),
            pending: Vec::new(),
            undo: Vec::new(),
            dimension_mm: 10.,
            dragged: None,
            view: None,
        }
    }

    pub fn change(&mut self, edit: impl FnOnce(&mut Sketch)) {
        self.undo.push(self.sketch.clone());
        if self.undo.len() > MOST_UNDO {
            self.undo.remove(0);
        }
        edit(&mut self.sketch);
        self.settle();
    }

    fn settle(&mut self) {
        self.solved = solve(&self.sketch);
        if let Ok(solved) = &self.solved {
            self.sketch.points_mm.clone_from(&solved.points_mm);
        }
    }

    pub fn undo(&mut self) {
        if let Some(sketch) = self.undo.pop() {
            self.sketch = sketch;
            self.pending.clear();
            self.selected.clear();
            self.settle();
        }
    }

    pub fn finished(&self) -> Result<Sketch, String> {
        self.solved.as_ref().map_err(ToString::to_string)?;
        check_profile(&self.sketch).map_err(|error| error.to_string())?;
        Ok(self.sketch.clone())
    }

    pub fn click(&mut self, at: [f64; 2]) {
        let needed = match self.tool {
            Tool::Select => return,
            Tool::Line | Tool::Rectangle | Tool::Circle => 2,
            Tool::Arc => 3,
        };
        if self.pending.last() == Some(&at) {
            return;
        }
        self.pending.push(at);
        if self.pending.len() < needed {
            return;
        }
        let clicked = std::mem::take(&mut self.pending);
        let tool = self.tool;
        let is_first = self.sketch.points_mm.is_empty();
        self.change(|sketch| match tool {
            Tool::Select => {}
            Tool::Line => {
                let ends = [clicked[0], clicked[1]].map(|it| point_at(sketch, it));
                sketch.curves.push(Curve::Line(ends));
            }
            Tool::Rectangle => {
                let [[x, y], [far_x, far_y]] = [clicked[0], clicked[1]];
                if x == far_x || y == far_y {
                    return;
                }
                let corners =
                    [[x, y], [far_x, y], [far_x, far_y], [x, far_y]].map(|it| point_at(sketch, it));
                for side in 0..4 {
                    let ends = [corners[side], corners[(side + 1) % 4]];
                    sketch.curves.push(Curve::Line(ends));
                    sketch.constraints.push(if side % 2 == 0 {
                        Constraint::Horizontal(ends)
                    } else {
                        Constraint::Vertical(ends)
                    });
                }
            }
            Tool::Circle => {
                let [[x, y], [on_x, on_y]] = [clicked[0], clicked[1]];
                let center = point_at(sketch, [x, y]);
                sketch.curves.push(Curve::Circle {
                    center,
                    radius_mm: (on_x - x).hypot(on_y - y),
                });
            }
            Tool::Arc => {
                let points = [clicked[0], clicked[1], clicked[2]].map(|it| point_at(sketch, it));
                sketch.curves.push(Curve::Arc(points));
            }
        });
        if is_first && !self.sketch.points_mm.is_empty() {
            self.sketch.constraints.push(Constraint::Fixed(0));
            self.settle();
        }
        if tool == Tool::Line {
            self.pending.push(clicked[1]);
        }
    }

    fn selected_points(&self) -> Vec<usize> {
        let mut points = Vec::new();
        for item in &self.selected {
            let own = match *item {
                Item::Point(point) => vec![point],
                Item::Curve(at) => match self.sketch.curves.get(at) {
                    Some(Curve::Line(ends)) => ends.to_vec(),
                    Some(Curve::Circle { center, .. }) => vec![*center],
                    Some(Curve::Arc([start, _, end])) => vec![*start, *end],
                    None => Vec::new(),
                },
            };
            for point in own {
                if !points.contains(&point) {
                    points.push(point);
                }
            }
        }
        points
    }

    fn pair(&self) -> Option<[usize; 2]> {
        self.selected_points().try_into().ok()
    }

    fn circle(&self) -> Option<usize> {
        match *self.selected.as_slice() {
            [Item::Curve(at)]
                if matches!(self.sketch.curves.get(at), Some(Curve::Circle { .. })) =>
            {
                Some(at)
            }
            _ => None,
        }
    }

    pub fn delete_selected(&mut self) {
        let selected = std::mem::take(&mut self.selected);
        if selected.is_empty() {
            return;
        }
        self.change(|sketch| {
            let mut at = 0;
            sketch.curves.retain(|curve| {
                let gone = selected.contains(&Item::Curve(at))
                    || curve_points(curve)
                        .iter()
                        .any(|&point| selected.contains(&Item::Point(point)));
                at += 1;
                !gone
            });
            let used: std::collections::BTreeSet<_> =
                sketch.curves.iter().flat_map(curve_points).collect();
            let kept: Vec<_> = used.iter().copied().collect();
            let new = |old: usize| kept.binary_search(&old).unwrap_or(0);
            sketch
                .constraints
                .retain(|constraint| points_of(constraint).iter().all(|it| used.contains(it)));
            sketch.points_mm = kept.iter().map(|&old| sketch.points_mm[old]).collect();
            for curve in &mut sketch.curves {
                match curve {
                    Curve::Line(points) => *points = points.map(new),
                    Curve::Arc(points) => *points = points.map(new),
                    Curve::Circle { center, .. } => *center = new(*center),
                }
            }
            for constraint in &mut sketch.constraints {
                match constraint {
                    Constraint::Fixed(point) => *point = new(*point),
                    Constraint::Horizontal(points)
                    | Constraint::Vertical(points)
                    | Constraint::Coincident(points)
                    | Constraint::Distance { points, .. } => *points = points.map(new),
                }
            }
        });
    }

    pub fn set_dimension(&mut self, mm: f64) {
        if let Some(at) = self.circle() {
            self.change(|sketch| {
                if let Some(Curve::Circle { radius_mm, .. }) = sketch.curves.get_mut(at) {
                    *radius_mm = mm / 2.;
                }
            });
        } else if let Some(pair) = self.pair() {
            self.change(|sketch| {
                let own = sketch.constraints.iter_mut().find_map(|it| match it {
                    Constraint::Distance { points, mm }
                        if *points == pair || *points == [pair[1], pair[0]] =>
                    {
                        Some(mm)
                    }
                    _ => None,
                });
                match own {
                    Some(own) => *own = mm,
                    None => sketch
                        .constraints
                        .push(Constraint::Distance { points: pair, mm }),
                }
            });
        }
    }

    pub fn controls(&mut self, ui: &mut egui::Ui, regions: &[String]) {
        let palette = Palette::for_ui(ui);
        heading(ui, "Sketch");
        let planes = [Plane::Xy, Plane::Xz, Plane::Yz]
            .into_iter()
            .chain(regions.iter().cloned().map(Plane::Region));
        let combo = egui::ComboBox::from_label("Plane")
            .selected_text(plane_name(&self.sketch.plane))
            .show_ui(ui, |ui| {
                for plane in planes {
                    let name = plane_name(&plane);
                    ui.selectable_value(&mut self.sketch.plane, plane, name);
                }
            });
        combo.response.on_hover_text(
            "The regions of the draft are listed here. A region must be one flat face.",
        );
        match &self.solved {
            Err(error) => status(ui, Icon::Error, palette.fault, &error.to_string()),
            Ok(_) if self.sketch.points_mm.is_empty() => {
                help(ui, "Choose a tool above the drawing and click.");
            }
            Ok(solved) => {
                if solved.free_directions == 0 {
                    status(ui, Icon::Check, palette.pass, "Fully constrained");
                } else {
                    status(
                        ui,
                        Icon::Info,
                        palette.secondary,
                        &format!(
                            "Under-constrained. The points can still move in {} directions.",
                            solved.free_directions
                        ),
                    );
                }
                for at in &solved.redundant {
                    status(
                        ui,
                        Icon::Warning,
                        palette.caution,
                        &format!("Constraint {at} repeats what the others say. You can remove it."),
                    );
                }
            }
        }
        heading(ui, "Size");
        let circle = self.circle();
        let pair = self.pair();
        if self.selected.is_empty() {
            help(ui, "Select a line, a circle or two points.");
        } else {
            ui.horizontal(|ui| {
                ui.label(if circle.is_some() {
                    "Diameter"
                } else {
                    "Length"
                });
                let field = ui.add(
                    egui::DragValue::new(&mut self.dimension_mm)
                        .range(0.001..=100_000.)
                        .max_decimals(4)
                        .suffix(" mm"),
                );
                field.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::SpinButton, true, "Size in millimetres")
                });
                if button(
                    ui,
                    "Set size",
                    ControlKind::Secondary,
                    circle.is_some() || pair.is_some(),
                ) {
                    self.set_dimension(self.dimension_mm);
                }
            });
        }
        heading(ui, "Constraints");
        ui.horizontal_wrapped(|ui| {
            for (name, make) in [
                (
                    "Horizontal",
                    Constraint::Horizontal as fn([usize; 2]) -> Constraint,
                ),
                ("Vertical", Constraint::Vertical),
                ("Join points", Constraint::Coincident),
            ] {
                if button(ui, name, ControlKind::Secondary, pair.is_some())
                    && let Some(pair) = pair
                {
                    self.change(|sketch| sketch.constraints.push(make(pair)));
                }
            }
            let points = self.selected_points();
            if button(
                ui,
                "Fix in place",
                ControlKind::Secondary,
                !points.is_empty(),
            ) {
                self.change(|sketch| {
                    sketch
                        .constraints
                        .extend(points.into_iter().map(Constraint::Fixed));
                });
            }
        });
        let mut removed = None;
        for (at, constraint) in self.sketch.constraints.iter().enumerate() {
            ui.horizontal(|ui| {
                let name = format!("{at}: {}", constraint_name(constraint));
                let response = Control {
                    label: &name,
                    state: ControlState::Ready,
                }
                .show_kind(ui, palette, ControlKind::Tree);
                if response.clicked() {
                    self.selected = points_of(constraint).into_iter().map(Item::Point).collect();
                }
                if icon_button(
                    ui,
                    Icon::Trash,
                    &format!("Remove constraint {name}"),
                    palette,
                    false,
                )
                .clicked()
                {
                    removed = Some(at);
                }
            });
        }
        if let Some(at) = removed {
            self.change(|sketch| {
                sketch.constraints.remove(at);
            });
        }
        self.operation_ui(ui, palette);
    }

    fn operation_ui(&mut self, ui: &mut egui::Ui, palette: Palette) {
        heading(ui, "Make a solid");
        let (mut kind, mut size) = match self.sketch.operation {
            Operation::ExtrudeMm(size) => (0, size),
            Operation::CutMm(size) => (1, size),
            Operation::RevolveDegrees(angle) => (2, angle),
        };
        let before = (kind, size);
        if segmented_control(
            ui,
            palette,
            &mut kind,
            &[(0, "Extrude"), (1, "Cut"), (2, "Revolve")],
        ) {
            size = if kind == 2 { 360. } else { 10. };
        }
        ui.horizontal(|ui| {
            let (label, suffix, most) = if kind == 2 {
                ("Angle", "°", 360.)
            } else {
                ("Depth", " mm", 100_000.)
            };
            ui.label(label);
            let field = ui.add(
                egui::DragValue::new(&mut size)
                    .range(0.001..=most)
                    .max_decimals(4)
                    .suffix(suffix),
            );
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, label));
        });
        if kind == 2 {
            help(
                ui,
                "The outline turns around the vertical axis of the sketch.",
            );
        }
        if before != (kind, size) {
            self.sketch.operation = match kind {
                0 => Operation::ExtrudeMm(size),
                1 => Operation::CutMm(size),
                _ => Operation::RevolveDegrees(size),
            };
        }
        match self.finished() {
            Ok(_) => fact(ui, "Outline", "closed"),
            Err(error) => help(ui, &error),
        }
    }

    pub fn canvas(&mut self, ui: &mut egui::Ui) {
        let palette = Palette::for_ui(ui);
        ui.horizontal_wrapped(|ui| {
            if segmented_control(ui, palette, &mut self.tool, &Tool::ALL) {
                self.pending.clear();
                self.selected.clear();
            }
            if icon_button(
                ui,
                Icon::Undo,
                "Undo the last sketch change",
                palette,
                false,
            )
            .clicked()
            {
                self.undo();
            }
            if icon_button(ui, Icon::Trash, "Delete the selection", palette, false).clicked() {
                self.delete_selected();
            }
            if icon_button(ui, Icon::FitView, "Fit the sketch", palette, false).clicked() {
                self.view = None;
            }
            ui.label(
                egui::RichText::new(self.tool.hint())
                    .size(Metrics::CAPTION)
                    .color(palette.secondary),
            );
        });
        let (rect, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(160., 140.)),
            Sense::click_and_drag(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Image,
                true,
                format!(
                    "Sketch with {} curves and {} constraints. {}",
                    self.sketch.curves.len(),
                    self.sketch.constraints.len(),
                    self.tool.hint()
                ),
            )
        });
        let (centre, scale) = *self
            .view
            .get_or_insert_with(|| fitted(&self.sketch, rect.size()));
        let to_screen = |[x, y]: [f64; 2]| {
            pos2(
                rect.center().x + ((x - centre[0]) * scale) as f32,
                rect.center().y - ((y - centre[1]) * scale) as f32,
            )
        };
        let to_sketch = |at: Pos2| {
            [
                centre[0] + f64::from(at.x - rect.center().x) / scale,
                centre[1] + f64::from(rect.center().y - at.y) / scale,
            ]
        };
        self.move_view(ui, &response, centre, scale, to_sketch);
        let painter = ui.painter_at(rect);
        painter.rect(
            rect,
            Metrics::CORNER,
            palette.field,
            Stroke::new(1., palette.divider),
            StrokeKind::Inside,
        );
        paint_grid(&painter, rect, centre, scale, palette);
        self.pointer(ui, &response, to_screen, to_sketch);
        self.paint_sketch(&painter, to_screen, scale, palette);
        if let Some(at) = response.hover_pos()
            && self.tool != Tool::Select
        {
            let at = self.snapped(at, to_screen, to_sketch);
            painter.circle_stroke(to_screen(at), 5., Stroke::new(1.5, palette.accent));
            if let Some(last) = self.pending.last() {
                painter.line_segment(
                    [to_screen(*last), to_screen(at)],
                    Stroke::new(1., palette.accent),
                );
            }
            painter.text(
                to_screen(at) + vec2(10., -10.),
                egui::Align2::LEFT_BOTTOM,
                format!("{}, {} mm", number(at[0]), number(at[1])),
                egui::FontId::monospace(Metrics::CAPTION),
                palette.ink,
            );
        }
    }

    fn move_view(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        centre: [f64; 2],
        scale: f64,
        to_sketch: impl Fn(Pos2) -> [f64; 2],
    ) {
        if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
        {
            let drag = response.drag_delta();
            self.view = Some((
                [
                    centre[0] - f64::from(drag.x) / scale,
                    centre[1] + f64::from(drag.y) / scale,
                ],
                scale,
            ));
        }
        if let Some(at) = response.hover_pos() {
            let (scroll, pinch) =
                ui.input(|input| (input.smooth_scroll_delta.y, input.zoom_delta()));
            let factor = f64::from(scroll * 0.002).exp() * f64::from(pinch);
            if factor != 1. {
                let under = to_sketch(at);
                let next = (scale * factor).clamp(0.01, 10_000.);
                self.view = Some((
                    std::array::from_fn(|axis| {
                        under[axis] - (under[axis] - centre[axis]) * scale / next
                    }),
                    next,
                ));
            }
        }
    }

    fn snapped(
        &self,
        at: Pos2,
        to_screen: impl Fn([f64; 2]) -> Pos2,
        to_sketch: impl Fn(Pos2) -> [f64; 2],
    ) -> [f64; 2] {
        self.sketch
            .points_mm
            .iter()
            .copied()
            .find(|point| to_screen(*point).distance(at) < REACH)
            .unwrap_or_else(|| to_sketch(at).map(|value| (value / SNAP_MM).round() * SNAP_MM + 0.))
    }

    fn pointer(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        to_screen: impl Fn([f64; 2]) -> Pos2 + Copy,
        to_sketch: impl Fn(Pos2) -> [f64; 2] + Copy,
    ) {
        if response.clicked() {
            response.request_focus();
        }
        if response.has_focus() {
            let (escape, delete) = ui.input(|input| {
                (
                    input.key_pressed(egui::Key::Escape),
                    input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace),
                )
            });
            if escape {
                self.pending.clear();
                self.selected.clear();
            }
            if delete {
                self.delete_selected();
            }
        }
        if response.drag_stopped() {
            self.dragged = None;
        }
        let Some(at) = response.interact_pointer_pos() else {
            return;
        };
        if self.tool != Tool::Select {
            if response.clicked() {
                let at = self.snapped(at, to_screen, to_sketch);
                self.click(at);
            }
            return;
        }
        if response.drag_started_by(egui::PointerButton::Primary) {
            let from = ui.input(|input| input.pointer.press_origin()).unwrap_or(at);
            if let Some(Item::Point(point)) = self.item_at(from, to_screen) {
                self.dragged = Some(point);
                self.change(|_| {});
            }
        }
        if let Some(point) = self.dragged
            && response.dragged_by(egui::PointerButton::Primary)
        {
            let target = to_sketch(at);
            self.sketch.points_mm[point] = target;
            self.settle();
        }
        if response.clicked() {
            let add = ui.input(|input| input.modifiers.shift || input.modifiers.command);
            let hit = self.item_at(at, to_screen);
            if !add {
                self.selected.clear();
            }
            if let Some(item) = hit {
                match self.selected.iter().position(|other| *other == item) {
                    Some(at) => {
                        self.selected.remove(at);
                    }
                    None => self.selected.push(item),
                }
            }
            if let Some(size) = self.size_of_selection() {
                self.dimension_mm = size;
            }
        }
    }

    fn size_of_selection(&self) -> Option<f64> {
        if let Some(at) = self.circle()
            && let Curve::Circle { radius_mm, .. } = self.sketch.curves[at]
        {
            return Some(2. * radius_mm);
        }
        let [a, b] = self.pair()?.map(|at| self.sketch.points_mm[at]);
        let length = (a[0] - b[0]).hypot(a[1] - b[1]);
        Some((length * 1e4).round() / 1e4).filter(|length| *length > 0.)
    }

    fn item_at(&self, at: Pos2, to_screen: impl Fn([f64; 2]) -> Pos2) -> Option<Item> {
        if let Some(point) = self
            .sketch
            .points_mm
            .iter()
            .position(|point| to_screen(*point).distance(at) < REACH)
        {
            return Some(Item::Point(point));
        }
        self.sketch
            .curves
            .iter()
            .position(|curve| {
                self.outline(curve).windows(2).any(|pair| {
                    let [a, b] = [to_screen(pair[0]), to_screen(pair[1])];
                    let along = b - a;
                    let share = ((at - a).dot(along) / along.length_sq().max(1e-6)).clamp(0., 1.);
                    (a + along * share).distance(at) < REACH
                })
            })
            .map(Item::Curve)
    }

    fn outline(&self, curve: &Curve) -> Vec<[f64; 2]> {
        let points = &self.sketch.points_mm;
        let ring = |centre: [f64; 2], radius: f64, from: f64, sweep: f64| {
            (0..=64)
                .map(|step| {
                    let (sin, cos) = (from + sweep * f64::from(step) / 64.).sin_cos();
                    [centre[0] + radius * cos, centre[1] + radius * sin]
                })
                .collect()
        };
        match *curve {
            Curve::Line(ends) => ends.map(|at| points[at]).into(),
            Curve::Circle { center, radius_mm } => {
                ring(points[center], radius_mm, 0., std::f64::consts::TAU)
            }
            Curve::Arc(on) => {
                let on = on.map(|at| points[at]);
                let Some((centre, radius)) = circle_through(on) else {
                    return on.into();
                };
                let [from, through, to] = on.map(|it| (it[1] - centre[1]).atan2(it[0] - centre[0]));
                let ahead = |angle: f64| (angle - from).rem_euclid(std::f64::consts::TAU);
                let sweep = if ahead(through) <= ahead(to) {
                    ahead(to)
                } else {
                    ahead(to) - std::f64::consts::TAU
                };
                ring(centre, radius, from, sweep)
            }
        }
    }

    fn paint_sketch(
        &self,
        painter: &egui::Painter,
        to_screen: impl Fn([f64; 2]) -> Pos2,
        scale: f64,
        palette: Palette,
    ) {
        for (at, curve) in self.sketch.curves.iter().enumerate() {
            let selected = self.selected.contains(&Item::Curve(at));
            let stroke = if selected {
                Stroke::new(3., palette.accent)
            } else {
                Stroke::new(1.5, palette.ink)
            };
            let line: Vec<_> = self.outline(curve).into_iter().map(&to_screen).collect();
            painter.add(Shape::line(line, stroke));
            if let Curve::Circle { center, radius_mm } = curve {
                let above = to_screen(self.sketch.points_mm[*center])
                    - vec2(0., (radius_mm * scale) as f32 + 4.);
                painter.text(
                    above,
                    egui::Align2::CENTER_BOTTOM,
                    format!("Ø{}", number(2. * radius_mm)),
                    egui::FontId::monospace(Metrics::CAPTION),
                    palette.accent,
                );
            }
        }
        for constraint in &self.sketch.constraints {
            if let Constraint::Distance { points, mm } = constraint {
                let [a, b] = points.map(|at| to_screen(self.sketch.points_mm[at]));
                let along = (b - a).normalized();
                let mut out = vec2(along.y, -along.x) * 14.;
                if out.y > 0. {
                    out = -out;
                }
                painter.line_segment([a + out, b + out], Stroke::new(1., palette.accent));
                painter.text(
                    a + (b - a) * 0.5 + out * 1.7,
                    egui::Align2::CENTER_CENTER,
                    number(*mm),
                    egui::FontId::monospace(Metrics::CAPTION),
                    palette.accent,
                );
            }
        }
        for (at, point) in self.sketch.points_mm.iter().enumerate() {
            let selected = self.selected.contains(&Item::Point(at));
            let (radius, colour) = if selected {
                (5., palette.accent)
            } else {
                (3., palette.ink)
            };
            painter.circle_filled(to_screen(*point), radius, colour);
        }
        for point in &self.pending {
            painter.circle_filled(to_screen(*point), 4., palette.accent);
        }
    }
}

fn plane_name(plane: &Plane) -> String {
    match plane {
        Plane::Xy => "XY".into(),
        Plane::Xz => "XZ".into(),
        Plane::Yz => "YZ".into(),
        Plane::Region(name) => format!("Face of region {name}"),
    }
}

fn curve_points(curve: &Curve) -> Vec<usize> {
    match *curve {
        Curve::Line(points) => points.to_vec(),
        Curve::Arc(points) => points.to_vec(),
        Curve::Circle { center, .. } => vec![center],
    }
}

fn point_at(sketch: &mut Sketch, at: [f64; 2]) -> usize {
    let near = |point: &[f64; 2]| (point[0] - at[0]).hypot(point[1] - at[1]) < 1e-6;
    match sketch.points_mm.iter().position(near) {
        Some(point) => point,
        None => {
            sketch.points_mm.push(at);
            sketch.points_mm.len() - 1
        }
    }
}

fn constraint_name(constraint: &Constraint) -> String {
    match constraint {
        Constraint::Fixed(point) => format!("point {point} fixed"),
        Constraint::Horizontal([a, b]) => format!("points {a} and {b} horizontal"),
        Constraint::Vertical([a, b]) => format!("points {a} and {b} vertical"),
        Constraint::Coincident([a, b]) => format!("points {a} and {b} joined"),
        Constraint::Distance { points: [a, b], mm } => {
            format!("points {a} and {b}, {} mm", number(*mm))
        }
    }
}

fn fitted(sketch: &Sketch, size: egui::Vec2) -> ([f64; 2], f64) {
    let mut low = [-10_f64, -10.];
    let mut high = [60_f64, 40.];
    if !sketch.points_mm.is_empty() {
        low = [f64::INFINITY; 2];
        high = [f64::NEG_INFINITY; 2];
        for curve in &sketch.curves {
            let around = match curve {
                Curve::Circle { radius_mm, .. } => *radius_mm,
                _ => 0.,
            };
            for point in curve_points(curve)
                .into_iter()
                .map(|at| sketch.points_mm[at])
            {
                for axis in 0..2 {
                    low[axis] = low[axis].min(point[axis] - around);
                    high[axis] = high[axis].max(point[axis] + around);
                }
            }
        }
        if !low[0].is_finite() {
            low = [-10., -10.];
            high = [60., 40.];
        }
    }
    let scale = (0..2)
        .map(|axis| f64::from(size[axis]) / (high[axis] - low[axis]).max(1.))
        .fold(f64::INFINITY, f64::min)
        * 0.75;
    (
        std::array::from_fn(|axis| 0.5 * (low[axis] + high[axis])),
        scale,
    )
}

fn paint_grid(painter: &egui::Painter, rect: Rect, centre: [f64; 2], scale: f64, palette: Palette) {
    let mut step = 1.;
    while step * scale < 12. {
        step *= 10.;
    }
    let half = [rect.width(), rect.height()].map(|side| f64::from(side) / (2. * scale));
    let ticks = |axis: usize| {
        let first = ((centre[axis] - half[axis]) / step).ceil() as i64;
        let last = ((centre[axis] + half[axis]) / step).floor() as i64;
        first..=last
    };
    let stroke = |at: i64| {
        if at == 0 {
            Stroke::new(1.5, palette.edge)
        } else {
            Stroke::new(if at % 10 == 0 { 1. } else { 0.5 }, palette.divider)
        }
    };
    for at in ticks(0) {
        let x = rect.center().x + ((at as f64 * step - centre[0]) * scale) as f32;
        painter.vline(x, rect.y_range(), stroke(at));
    }
    for at in ticks(1) {
        let y = rect.center().y - ((at as f64 * step - centre[1]) * scale) as f32;
        painter.hline(rect.x_range(), y, stroke(at));
    }
}
