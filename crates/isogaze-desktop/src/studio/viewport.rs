use std::collections::BTreeSet;

use eframe::egui::{self, Color32, Rect, Sense, Stroke, StrokeKind, pos2, vec2};
use isogaze_pipeline::{ChangeState, EdgeId, FaceId};

use crate::design::{
    ControlKind, ControlState, Icon, Metrics, Palette, Theme, ViewportBackground, icon_button,
    icon_label_button,
};

use super::model::{CadModel, Picked};
use super::raster::{NOTHING, Raster, screen};

const MOST_PIXELS: f32 = 2_000_000.;
const FILL: f64 = 0.46;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CadCamera {
    pub yaw: f64,
    pub pitch: f64,
    pub zoom: f64,
    pub pan: [f64; 2],
    centre: [f64; 3],
    radius: f64,
}

impl Default for CadCamera {
    fn default() -> Self {
        Self {
            yaw: -0.9,
            pitch: 0.5,
            zoom: 1.,
            pan: [0.; 2],
            centre: [0.; 3],
            radius: 1.,
        }
    }
}

impl CadCamera {
    pub fn fit(&mut self, model: &CadModel) {
        let Some((low, high)) = model.bounds() else {
            return;
        };
        self.centre = std::array::from_fn(|axis| 0.5 * (low[axis] + high[axis]));
        self.radius = (0.5
            * (0..3)
                .map(|axis| (high[axis] - low[axis]).powi(2))
                .sum::<f64>()
                .sqrt())
        .max(1e-9);
        self.zoom = 1.;
        self.pan = [0.; 2];
    }

    fn axes(&self) -> [[f64; 3]; 3] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        [
            [-sin_yaw, cos_yaw, 0.],
            [-cos_yaw * sin_pitch, -sin_yaw * sin_pitch, cos_pitch],
            [cos_yaw * cos_pitch, sin_yaw * cos_pitch, sin_pitch],
        ]
    }

    pub fn project(&self, point: [f64; 3], side: f64) -> [f64; 3] {
        let from_centre: [f64; 3] = std::array::from_fn(|axis| point[axis] - self.centre[axis]);
        let [right, up, toward] = self.axes().map(|axis| dot(from_centre, axis));
        let scale = side * FILL * self.zoom / self.radius;
        [
            right * scale + self.pan[0] * side,
            up * scale + self.pan[1] * side,
            toward / self.radius,
        ]
    }

    fn turn(&mut self, right: f64, up: f64) {
        self.yaw -= right;
        self.pitch = (self.pitch + up).clamp(-1.55, 1.55);
    }

    fn zoom_at(&mut self, factor: f64, at: [f64; 2]) {
        let zoom = (self.zoom * factor).clamp(0.1, 200.);
        let share = zoom / self.zoom;
        self.pan = std::array::from_fn(|axis| at[axis] - (at[axis] - self.pan[axis]) * share);
        self.zoom = zoom;
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Marks {
    pub picked: Vec<Picked>,
    pub region: BTreeSet<FaceId>,
    pub change_faces: BTreeSet<FaceId>,
    pub change_edges: BTreeSet<EdgeId>,
    pub change_state: Option<ChangeState>,
    pub fades: bool,
}

impl Marks {
    pub fn of_change(&mut self, model: &CadModel, id: &isogaze_pipeline::ChangeId) {
        let Some(change) = model
            .document
            .changes
            .iter()
            .find(|change| change.id == *id)
        else {
            return;
        };
        self.change_faces = change.faces.iter().cloned().collect();
        self.change_edges = change.edges.iter().cloned().collect();
        if self.change_faces.is_empty() && self.change_edges.is_empty() {
            self.change_faces = model
                .document
                .faces
                .iter()
                .filter(|face| change.bodies.contains(&face.body))
                .map(|face| face.id.clone())
                .collect();
        }
        self.change_state = Some(model.state_of(change));
    }
}

#[derive(PartialEq, Clone)]
struct Drawn {
    model: String,
    camera: CadCamera,
    size: [usize; 2],
    marks: Marks,
    hidden: BTreeSet<isogaze_pipeline::PartId>,
    dark: bool,
    background: Color32,
    inside: Option<String>,
}

#[derive(Default)]
pub struct CadView {
    pub camera: CadCamera,
    drawn: Option<(Drawn, Raster, egui::TextureHandle)>,
}

pub struct Shown<'a> {
    pub model: &'a CadModel,
    pub marks: Marks,
    pub notice: Option<&'a str>,
    pub background: ViewportBackground,
    pub inside: Option<&'a CadModel>,
    pub places: &'a [([f64; 3], String)],
}

pub enum ViewAction {
    Pick { item: Picked, add: bool },
    Clear,
}

impl CadView {
    pub fn ui(&mut self, ui: &mut egui::Ui, id: &str, shown: &Shown<'_>) -> Option<ViewAction> {
        let palette = Palette::for_ui(ui);
        self.view_buttons(ui, shown.model, palette);
        let available = ui.available_size().max(vec2(160., 140.));
        let (rect, response) = ui
            .push_id(id, |ui| {
                ui.allocate_exact_size(available, Sense::click_and_drag())
            })
            .inner;
        let summary = shown
            .marks
            .picked
            .first()
            .and_then(|picked| shown.model.title(picked))
            .map_or_else(
                || "nothing selected".to_owned(),
                |title| format!("{title} selected"),
            );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Image,
                true,
                format!(
                    "3D view of {}, {summary}. Arrow keys turn, plus and minus zoom, F fits, Escape clears the selection.",
                    shown.model.document.source.name
                ),
            )
        });
        if response.clicked() || response.drag_started() {
            response.request_focus();
        }
        let mut action = self.move_camera(ui, &response, rect, shown.model);
        self.draw(ui, rect, shown, palette);
        let hovered = response
            .hover_pos()
            .and_then(|at| self.item_at(rect, at, shown.model));
        if response.clicked() {
            let add = ui.input(|input| input.modifiers.shift || input.modifiers.command);
            action = Some(match &hovered {
                Some(item) => ViewAction::Pick {
                    item: item.clone(),
                    add,
                },
                None => ViewAction::Clear,
            });
        }
        let painter = ui.painter_at(rect);
        paint_axes(&painter, rect, &self.camera, ui.visuals().dark_mode);
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                Metrics::CORNER,
                Stroke::new(2., palette.accent),
                StrokeKind::Inside,
            );
        }
        let side = f64::from(rect.width().min(rect.height()));
        for (place, note) in shown.places {
            let [x, y, _] = self.camera.project(*place, side);
            let at = rect.center() + vec2(x as f32, -y as f32);
            painter.circle_stroke(at, 9., Stroke::new(3., palette.caution));
            painter.line_segment(
                [at + vec2(7., -7.), at + vec2(24., -24.)],
                Stroke::new(2., palette.caution),
            );
            let corner = at + vec2(24., -24. - Metrics::CONTROL);
            paint_note(&painter, corner, note, palette, palette.caution, ui);
        }
        let is_empty = |faces: &[isogaze_pipeline::FaceView]| {
            faces.iter().all(|face| face.triangles.is_empty())
        };
        let why = if is_empty(&shown.model.view.faces) {
            Some("This shape has no faces to draw.")
        } else if shown.model.shows_nothing() {
            Some("All parts are hidden. Show them with the eye in the tree of parts.")
        } else {
            None
        };
        if let Some(why) = why {
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                why,
                egui::FontId::proportional(Metrics::BODY),
                palette.ink,
            );
        }
        if let Some(notice) = shown.notice {
            paint_note(
                &painter,
                rect.left_top() + vec2(8., 8.),
                notice,
                palette,
                palette.caution,
                ui,
            );
        }
        if let Some(title) = hovered.and_then(|item| shown.model.title(&item)) {
            paint_note(
                &painter,
                rect.left_bottom() + vec2(8., -Metrics::CONTROL - 8.),
                &title,
                palette,
                palette.ink,
                ui,
            );
        }
        action
    }

    fn view_buttons(&mut self, ui: &mut egui::Ui, model: &CadModel, palette: Palette) {
        ui.horizontal_wrapped(|ui| {
            if icon_label_button(
                ui,
                Icon::FitView,
                "Fit",
                palette,
                ControlKind::Quiet,
                ControlState::Ready,
            )
            .clicked()
            {
                self.camera.fit(model);
            }
            let quarter = std::f64::consts::FRAC_PI_2;
            for (icon, name, yaw, pitch) in [
                (Icon::ViewIso, "View from a corner", -0.9, 0.5),
                (Icon::ViewX, "View from +X", 0., 0.),
                (Icon::ViewY, "View from +Y", quarter, 0.),
                (Icon::ViewZ, "View from +Z", -quarter, 1.55),
            ] {
                if icon_button(ui, icon, name, palette, false).clicked() {
                    self.camera.yaw = yaw;
                    self.camera.pitch = pitch;
                }
            }
        });
    }

    fn move_camera(
        &mut self,
        ui: &egui::Ui,
        response: &egui::Response,
        rect: Rect,
        model: &CadModel,
    ) -> Option<ViewAction> {
        let side = f64::from(rect.width().min(rect.height()));
        let drag = response.drag_delta();
        if drag != egui::Vec2::ZERO {
            let moves = ui.input(|input| input.modifiers.shift)
                || response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary);
            if moves {
                self.camera.pan[0] += f64::from(drag.x) / side;
                self.camera.pan[1] -= f64::from(drag.y) / side;
            } else {
                self.camera
                    .turn(f64::from(drag.x) * 0.01, f64::from(drag.y) * 0.01);
            }
        }
        if let Some(at) = response.hover_pos() {
            let (scroll, pinch) =
                ui.input(|input| (input.smooth_scroll_delta.y, input.zoom_delta()));
            let factor = f64::from(scroll * 0.002).exp() * f64::from(pinch);
            if factor != 1. {
                self.camera.zoom_at(
                    factor,
                    [
                        f64::from(at.x - rect.center().x) / side,
                        f64::from(rect.center().y - at.y) / side,
                    ],
                );
            }
        }
        if !response.has_focus() {
            return None;
        }
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        ui.input(|input| {
            for (key, right, up) in [
                (egui::Key::ArrowLeft, -0.12, 0.),
                (egui::Key::ArrowRight, 0.12, 0.),
                (egui::Key::ArrowUp, 0., -0.12),
                (egui::Key::ArrowDown, 0., 0.12),
            ] {
                if input.key_pressed(key) {
                    self.camera.turn(right, up);
                }
            }
            if input.key_pressed(egui::Key::Plus) || input.key_pressed(egui::Key::Equals) {
                self.camera.zoom_at(1.2, [0.; 2]);
            }
            if input.key_pressed(egui::Key::Minus) {
                self.camera.zoom_at(1. / 1.2, [0.; 2]);
            }
            if input.key_pressed(egui::Key::F) {
                self.camera.fit(model);
            }
            input
                .key_pressed(egui::Key::Escape)
                .then_some(ViewAction::Clear)
        })
    }

    fn draw(&mut self, ui: &egui::Ui, rect: Rect, shown: &Shown<'_>, palette: Palette) {
        let wanted = rect.size() * ui.ctx().pixels_per_point();
        let share = (MOST_PIXELS / (wanted.x * wanted.y).max(1.)).sqrt().min(1.);
        let size = [
            ((wanted.x * share) as usize).max(1),
            ((wanted.y * share) as usize).max(1),
        ];
        let dark = ui.visuals().dark_mode;
        let theme = if dark { Theme::Dark } else { Theme::Light };
        let [red, green, blue, _] = shown.background.rgba(theme);
        let wanted = Drawn {
            model: shown.model.key.clone(),
            camera: self.camera,
            size,
            marks: shown.marks.clone(),
            hidden: shown.model.hidden.clone(),
            dark,
            background: Color32::from_rgb(red, green, blue),
            inside: shown.inside.map(|inside| inside.key.clone()),
        };
        if self
            .drawn
            .as_ref()
            .is_none_or(|(drawn, ..)| *drawn != wanted)
        {
            let raster = paint(shown.model, shown.inside, &wanted, palette);
            let image = raster.image();
            let texture = match self.drawn.take() {
                Some((_, _, mut texture)) => {
                    texture.set(image, egui::TextureOptions::LINEAR);
                    texture
                }
                None => ui
                    .ctx()
                    .load_texture("cad-view", image, egui::TextureOptions::LINEAR),
            };
            self.drawn = Some((wanted, raster, texture));
        }
        if let Some((_, _, texture)) = &self.drawn {
            ui.painter().image(
                texture.id(),
                rect,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
    }

    fn item_at(&self, rect: Rect, at: egui::Pos2, model: &CadModel) -> Option<Picked> {
        let (drawn, raster, _) = self.drawn.as_ref()?;
        let share = (at - rect.min) / rect.size();
        let pixel =
            |share: f32, side: usize| ((share * side as f32).max(0.) as usize).min(side - 1);
        item(
            model,
            raster.item_at(pixel(share.x, drawn.size[0]), pixel(share.y, drawn.size[1])),
        )
    }
}

fn item(model: &CadModel, item: u32) -> Option<Picked> {
    let at = item.checked_sub(NOTHING + 1)? as usize;
    match model.view.faces.get(at) {
        Some(face) => Some(Picked::Face(face.face.clone())),
        None => model
            .view
            .edges
            .get(at - model.view.faces.len())
            .map(|edge| Picked::Edge(edge.edge.clone())),
    }
}

fn paint(model: &CadModel, inside: Option<&CadModel>, drawn: &Drawn, palette: Palette) -> Raster {
    let mut raster = Raster::new(drawn.size, drawn.background);
    let toward = drawn.camera.axes();
    let light = unit(std::array::from_fn(|axis| {
        0.35 * toward[0][axis] + 0.5 * toward[1][axis] + 0.8 * toward[2][axis]
    }));
    let part_is_picked = |body: &str| {
        model
            .part_of_body(body)
            .is_some_and(|part| drawn.marks.picked.contains(&Picked::Part(part.id.clone())))
    };
    let change = match drawn.marks.change_state {
        Some(ChangeState::Accepted) => palette.pass,
        Some(ChangeState::Refused) => palette.edge,
        _ => palette.caution,
    };
    let mut next = NOTHING;
    let mut washed = Vec::new();
    for face in inside.iter().flat_map(|inside| &inside.view.faces) {
        for triangle in &face.triangles {
            let corners = triangle.map(|at| face.points_m[at as usize]);
            washed.push((corners, palette.accent, 0.3));
        }
    }
    for shown in &model.view.faces {
        next += 1;
        let Some(face) = model.face(&shown.face) else {
            continue;
        };
        if !model.body_is_shown(&face.body.0) {
            continue;
        }
        let [red, green, blue] = model.face_colour(face);
        let own = Color32::from_rgb(red, green, blue);
        let colour = if drawn.marks.picked.contains(&Picked::Face(face.id.clone()))
            || part_is_picked(&face.body.0)
        {
            own.lerp_to_gamma(palette.accent, 0.65)
        } else if drawn.marks.change_faces.contains(&face.id) {
            own.lerp_to_gamma(change, 0.75)
        } else if drawn.marks.region.contains(&face.id) {
            own.lerp_to_gamma(palette.accent, 0.4)
        } else {
            own
        };
        let is_faded = drawn.marks.fades && !drawn.marks.region.contains(&face.id);
        for triangle in &shown.triangles {
            let corners = triangle.map(|at| shown.points_m[at as usize]);
            let normal = unit(cross(
                subtract(corners[1], corners[0]),
                subtract(corners[2], corners[0]),
            ));
            let shade = 0.45 + 0.55 * dot(normal, light).abs();
            if is_faded {
                washed.push((corners, scaled(colour, shade as f32), 0.12));
                continue;
            }
            raster.triangle(
                corners.map(|point| screen(&drawn.camera, point, drawn.size)),
                next,
                scaled(colour, shade as f32),
            );
        }
    }
    let line = if drawn.dark {
        Color32::from_gray(12)
    } else {
        Color32::from_gray(40)
    };
    for shown in &model.view.edges {
        next += 1;
        let Some(edge) = model.edge(&shown.edge) else {
            continue;
        };
        if !model.body_is_shown(&edge.body.0) {
            continue;
        }
        let (colour, width) = if drawn.marks.picked.contains(&Picked::Edge(edge.id.clone())) {
            (palette.accent, 4)
        } else if drawn.marks.change_edges.contains(&edge.id) {
            (change, 4)
        } else {
            (
                line.lerp_to_gamma(drawn.background, if drawn.marks.fades { 0.5 } else { 0. }),
                1,
            )
        };
        for pair in shown.points_m.windows(2) {
            raster.line(
                screen(&drawn.camera, pair[0], drawn.size),
                screen(&drawn.camera, pair[1], drawn.size),
                next,
                colour,
                width,
            );
        }
    }
    for (corners, colour, share) in washed {
        raster.wash(
            corners.map(|point| screen(&drawn.camera, point, drawn.size)),
            colour,
            share,
        );
    }
    raster
}

fn paint_note(
    painter: &egui::Painter,
    at: egui::Pos2,
    text: &str,
    palette: Palette,
    colour: Color32,
    ui: &egui::Ui,
) {
    let text = painter.layout_no_wrap(
        text.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        colour,
    );
    let rect = Rect::from_min_size(at, vec2(text.size().x + 16., Metrics::CONTROL));
    painter.rect(
        rect,
        Metrics::CORNER,
        palette.panel,
        Stroke::new(1., palette.divider),
        StrokeKind::Inside,
    );
    painter.galley(
        pos2(rect.left() + 8., rect.center().y - 0.5 * text.size().y),
        text,
        colour,
    );
}

fn paint_axes(painter: &egui::Painter, rect: Rect, camera: &CadCamera, dark: bool) {
    let origin = rect.right_bottom() - vec2(44., 44.);
    let [right, up, _] = camera.axes();
    let colours = if dark {
        [
            Color32::from_rgb(235, 95, 85),
            Color32::from_rgb(95, 210, 130),
            Color32::from_rgb(105, 175, 245),
        ]
    } else {
        [
            Color32::from_rgb(185, 35, 28),
            Color32::from_rgb(24, 120, 58),
            Color32::from_rgb(16, 95, 185),
        ]
    };
    for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
        let toward = vec2(right[axis] as f32, -up[axis] as f32);
        painter.line_segment(
            [origin, origin + toward * 24.],
            Stroke::new(2., colours[axis]),
        );
        painter.text(
            origin + toward * 34.,
            egui::Align2::CENTER_CENTER,
            name,
            egui::FontId::proportional(Metrics::CAPTION),
            colours[axis],
        );
    }
}

fn scaled(colour: Color32, by: f32) -> Color32 {
    let [red, green, blue, _] = colour.to_array();
    let part = |channel: u8| (f32::from(channel) * by).min(255.) as u8;
    Color32::from_rgb(part(red), part(green), part(blue))
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn subtract(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn cross([ax, ay, az]: [f64; 3], [bx, by, bz]: [f64; 3]) -> [f64; 3] {
    [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx]
}

fn unit(a: [f64; 3]) -> [f64; 3] {
    let length = dot(a, a).sqrt();
    if length > 0. {
        a.map(|value| value / length)
    } else {
        a
    }
}
