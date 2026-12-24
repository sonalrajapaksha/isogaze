pub mod agent;
pub mod design;
pub mod direct;
pub mod drafts;
pub mod model;
pub mod panels;
mod preview;
mod raster;
mod service;
pub mod sketch;
#[cfg(test)]
mod tests;
mod tree;
pub mod viewport;

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Duration;

use eframe::egui;
use isogaze_pipeline::{ChangeId, FaceId};

use crate::design::{
    ControlKind, ControlState, Icon, Metrics, Palette, ViewportBackground, icon_label_button,
    segmented_control,
};
use crate::native_open::{NativeOpenResult, open_dialog_async};

use agent::{Against, AgentAction, AgentState};
use design::{DesignState, RegionRow, picked_faces};
use direct::DirectEdit;
use model::{CadModel, DOCUMENT_FILE, Picked};
use panels::{AssignmentForm, button, heading, help, status};
use preview::{Candidate, Preview, PreviewEnd};
use service::{Task, is_step};
use sketch::SketchEditor;
use tree::TreeState;
use viewport::{CadView, Marks, Shown, ViewAction};

const LOADING: Duration = Duration::from_millis(50);
const SHAPE_TYPES: [&str; 3] = ["step", "stp", "json"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StudioTab {
    #[default]
    Agent,
    Design,
    Properties,
    Changes,
    Parameters,
    Sketch,
}

impl StudioTab {
    pub const ALL: [(Self, &'static str); 6] = [
        (Self::Agent, "Agent"),
        (Self::Design, "Design"),
        (Self::Properties, "Properties"),
        (Self::Changes, "Repairs"),
        (Self::Parameters, "Parameters"),
        (Self::Sketch, "Sketch"),
    ];
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StudioAction {
    ReviewProposal,
    ReviewEntry(String),
}

#[derive(Default)]
struct Shapes {
    ready: HashMap<PathBuf, Result<CadModel, String>>,
    loading: HashMap<PathBuf, Task<CadModel>>,
}

#[derive(Default)]
pub struct StudioState {
    pub model: Option<CadModel>,
    pub tab: StudioTab,
    pub picked: Vec<Picked>,
    shows_draft: bool,
    pick_context: (bool, Option<PathBuf>),
    shown_change: Option<ChangeId>,
    shown_region: Option<String>,
    region_name: String,
    notice: Option<Result<String, String>>,
    opening: Option<Task<CadModel>>,
    as_read: Option<CadModel>,
    assignment: AssignmentForm,
    dialog: Option<Receiver<NativeOpenResult>>,
    shapes: Shapes,
    view: CadView,
    other_view: CadView,
    tree: TreeState,
    pub agent: AgentState,
    pub sketch: SketchEditor,
    preview: Option<Preview>,
    framed: Option<String>,
    edit: DirectForm,
    pub design: DesignState,
    draft_regions: Option<(PathBuf, Vec<RegionRow>)>,
}

pub fn is_shape_file(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == DOCUMENT_FILE) || is_step(path)
}

impl StudioState {
    pub fn open(&mut self, path: PathBuf) {
        self.notice = None;
        self.opening = Some(Task::open(path));
    }

    pub fn show_model(&mut self, model: CadModel) {
        self.model = Some(model);
        self.as_read = None;
        self.shows_draft = false;
        self.forget_selection();
        self.tree = TreeState::default();
        self.tab = StudioTab::Properties;
    }

    fn forget_selection(&mut self) {
        self.picked.clear();
        self.shown_change = None;
        self.shown_region = None;
    }

    fn end_preview(&mut self, end: PreviewEnd) {
        self.preview = None;
        if let PreviewEnd::Added(at) = end {
            self.notice = Some(Ok(format!("Your change is iteration {at} of the draft.")));
            self.agent.show_last();
            self.shows_draft = true;
            self.forget_selection();
        }
    }

    pub fn is_busy(&self) -> bool {
        self.opening.is_some()
            || !self.shapes.loading.is_empty()
            || self.preview.as_ref().is_some_and(Preview::is_busy)
            || self.design.is_busy()
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if self.is_busy() {
            ctx.request_repaint_after(LOADING);
        }
        if let Some(loaded) = self.opening.as_ref().and_then(Task::finished) {
            self.opening = None;
            match loaded {
                Ok(model) if model.repaired.is_some() => {
                    self.notice =
                        Some(Ok("You see the repaired shape. It is not saved yet.".into()));
                    let as_read = self.as_read.take().or_else(|| self.model.take());
                    self.show_model(model);
                    self.as_read = as_read;
                    self.tab = StudioTab::Changes;
                }
                Ok(model) => self.show_model(model),
                Err(error) => self.notice = Some(Err(error)),
            }
        }
        if let Some(dialog) = &self.dialog {
            match dialog.try_recv() {
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(TryRecvError::Disconnected) | Ok(NativeOpenResult::Cancelled) => {
                    self.dialog = None;
                }
                Ok(NativeOpenResult::Selected(path)) => {
                    self.dialog = None;
                    self.open(path);
                }
                Ok(NativeOpenResult::Unavailable(reason)) => {
                    self.dialog = None;
                    self.notice = Some(Err(reason));
                }
            }
        }
        if let Some(end) = self.preview.as_mut().and_then(Preview::poll) {
            self.end_preview(end);
        }
        let shapes = &mut self.shapes;
        shapes.loading.retain(|path, work| match work.finished() {
            None => true,
            Some(loaded) => {
                shapes.ready.insert(path.clone(), loaded);
                false
            }
        });
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        background: ViewportBackground,
        project: Option<&Path>,
    ) -> Option<StudioAction> {
        let ctx = ui.ctx().clone();
        let palette = Palette::for_ui(ui);
        self.agent.set_project(project);
        self.agent.poll(&ctx);
        if self
            .preview
            .as_ref()
            .is_some_and(|preview| !preview.belongs_to(&self.agent) && !preview.is_saving())
        {
            self.end_preview(PreviewEnd::Discarded);
        }
        self.shows_draft |= self.model.is_none() && self.agent.iteration.is_some();
        self.poll(&ctx);
        let mut action = None;
        self.top_bar(ui, palette);
        let drafted = self
            .shows_draft
            .then_some(self.agent.iteration)
            .flatten()
            .and_then(|at| self.agent.shape(at));
        let drafted = if self.tab == StudioTab::Design {
            self.design.poll(project);
            self.design.shape_key()
        } else {
            self.design.look_again();
            drafted
        };
        let context = (self.tab == StudioTab::Design, drafted.clone());
        if self.pick_context != context {
            self.forget_selection();
            self.pick_context = context;
        }
        if let Some(path) = &drafted
            && self.tab != StudioTab::Design
            && self.draft_regions.as_ref().is_none_or(|(of, _)| of != path)
        {
            self.draft_regions = Some((path.clone(), self.agent.draft_regions()));
        }
        let wanted: Vec<_> = [
            drafted.clone(),
            self.preview
                .as_ref()
                .and_then(|preview| preview.before(&self.agent))
                .map(|(_, path)| path),
            self.agent
                .compared_with
                .and_then(|against| self.agent.shape_against(against)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let has_failed = wanted
            .iter()
            .any(|path| matches!(self.shapes.ready.get(path), Some(Err(_))));
        if has_failed {
            ui.horizontal(|ui| {
                help(ui, "A shape could not be shown.");
                if button(ui, "Try again", ControlKind::Secondary, true) {
                    self.design.look_again();
                    self.shapes
                        .ready
                        .retain(|path, shape| shape.is_ok() || !wanted.contains(path));
                }
            });
        }
        for path in wanted {
            if !self.shapes.ready.contains_key(&path) && !self.shapes.loading.contains_key(&path) {
                let is_design = Some(&path) == self.design.shape_key().as_ref();
                if is_design && let Some(project) = self.design.project() {
                    let task = design::read_design(project, path.clone());
                    self.shapes.loading.insert(path, task);
                    continue;
                }
                let task = match self.agent.design() {
                    Some(part) if path.file_name().is_some_and(|name| name == "design") => {
                        Task::build(part.clone())
                    }
                    _ => Task::open(path.clone()),
                };
                self.shapes.loading.insert(path, task);
            }
        }
        let frame = egui::Frame::new()
            .fill(palette.panel)
            .inner_margin(egui::Margin::same(Metrics::PANEL_INSET));
        egui::Panel::left("studio-tree")
            .resizable(true)
            .default_size(250.)
            .min_size(180.)
            .frame(frame)
            .show(ui, |ui| self.left_side(ui, drafted.as_deref()));
        egui::Panel::right("studio-side")
            .resizable(true)
            .default_size(380.)
            .min_size(360.)
            .frame(frame)
            .show(ui, |ui| {
                action = self.right_side(ui, palette, drafted.as_deref());
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(palette.panel).inner_margin(8))
            .show(ui, |ui| self.middle(ui, background, drafted.as_deref()));
        action
    }

    fn top_bar(&mut self, ui: &mut egui::Ui, palette: Palette) {
        egui::Frame::new()
            .fill(palette.chassis)
            .inner_margin(egui::Margin::symmetric(8, 4))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.set_width(ui.available_width());
                    let state = if self.dialog.is_some() || self.opening.is_some() {
                        ControlState::Disabled
                    } else {
                        ControlState::Ready
                    };
                    if icon_label_button(
                        ui,
                        Icon::Open,
                        "Open shape",
                        palette,
                        ControlKind::Secondary,
                        state,
                    )
                    .clicked()
                    {
                        let folder = self
                            .model
                            .as_ref()
                            .and_then(|model| model.path.parent())
                            .map(Path::to_path_buf);
                        self.dialog = Some(open_dialog_async(
                            folder,
                            "Open a shape",
                            SHAPE_TYPES.to_vec(),
                        ));
                    }
                    if self.shows_draft
                        && self.tab != StudioTab::Design
                        && self.agent.iteration.is_some()
                    {
                        if self.model.is_some()
                            && button(ui, "Back to the design", ControlKind::Secondary, true)
                        {
                            self.shows_draft = false;
                            self.forget_selection();
                        }
                        ui.colored_label(palette.caution, "You see a draft, not the design.");
                    }
                    self.repaired_ui(ui);
                    if let Some(work) = &self.opening {
                        ui.spinner();
                        ui.label(&work.what);
                        if button(ui, "Cancel", ControlKind::Secondary, true) {
                            work.cancel();
                        }
                    }
                    match &self.notice {
                        Some(Ok(text)) => status(ui, Icon::Check, palette.pass, text),
                        Some(Err(text)) => status(ui, Icon::Error, palette.fault, text),
                        None => {}
                    }
                });
            });
    }

    fn repaired_ui(&mut self, ui: &mut egui::Ui) {
        if self.shows_draft || self.opening.is_some() {
            return;
        }
        let Some(model) = &mut self.model else { return };
        if model.repaired.is_some() && button(ui, "Save repaired shape", ControlKind::Primary, true)
        {
            self.notice = Some(
                model
                    .save_repaired()
                    .map(|path| format!("Saved {}", path.display())),
            );
        }
        if self.as_read.is_some()
            && button(
                ui,
                "Back to the shape as read",
                ControlKind::Secondary,
                true,
            )
            && let Some(as_read) = self.as_read.take()
        {
            self.show_model(as_read);
            self.notice = None;
        }
    }

    fn left_side(&mut self, ui: &mut egui::Ui, drafted: Option<&Path>) {
        let model = match drafted {
            Some(path) => self
                .shapes
                .ready
                .get_mut(path)
                .and_then(|model| model.as_mut().ok()),
            None => self.model.as_mut(),
        };
        let Some(model) = model else {
            help(ui, "The parts of the shape appear here.");
            return;
        };
        if self.tab != StudioTab::Design {
            egui::Panel::bottom("studio-regions")
                .resizable(true)
                .default_size(150.)
                .frame(egui::Frame::new())
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let changed = panels::regions(
                                ui,
                                model,
                                &mut self.shown_region,
                                drafted.is_some(),
                            );
                            if changed.is_some() {
                                self.notice = changed;
                            }
                        });
                });
        }
        if let Some((item, add)) = self.tree.ui(ui, model, &self.picked) {
            select(&mut self.picked, item, add);
            self.shown_change = None;
            if !matches!(self.tab, StudioTab::Parameters | StudioTab::Design) {
                self.tab = StudioTab::Properties;
            }
        }
    }

    fn right_side(
        &mut self,
        ui: &mut egui::Ui,
        palette: Palette,
        drafted: Option<&Path>,
    ) -> Option<StudioAction> {
        let was_design = self.tab == StudioTab::Design;
        segmented_control(ui, palette, &mut self.tab, &StudioTab::ALL);
        if was_design != (self.tab == StudioTab::Design) {
            self.forget_selection();
            ui.ctx().request_repaint();
            return None;
        }
        let mut action = None;
        let mut candidate = None;
        egui::ScrollArea::vertical()
            .id_salt(("studio-side", self.tab as u8))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let (Some(preview), Some(project)) = (&mut self.preview, self.agent.project()) {
                    let before = preview
                        .before(&self.agent)
                        .and_then(|(_, path)| self.shapes.ready.get(&path)?.as_ref().ok());
                    if let Some(end) = preview.ui(ui, project, before) {
                        self.end_preview(end);
                    }
                    return;
                }
                let model = match drafted {
                    Some(path) => self
                        .shapes
                        .ready
                        .get_mut(path)
                        .and_then(|model| model.as_mut().ok()),
                    None => self.model.as_mut(),
                };
                match (self.tab, model) {
                    (StudioTab::Agent, _) => match self.agent.ui(ui) {
                        Some(AgentAction::ShowIteration) => {
                            self.shows_draft = true;
                            self.forget_selection();
                        }
                        Some(AgentAction::ReviewProposal) => {
                            action = Some(StudioAction::ReviewProposal);
                        }
                        None => {}
                    },
                    (StudioTab::Design, Some(model)) => {
                        let units = model.units();
                        action = self
                            .design
                            .ui(ui, &self.picked, units)
                            .map(StudioAction::ReviewEntry);
                    }
                    (StudioTab::Design, None) => help(ui, &self.design.why_empty()),
                    (StudioTab::Parameters, _) => candidate = self.agent.parameters_ui(ui),
                    (StudioTab::Sketch, _) => {
                        let regions = self.agent.regions();
                        self.sketch.controls(ui, &regions);
                        candidate = preview_sketch(ui, &self.agent, &mut self.sketch);
                    }
                    (StudioTab::Properties, Some(model)) => {
                        let assigned = panels::unmatched_regions(
                            ui,
                            model,
                            &self.picked,
                            &mut self.shown_region,
                            &mut self.assignment,
                        );
                        let saved = panels::properties(
                            ui,
                            model,
                            &self.picked,
                            &mut self.region_name,
                            drafted.is_some(),
                        )
                        .or(assigned);
                        if saved.is_some() {
                            self.notice = saved;
                        }
                        if let Some(path) = drafted {
                            candidate = self.edit.ui(ui, &self.agent, model, &self.picked);
                            let faces = picked_faces(&self.picked);
                            if let Some((of, rows)) = &self.draft_regions
                                && of == path
                                && self.agent.takes_changes()
                                && let Some(name) = design::draft_regions_ui(
                                    ui,
                                    rows,
                                    &faces,
                                    &mut self.shown_region,
                                )
                            {
                                let faces: Vec<_> =
                                    faces.iter().filter_map(|id| model.face(id)).collect();
                                let source = direct::region(&faces, &model.document.faces);
                                candidate = self.agent.with_region(&name, source);
                            }
                        }
                    }
                    (StudioTab::Changes, Some(model)) => {
                        if panels::changes(
                            ui,
                            model,
                            &mut self.shown_change,
                            &mut self.picked,
                            self.opening.is_some(),
                        ) {
                            self.opening = Some(Task::apply(model));
                        }
                    }
                    (_, None) => help(ui, "Open a shape first."),
                }
            });
        if let Some(candidate) = candidate {
            self.preview = self.agent.preview(candidate);
            self.notice = None;
        }
        action
    }

    fn middle(
        &mut self,
        ui: &mut egui::Ui,
        background: ViewportBackground,
        drafted: Option<&Path>,
    ) {
        if let Some(preview) = &self.preview {
            let before = preview
                .before(&self.agent)
                .and_then(|(at, path)| Some((at, self.shapes.ready.get(&path)?.as_ref().ok()?)));
            match &preview.shape {
                None => centred(ui, "Building the shape"),
                Some(Err(_)) => centred(
                    ui,
                    "This change gives no shape. See the reason on the right.",
                ),
                Some(Ok(after)) => {
                    let draft = self.agent.current().map(|draft| &draft.id);
                    frame(&mut self.framed, &mut self.view, draft, after);
                    side_by_side(
                        ui,
                        [&mut self.other_view, &mut self.view],
                        before.map(|(at, model)| (Ok(model), format!("Before: iteration {at}"))),
                        (after, "After: preview, not added yet"),
                        Marks::default(),
                        background,
                    );
                }
            }
            return;
        }
        if self.tab == StudioTab::Sketch {
            self.sketch.canvas(ui);
            return;
        }
        if self.tab == StudioTab::Design {
            let shape = drafted.and_then(|path| Some((path, self.shapes.ready.get(path)?)));
            let (path, model) = match shape {
                Some((path, Ok(model))) => (path, model),
                Some((_, Err(error))) => {
                    centred(ui, error);
                    return;
                }
                None => {
                    centred(ui, &self.design.why_empty());
                    return;
                }
            };
            frame(&mut self.framed, &mut self.view, Some(&model.key), model);
            let units = model.units();
            let places: Vec<_> = self
                .design
                .leaks()
                .iter()
                .map(|leak| {
                    let width = units.length(leak.width_m);
                    (leak.place_m, format!("Leak, at least {width} wide"))
                })
                .collect();
            mouse_help(ui);
            let chosen = self.view.ui(
                ui,
                "cad-design",
                &Shown {
                    model,
                    marks: self.design.marks(&self.picked),
                    notice: None,
                    background,
                    inside: self.design.volume(),
                    places: &places,
                },
            );
            if let Some(chosen) = chosen {
                self.choose(chosen, Some(path));
            }
            return;
        }
        if self.shows_draft
            && let Some(at) = self.agent.iteration
        {
            let Some(path) = drafted else {
                centred(ui, &self.agent.why_no_shape(at));
                return;
            };
            let after = self.shapes.ready.get(path);
            let before = self
                .agent
                .compared_with
                .map(|against| (against, shape_before(&self.agent, &self.shapes, against)));
            let model = match after {
                None => {
                    centred(ui, "Reading the shape");
                    return;
                }
                Some(Err(error)) => {
                    centred(ui, error);
                    return;
                }
                Some(Ok(model)) => model,
            };
            let mut marks = marks(model, &self.picked, &self.shown_region, &self.shown_change);
            if let Some((of, rows)) = &self.draft_regions
                && of == path
                && let Some(row) = rows
                    .iter()
                    .find(|row| Some(&row.name) == self.shown_region.as_ref())
            {
                marks.region = row.faces.iter().cloned().collect();
            }
            let draft = self.agent.current().map(|draft| &draft.id);
            frame(&mut self.framed, &mut self.view, draft, model);
            let title = if before.is_some() { "After" } else { "Draft" };
            let chosen = side_by_side(
                ui,
                [&mut self.other_view, &mut self.view],
                before.map(|(against, model)| (model, format!("Before: {}", against.label()))),
                (model, &format!("{title}: iteration {at}")),
                marks,
                background,
            );
            if let Some(chosen) = chosen {
                self.choose(chosen, Some(path));
            }
            return;
        }
        let Some(model) = &self.model else {
            self.empty(ui);
            return;
        };
        frame(&mut self.framed, &mut self.view, Some(&model.key), model);
        let marks = marks(model, &self.picked, &self.shown_region, &self.shown_change);
        mouse_help(ui);
        let chosen = self.view.ui(
            ui,
            "cad-model",
            &Shown {
                model,
                marks,
                notice: None,
                background,
                inside: None,
                places: &[],
            },
        );
        if let Some(chosen) = chosen {
            self.choose(chosen, None);
        }
    }

    fn choose(&mut self, chosen: ViewAction, drafted: Option<&Path>) {
        match chosen {
            ViewAction::Clear => {
                self.forget_selection();
                self.design.focus = None;
            }
            ViewAction::Pick { item, add } => {
                let model = match drafted {
                    Some(path) => self
                        .shapes
                        .ready
                        .get(path)
                        .and_then(|model| model.as_ref().ok()),
                    None => self.model.as_ref(),
                };
                if let Some(model) = model {
                    self.tree.reveal(model, &item);
                }
                self.shown_change = None;
                select(&mut self.picked, item, add);
                if self.tab != StudioTab::Design {
                    self.tab = StudioTab::Properties;
                }
            }
        }
    }

    fn empty(&mut self, ui: &mut egui::Ui) {
        centred(ui, "Open a shape, or ask the agent for one on the right.");
    }
}

fn mouse_help(ui: &mut egui::Ui) {
    help(ui, "Drag to turn, Shift-drag to move, scroll to zoom.");
}

fn frame(framed: &mut Option<String>, view: &mut CadView, of: Option<&String>, model: &CadModel) {
    if framed.as_ref() != of {
        *framed = of.cloned();
        view.camera.fit(model);
    }
}

fn shape_before<'a>(
    agent: &AgentState,
    shapes: &'a Shapes,
    against: Against,
) -> Result<&'a CadModel, String> {
    let Some(path) = agent.shape_against(against) else {
        return Err(match against {
            Against::Design => "The draft did not start from a design.".into(),
            Against::Iteration(at) => agent.why_no_shape(at),
        });
    };
    match shapes.ready.get(&path) {
        None => Err("Reading the shape".into()),
        Some(Err(error)) => Err(error.clone()),
        Some(Ok(model)) => Ok(model),
    }
}

fn side_by_side(
    ui: &mut egui::Ui,
    [other, main]: [&mut CadView; 2],
    before: Option<(Result<&CadModel, String>, String)>,
    (after, title): (&CadModel, &str),
    marks: Marks,
    background: ViewportBackground,
) -> Option<ViewAction> {
    mouse_help(ui);
    let after = Shown {
        model: after,
        marks,
        notice: Some(title),
        background,
        inside: None,
        places: &[],
    };
    let Some((model, title)) = before else {
        return main.ui(ui, "cad-after", &after);
    };
    other.camera = main.camera;
    ui.columns(2, |columns| {
        match model {
            Err(why) => {
                help(&mut columns[0], &title);
                centred(&mut columns[0], &why);
            }
            Ok(model) => {
                let before = Shown {
                    model,
                    marks: Marks::default(),
                    notice: Some(&title),
                    background,
                    inside: None,
                    places: &[],
                };
                other.ui(&mut columns[0], "cad-before", &before);
            }
        }
        if other.camera != main.camera {
            main.camera = other.camera;
        }
        main.ui(&mut columns[1], "cad-after", &after)
    })
}

fn preview_sketch(
    ui: &mut egui::Ui,
    agent: &AgentState,
    editor: &mut SketchEditor,
) -> Option<Candidate> {
    heading(ui, "Draft");
    if !agent.takes_changes() {
        help(
            ui,
            "A sketch is added to a draft. Start one under Agent, then come back here.",
        );
        return None;
    }
    if let Some(sketch) = agent.sketch() {
        help(ui, "The part has one sketch. Yours takes its place.");
        if button(ui, "Load the sketch of the draft", ControlKind::Quiet, true)
            && let Err(error) = editor.load(sketch)
        {
            help(ui, &error);
        }
    }
    let finished = editor.finished();
    if !button(ui, "Preview", ControlKind::Primary, finished.is_ok()) {
        return None;
    }
    agent.with_sketch(finished.ok()?)
}

#[derive(Default)]
struct DirectForm {
    face: Option<FaceId>,
    mm: f64,
    diameter_mm: f64,
    region: String,
}

impl DirectForm {
    fn ui(
        &mut self,
        ui: &mut egui::Ui,
        agent: &AgentState,
        model: &CadModel,
        picked: &[Picked],
    ) -> Option<Candidate> {
        self.region_ui(ui, agent, model, picked)
            .or(self.face_ui(ui, agent, model, picked))
    }

    fn region_ui(
        &mut self,
        ui: &mut egui::Ui,
        agent: &AgentState,
        model: &CadModel,
        picked: &[Picked],
    ) -> Option<Candidate> {
        let faces: Vec<_> = picked
            .iter()
            .filter_map(|item| match item {
                Picked::Face(id) => model.face(id),
                _ => None,
            })
            .collect();
        if faces.is_empty() || !agent.takes_changes() {
            return None;
        }
        heading(ui, "Name a region of the draft");
        help(ui, "A sketch can lie on a region that is one flat face.");
        let mut wanted = false;
        ui.horizontal(|ui| {
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.region)
                    .desired_width(150.)
                    .hint_text("Letters, digits and _"),
            );
            field.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Name of the draft region")
            });
            wanted = button(
                ui,
                "Preview region",
                ControlKind::Secondary,
                !self.region.trim().is_empty(),
            );
        });
        wanted
            .then(|| {
                agent.with_region(
                    self.region.trim(),
                    direct::region(&faces, &model.document.faces),
                )
            })
            .flatten()
    }

    fn face_ui(
        &mut self,
        ui: &mut egui::Ui,
        agent: &AgentState,
        model: &CadModel,
        picked: &[Picked],
    ) -> Option<Candidate> {
        let [Picked::Face(id)] = picked else {
            return None;
        };
        let face = model.face(id)?;
        if self.face.as_ref() != Some(id) {
            *self = Self {
                face: Some(id.clone()),
                region: std::mem::take(&mut self.region),
                mm: 1.,
                diameter_mm: direct::hole(face).map_or(0., |hole| 2. * hole.radius_mm),
            };
        }
        let (value, label, name) = if direct::is_flat(face) {
            (&mut self.mm, "Move outwards by", "Move face")
        } else {
            direct::hole(face).ok()?;
            (&mut self.diameter_mm, "New diameter", "Change hole")
        };
        heading(ui, name);
        if !agent.takes_changes() {
            help(ui, "This draft is closed. Start a new one to change it.");
            return None;
        }
        let mut wanted = false;
        ui.horizontal(|ui| {
            ui.label(label);
            let field = ui.add(
                egui::DragValue::new(value)
                    .speed(0.1)
                    .max_decimals(4)
                    .suffix(" mm"),
            );
            field.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::SpinButton,
                    true,
                    format!("{label}, in millimetres"),
                )
            });
            wanted = button(ui, "Preview", ControlKind::Primary, true);
        });
        let edit = if name == "Move face" {
            help(ui, "A negative distance moves the face inwards.");
            DirectEdit::MoveFace { mm: self.mm }
        } else {
            DirectEdit::ResizeHole {
                diameter_mm: self.diameter_mm,
            }
        };
        match edit.source(face) {
            Ok(source) if wanted => {
                agent.with_feature(&name.to_lowercase().replace(' ', "_"), source)
            }
            Ok(_) => None,
            Err(why) => {
                help(ui, &why);
                None
            }
        }
    }
}

fn centred(ui: &mut egui::Ui, text: &str) {
    ui.centered_and_justified(|ui| help(ui, text));
}

fn select(picked: &mut Vec<Picked>, item: Picked, add: bool) {
    if !add {
        *picked = vec![item];
    } else if let Some(at) = picked.iter().position(|other| *other == item) {
        picked.remove(at);
    } else {
        picked.push(item);
    }
}

fn marks(
    model: &CadModel,
    picked: &[Picked],
    region: &Option<String>,
    change: &Option<ChangeId>,
) -> Marks {
    let mut marks = Marks {
        picked: picked.to_vec(),
        region: region.as_ref().map_or_else(BTreeSet::new, |name| {
            model.region_faces(name).into_iter().collect()
        }),
        ..Marks::default()
    };
    if let Some(change) = change {
        marks.of_change(model, change);
    }
    marks
}
