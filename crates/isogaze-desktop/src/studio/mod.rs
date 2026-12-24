pub mod agent;
pub mod direct;
pub mod drafts;
pub mod model;
pub mod panels;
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
use isogaze_pipeline::ChangeId;

use crate::design::{
    ControlKind, ControlState, Icon, Metrics, Palette, ViewportBackground, icon_label_button,
    segmented_control,
};
use crate::native_open::{NativeOpenResult, open_dialog_async};

use agent::{AgentAction, AgentState};
use model::{CadModel, DOCUMENT_FILE, Picked};
use panels::{AssignmentForm, button, heading, help, status};
use service::{Work, is_step};
use sketch::SketchEditor;
use tree::TreeState;
use viewport::{CadView, Marks, Shown, ViewAction};

const LOADING: Duration = Duration::from_millis(50);
const SHAPE_TYPES: [&str; 3] = ["step", "stp", "json"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StudioTab {
    #[default]
    Agent,
    Properties,
    Changes,
    Parameters,
    Sketch,
}

impl StudioTab {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::Agent, "Agent"),
        (Self::Properties, "Properties"),
        (Self::Changes, "Repairs"),
        (Self::Parameters, "Parameters"),
        (Self::Sketch, "Sketch"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StudioAction {
    ReviewProposal,
}

#[derive(Default)]
struct Shapes {
    ready: HashMap<PathBuf, Result<CadModel, String>>,
    loading: HashMap<PathBuf, Work>,
}

#[derive(Default)]
pub struct StudioState {
    pub model: Option<CadModel>,
    pub tab: StudioTab,
    pub picked: Vec<Picked>,
    shows_draft: bool,
    shown_change: Option<ChangeId>,
    shown_region: Option<String>,
    region_name: String,
    notice: Option<Result<String, String>>,
    opening: Option<Work>,
    as_read: Option<CadModel>,
    assignment: AssignmentForm,
    dialog: Option<Receiver<NativeOpenResult>>,
    shapes: Shapes,
    view: CadView,
    other_view: CadView,
    tree: TreeState,
    pub agent: AgentState,
    pub sketch: SketchEditor,
    sketch_reason: String,
}

pub fn is_shape_file(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == DOCUMENT_FILE) || is_step(path)
}

impl StudioState {
    pub fn open(&mut self, path: PathBuf) {
        self.notice = None;
        self.opening = Some(Work::open(path));
    }

    pub fn show_model(&mut self, model: CadModel) {
        self.view.camera.fit(&model);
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

    pub fn is_busy(&self) -> bool {
        self.opening.is_some() || !self.shapes.loading.is_empty()
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        if self.is_busy() {
            ctx.request_repaint_after(LOADING);
        }
        if let Some(loaded) = self.opening.as_ref().and_then(Work::finished) {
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
                Err(error) => self.notice = Some(Err(error.to_string())),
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
        let shapes = &mut self.shapes;
        shapes.loading.retain(|path, work| match work.finished() {
            None => true,
            Some(loaded) => {
                shapes
                    .ready
                    .insert(path.clone(), loaded.map_err(|error| error.to_string()));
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
        self.poll(&ctx);
        let mut action = None;
        self.top_bar(ui, palette);
        let drafted = self
            .shows_draft
            .then_some(self.agent.iteration)
            .flatten()
            .and_then(|at| self.agent.shape(at));
        for path in [
            drafted.clone(),
            self.agent.compared_with.and_then(|at| self.agent.shape(at)),
        ]
        .into_iter()
        .flatten()
        {
            if !self.shapes.ready.contains_key(&path) && !self.shapes.loading.contains_key(&path) {
                self.shapes.loading.insert(path.clone(), Work::open(path));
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
            .default_size(350.)
            .min_size(290.)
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
                    if self.shows_draft && self.agent.iteration.is_some() {
                        if button(ui, "Back to the design", ControlKind::Secondary, true) {
                            self.shows_draft = false;
                            self.forget_selection();
                        }
                        ui.colored_label(palette.caution, "You see a draft, not the design.");
                    }
                    self.repaired_ui(ui);
                    if let Some(work) = &self.opening {
                        ui.spinner();
                        ui.label(format!("{} {}", work.what, work.path.display()));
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
        egui::Panel::bottom("studio-regions")
            .resizable(true)
            .default_size(150.)
            .frame(egui::Frame::new())
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let changed = panels::regions(ui, model, &mut self.shown_region);
                        if changed.is_some() {
                            self.notice = changed;
                        }
                    });
            });
        if let Some((item, add)) = self.tree.ui(ui, model, &self.picked) {
            select(&mut self.picked, item, add);
            self.shown_change = None;
            if self.tab != StudioTab::Parameters {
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
        segmented_control(ui, palette, &mut self.tab, &StudioTab::ALL);
        let mut action = None;
        egui::ScrollArea::vertical()
            .id_salt(("studio-side", self.tab as u8))
            .auto_shrink([false, false])
            .show(ui, |ui| {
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
                    (StudioTab::Parameters, _) => self.agent.parameters_ui(ui),
                    (StudioTab::Sketch, _) => {
                        let regions = self.agent.regions();
                        self.sketch.controls(ui, &regions);
                        if let Some(saved) = save_sketch(
                            ui,
                            &mut self.agent,
                            &mut self.sketch,
                            &mut self.sketch_reason,
                        ) {
                            self.notice = Some(saved);
                        }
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
                    }
                    (StudioTab::Changes, Some(model)) => {
                        if panels::changes(
                            ui,
                            model,
                            &mut self.shown_change,
                            &mut self.picked,
                            self.opening.is_some(),
                        ) {
                            self.opening = Some(Work::apply(model));
                        }
                    }
                    (_, None) => help(ui, "Open a shape first."),
                }
            });
        action
    }

    fn middle(
        &mut self,
        ui: &mut egui::Ui,
        background: ViewportBackground,
        drafted: Option<&Path>,
    ) {
        if self.tab == StudioTab::Sketch {
            self.sketch.canvas(ui);
            return;
        }
        if self.shows_draft
            && let Some(at) = self.agent.iteration
        {
            let Some(path) = drafted else {
                centred(ui, &format!("Iteration {at} has no shape."));
                return;
            };
            let after = self.shapes.ready.get(path);
            let before = self
                .agent
                .compared_with
                .and_then(|at| Some((at, self.agent.shape(at)?)))
                .and_then(|(at, path)| Some((at, self.shapes.ready.get(&path)?)));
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
            let marks = marks(model, &self.picked, &self.shown_region, &self.shown_change);
            let mut chosen = None;
            match before {
                Some((other, Ok(before))) => {
                    self.other_view.camera = self.view.camera;
                    ui.columns(2, |columns| {
                        self.other_view.ui(
                            &mut columns[0],
                            "cad-before",
                            &Shown {
                                model: before,
                                marks: Marks::default(),
                                notice: Some(&format!("Before: iteration {other}")),
                                background,
                            },
                        );
                        if self.other_view.camera != self.view.camera {
                            self.view.camera = self.other_view.camera;
                        }
                        chosen = self.view.ui(
                            &mut columns[1],
                            "cad-after",
                            &Shown {
                                model,
                                marks,
                                notice: Some(&format!("After: iteration {at}")),
                                background,
                            },
                        );
                    });
                }
                _ => {
                    chosen = self.view.ui(
                        ui,
                        "cad-draft",
                        &Shown {
                            model,
                            marks,
                            notice: Some(&format!("Draft, iteration {at}")),
                            background,
                        },
                    );
                }
            }
            if let Some(chosen) = chosen {
                self.choose(chosen, Some(path));
            }
            return;
        }
        let Some(model) = &self.model else {
            self.empty(ui);
            return;
        };
        let marks = marks(model, &self.picked, &self.shown_region, &self.shown_change);
        let chosen = self.view.ui(
            ui,
            "cad-model",
            &Shown {
                model,
                marks,
                notice: None,
                background,
            },
        );
        if let Some(chosen) = chosen {
            self.choose(chosen, None);
        }
    }

    fn choose(&mut self, chosen: ViewAction, drafted: Option<&Path>) {
        match chosen {
            ViewAction::Clear => self.forget_selection(),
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
                self.tab = StudioTab::Properties;
            }
        }
    }

    fn empty(&mut self, ui: &mut egui::Ui) {
        centred(ui, "Open a shape, or ask the agent for one on the right.");
    }
}

fn save_sketch(
    ui: &mut egui::Ui,
    agent: &mut AgentState,
    editor: &mut SketchEditor,
    reason: &mut String,
) -> Option<Result<String, String>> {
    heading(ui, "Draft");
    if !agent.takes_changes() {
        help(
            ui,
            "A sketch is saved in a draft. Start one under Agent, then come back here.",
        );
        return None;
    }
    if let Some(sketch) = agent.sketch()
        && button(ui, "Load the sketch of the draft", ControlKind::Quiet, true)
    {
        *editor = SketchEditor::new(sketch);
    }
    let field = ui.add(
        egui::TextEdit::singleline(reason)
            .desired_width(f32::INFINITY)
            .hint_text("What is this sketch for?"),
    );
    field.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Reason for the sketch")
    });
    let finished = editor.finished();
    if !button(
        ui,
        "Add to draft",
        ControlKind::Primary,
        finished.is_ok() && !reason.trim().is_empty(),
    ) {
        return None;
    }
    let saved = finished
        .and_then(|sketch| agent.add_sketch(sketch, reason))
        .map(|at| format!("The sketch is iteration {at} of the draft. It is not built yet."));
    if saved.is_ok() {
        reason.clear();
    }
    Some(saved)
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
