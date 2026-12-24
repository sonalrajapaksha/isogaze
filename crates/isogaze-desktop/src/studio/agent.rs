use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use isogaze_pipeline::draft::{Feature, Iteration, Parameter, Part};
use isogaze_pipeline::sketch::Sketch;

use crate::design::{Control, ControlKind, ControlState, Icon, Metrics, Palette, emphasis_label};

use super::drafts::{self, Draft, Outcome, Progress, Verdict, differences, outcome};
use super::model::{number, words};
use super::panels::{button, card, fact, heading, help, status};
use super::preview::{Candidate, Preview};

const SKETCH_PLACE: &str = "sketch";
const LOOK_AGAIN: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct AgentState {
    project: Option<PathBuf>,
    request: String,
    drafts: Vec<Draft>,
    draft: Option<String>,
    pub iteration: Option<usize>,
    pub compared_with: Option<Against>,
    follows: bool,
    looked: Option<Instant>,
    error: Option<String>,
    edits: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Against {
    Design,
    Iteration(usize),
}

impl Against {
    pub fn label(self) -> String {
        match self {
            Self::Design => "the design".into(),
            Self::Iteration(at) => format!("iteration {at}"),
        }
    }
}

pub enum AgentAction {
    ShowIteration,
    ReviewProposal,
}

impl AgentState {
    pub fn set_project(&mut self, project: Option<&Path>) {
        if self.project.as_deref() != project {
            *self = Self {
                project: project.map(Path::to_path_buf),
                request: std::mem::take(&mut self.request),
                ..Self::default()
            };
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(project) = &self.project else { return };
        ctx.request_repaint_after(LOOK_AGAIN);
        if self.looked.is_some_and(|at| at.elapsed() < LOOK_AGAIN) {
            return;
        }
        self.looked = Some(Instant::now());
        self.error = drafts::refresh(project, &mut self.drafts).err();
        if self.current().is_none() {
            self.choose(self.drafts.last().map(|draft| draft.id.clone()));
        }
        if self.follows {
            self.iteration = self.last_iteration();
        }
    }

    pub fn current(&self) -> Option<&Draft> {
        let id = self.draft.as_ref()?;
        self.drafts.iter().find(|draft| draft.id == *id)
    }

    fn last_iteration(&self) -> Option<usize> {
        self.current()?.iterations.len().checked_sub(1)
    }

    fn choose(&mut self, draft: Option<String>) {
        self.draft = draft;
        self.follows = true;
        self.iteration = self.last_iteration();
        self.compared_with = None;
        self.edits.clear();
    }

    pub fn shape(&self, iteration: usize) -> Option<PathBuf> {
        self.current()?.shape_path(iteration)
    }

    pub fn draft_regions(&self) -> Vec<super::design::RegionRow> {
        self.current()
            .zip(self.iteration)
            .map(|(draft, at)| super::design::draft_regions(draft, at))
            .unwrap_or_default()
    }

    pub fn why_no_shape(&self, iteration: usize) -> String {
        let why = self
            .current()
            .and_then(|draft| outcome(&draft.iterations.get(iteration)?.result).error)
            .unwrap_or_else(|| "It was recorded without one.".into());
        format!("Iteration {iteration} has no shape. {why}")
    }

    pub fn design(&self) -> Option<&Part> {
        self.current()?
            .record
            .start
            .as_ref()
            .filter(|start| start.from_design)
            .map(|start| &start.part)
    }

    pub fn shape_against(&self, against: Against) -> Option<PathBuf> {
        match against {
            Against::Design => {
                self.design()?;
                Some(self.current()?.directory.join("design"))
            }
            Against::Iteration(at) => self.shape(at),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<AgentAction> {
        let palette = Palette::for_ui(ui);
        heading(ui, "Ask for a part or a change");
        let field = ui.add(
            egui::TextEdit::multiline(&mut self.request)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("For example: make the bracket lighter, keep the stress below 180 MPa"),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::TextInput,
                true,
                "What the agent should design or change",
            )
        });
        ui.add_space(Metrics::UNIT);
        let ready = self.project.is_some() && !self.request.trim().is_empty();
        if button(ui, "Start draft", ControlKind::Primary, ready)
            && let Some(project) = self.project.clone()
        {
            match drafts::create(&project, &self.request) {
                Ok(id) => {
                    self.request.clear();
                    self.looked = None;
                    self.error = drafts::refresh(&project, &mut self.drafts).err();
                    self.choose(Some(id));
                }
                Err(error) => self.error = Some(error),
            }
        }
        help(
            ui,
            if self.project.is_some() {
                "Isogaze does not start an agent by itself. An agent that is connected to this project finds the request and works in a copy. Your design stays as it is."
            } else {
                "Open a saved project first. The draft is stored beside it."
            },
        );
        if let Some(error) = &self.error {
            status(ui, Icon::Error, palette.fault, error);
        }
        if self.drafts.is_empty() {
            return None;
        }
        let mut action = None;
        heading(ui, "Drafts");
        let mut chosen = self.draft.clone();
        egui::ComboBox::from_id_salt("studio-draft")
            .width(ui.available_width() - 8.)
            .selected_text(self.current().map_or_else(String::new, name))
            .show_ui(ui, |ui| {
                for draft in self.drafts.iter().rev() {
                    ui.selectable_value(&mut chosen, Some(draft.id.clone()), name(draft));
                }
            });
        if chosen != self.draft {
            self.choose(chosen);
            action = Some(AgentAction::ShowIteration);
        }
        action = self.draft_ui(ui).or(action);
        action
    }

    fn draft_ui(&mut self, ui: &mut egui::Ui) -> Option<AgentAction> {
        let palette = Palette::for_ui(ui);
        let id = self.draft.clone()?;
        let first = if self.design().is_some() {
            Against::Design
        } else {
            Against::Iteration(0)
        };
        let mut compared = None;
        let draft = self.drafts.iter_mut().find(|draft| draft.id == id)?;
        let mut action = None;
        ui.add_space(Metrics::UNIT);
        ui.add(egui::Label::new(&draft.record.request).wrap());
        let progress = draft.progress();
        let (icon, colour, text) = match progress {
            Progress::Waiting => (Icon::Info, palette.caution, "Waiting for an agent"),
            Progress::Working => (Icon::Run, palette.accent, "The agent is working"),
            Progress::Stopping => (
                Icon::Info,
                palette.caution,
                "Stop requested. No new iteration will be accepted.",
            ),
            Progress::Stopped => (Icon::Close, palette.secondary, "Stopped"),
            Progress::Finished => (Icon::Check, palette.accent, "Finished"),
        };
        status(ui, icon, colour, text);
        if let Some(error) = &draft.unreadable {
            status(ui, Icon::Error, palette.fault, error);
        }
        if matches!(progress, Progress::Waiting | Progress::Working)
            && button(ui, "Stop draft", ControlKind::Secondary, true)
            && let Err(error) = draft.request_stop()
        {
            self.error = Some(format!("The draft could not be stopped: {error}"));
        }
        if progress == Progress::Finished {
            match &draft.record.proposal_id {
                Some(proposal) => {
                    help(
                        ui,
                        &format!(
                            "Proposal {proposal} holds the result. Your design changes only when you approve it."
                        ),
                    );
                    ui.horizontal(|ui| {
                        if button(
                            ui,
                            "Show before and after",
                            ControlKind::Secondary,
                            draft.proposed.is_some(),
                        ) {
                            compared = draft.proposed.map(|at| (first, at));
                        }
                        if button(ui, "Review and decide", ControlKind::Primary, true) {
                            action = Some(AgentAction::ReviewProposal);
                        }
                    });
                }
                None => help(
                    ui,
                    "No proposal was made from this draft, so there is nothing to approve.",
                ),
            }
        }
        if draft.iterations.is_empty() {
            return action;
        }
        if let Some((before, at)) = compared {
            self.compared_with = Some(before);
            self.iteration = Some(at);
            self.follows = false;
            action = Some(AgentAction::ShowIteration);
        }
        self.compare_ui(ui);
        let draft = self.drafts.iter().find(|draft| draft.id == id)?;
        heading(ui, &format!("Iterations ({})", draft.iterations.len()));
        let mut chosen = None;
        for (at, iteration) in draft.iterations.iter().enumerate().rev() {
            let previous = at.checked_sub(1).map(|before| &draft.iterations[before]);
            if iteration_card(ui, at, iteration, previous, self.iteration == Some(at)) {
                chosen = Some(at);
            }
            ui.add_space(Metrics::UNIT);
        }
        if let Some(at) = chosen {
            self.follows = at + 1 == draft.iterations.len();
            self.iteration = Some(at);
            action = Some(AgentAction::ShowIteration);
        }
        action
    }

    fn compare_ui(&mut self, ui: &mut egui::Ui) {
        let (Some(shown), Some(draft)) = (self.iteration, self.current()) else {
            return;
        };
        let design = self.design();
        if draft.iterations.len() < 2 && design.is_none() {
            return;
        }
        heading(ui, "Compare");
        let mut other = self.compared_with;
        ui.horizontal(|ui| {
            ui.label(format!("Iteration {shown} with"));
            egui::ComboBox::from_id_salt("studio-compare")
                .selected_text(other.map_or_else(|| "nothing".into(), Against::label))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut other, None, "nothing");
                    let iterations = (0..draft.iterations.len())
                        .filter(|&at| at != shown)
                        .map(Against::Iteration);
                    for against in design
                        .map(|_| Against::Design)
                        .into_iter()
                        .chain(iterations)
                    {
                        ui.selectable_value(&mut other, Some(against), against.label());
                    }
                });
        });
        let nothing = serde_json::Value::Null;
        let before = other.and_then(|against| match against {
            Against::Design => Some((design?, &nothing)),
            Against::Iteration(at) => {
                let iteration = draft.iterations.get(at)?;
                Some((&iteration.part, &iteration.result))
            }
        });
        if let Some((part, result)) = before {
            let after = &draft.iterations[shown];
            let changes = differences(part, &after.part);
            comparison_table(
                ui,
                changes
                    .into_iter()
                    .map(|it| (it.what, it.before, it.after))
                    .chain(compared_facts(&outcome(result), &outcome(&after.result))),
            );
        }
        self.compared_with = other;
    }

    pub fn takes_changes(&self) -> bool {
        self.current()
            .is_some_and(|draft| matches!(draft.progress(), Progress::Waiting | Progress::Working))
    }

    pub fn regions(&self) -> Vec<String> {
        self.current()
            .and_then(|draft| draft.iterations.last())
            .map(|last| last.part.regions.keys().cloned().collect())
            .unwrap_or_default()
    }

    pub fn sketch(&self) -> Option<Sketch> {
        self.current()?.iterations.last()?.part.sketch.clone()
    }

    pub fn last_part(&self) -> Option<Part> {
        let draft = self.current().filter(|_| self.takes_changes())?;
        Some(
            draft
                .iterations
                .last()
                .map(|last| last.part.clone())
                .or_else(|| Some(draft.record.start.as_ref()?.part.clone()))
                .unwrap_or_default(),
        )
    }

    pub fn with_sketch(&self, sketch: Sketch) -> Option<Candidate> {
        Some(Candidate {
            base: self.last_iteration(),
            what: "the sketch".into(),
            part: Part {
                sketch: Some(sketch),
                ..self.last_part()?
            },
        })
    }

    pub fn with_feature(&self, what: &str, source: String) -> Option<Candidate> {
        let draft = self.current().filter(|_| self.takes_changes())?;
        let mut part = draft.iterations.get(self.iteration?)?.part.clone();
        let is_named = |part: &Part, name: &str| part.features.iter().any(|it| it.name == name);
        if part.sketch.is_some() && !is_named(&part, SKETCH_PLACE) {
            part.features.push(Feature {
                name: SKETCH_PLACE.into(),
                source: String::new(),
            });
        }
        let name = (1..)
            .map(|number| format!("{what}_{number}"))
            .find(|name| !is_named(&part, name))?;
        part.features.push(Feature {
            name: name.clone(),
            source,
        });
        Some(Candidate {
            base: self.iteration,
            what: name,
            part,
        })
    }

    pub fn with_region(&self, name: &str, faces: String) -> Option<Candidate> {
        let draft = self.current().filter(|_| self.takes_changes())?;
        let mut part = draft.iterations.get(self.iteration?)?.part.clone();
        part.regions.insert(name.to_owned(), faces);
        Some(Candidate {
            base: self.iteration,
            what: format!("region {name}"),
            part,
        })
    }

    pub fn preview(&self, candidate: Candidate) -> Option<Preview> {
        let draft = self.current()?;
        let building = super::service::Task::build(candidate.part.clone());
        Some(Preview::new(
            candidate,
            self.project()?,
            draft.id.clone(),
            draft.record.request.clone(),
            building,
        ))
    }

    pub fn show_last(&mut self) {
        self.edits.clear();
        self.looked = None;
        self.follows = true;
    }

    pub fn project(&self) -> Option<&Path> {
        self.project.as_deref()
    }

    pub fn parameters_ui(&mut self, ui: &mut egui::Ui) -> Option<Candidate> {
        heading(ui, "Parameters");
        let Some(part) = self
            .current()
            .and_then(|draft| Some(draft.iterations.last()?.part.clone()))
        else {
            help(
                ui,
                "Parameters belong to a parametric part in a draft. Ask for a part under Agent first. A STEP file has none.",
            );
            return None;
        };
        if part.parameters.is_empty() {
            help(ui, "This part declares no parameters.");
            return None;
        }
        help(
            ui,
            "You and the agent edit the same draft. Your change becomes its next iteration.",
        );
        ui.add_space(Metrics::UNIT);
        let open = self.takes_changes();
        self.edits.retain(|name, value| {
            part.parameters
                .get(name)
                .is_some_and(|parameter| parameter.value != *value)
        });
        ui.add_enabled_ui(open, |ui| {
            for (name, parameter) in &part.parameters {
                parameter_field(ui, name, parameter, &mut self.edits);
            }
        });
        if !open {
            help(ui, "This draft is closed. Start a new one to change it.");
            return None;
        }
        if self.edits.is_empty() {
            return None;
        }
        let mut edited = part.clone();
        for (name, value) in &self.edits {
            if let Some(parameter) = edited.parameters.get_mut(name) {
                parameter.value = *value;
            }
        }
        heading(ui, "Your change, not applied yet");
        comparison_table(
            ui,
            differences(&part, &edited)
                .into_iter()
                .map(|it| (it.what, it.before, it.after)),
        );
        ui.add_space(Metrics::UNIT);
        let mut candidate = None;
        ui.horizontal(|ui| {
            if button(ui, "Preview", ControlKind::Primary, true) {
                candidate = Some(Candidate {
                    base: self.last_iteration(),
                    what: "parameters".into(),
                    part: edited,
                });
            }
            if button(ui, "Undo my change", ControlKind::Secondary, true) {
                self.edits.clear();
            }
        });
        candidate
    }
}

fn parameter_field(
    ui: &mut egui::Ui,
    name: &str,
    parameter: &Parameter,
    edits: &mut BTreeMap<String, f64>,
) {
    let palette = Palette::for_ui(ui);
    let mut value = edits.get(name).copied().unwrap_or(parameter.value);
    let range = format!("{} to {}", number(parameter.min), number(parameter.max));
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(130., Metrics::CONTROL),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(130.);
                ui.add(egui::Label::new(words(name)).truncate());
            },
        );
        let field = ui.add_sized(
            [84., Metrics::CONTROL],
            egui::DragValue::new(&mut value)
                .range(parameter.min..=parameter.max)
                .speed((parameter.max - parameter.min) / 200.)
                .max_decimals(4)
                .suffix(format!(" {}", parameter.unit)),
        );
        field.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::SpinButton,
                true,
                format!(
                    "{}, {} {}, range {range}",
                    words(name),
                    number(value),
                    parameter.unit
                ),
            )
        });
        if field.changed() {
            edits.insert(name.to_owned(), value);
        }
        ui.label(
            egui::RichText::new(range)
                .size(Metrics::CAPTION)
                .color(palette.secondary),
        );
    });
}

fn name(draft: &Draft) -> String {
    let words: String = draft.record.request.chars().take(32).collect();
    let dots = if draft.record.request.chars().count() > 32 {
        "…"
    } else {
        ""
    };
    format!("{} {words}{dots}", draft.id)
}

fn iteration_card(
    ui: &mut egui::Ui,
    at: usize,
    iteration: &Iteration,
    previous: Option<&Iteration>,
    selected: bool,
) -> bool {
    let palette = Palette::for_ui(ui);
    let outcome = outcome(&iteration.result);
    card(ui, selected, |ui| {
        let (icon, colour, text) = match outcome.verdict {
            Verdict::Met => (Icon::Check, palette.pass, "Requirement met"),
            Verdict::Missed => (Icon::Warning, palette.caution, "Requirement missed"),
            Verdict::Unreliable => (
                Icon::Warning,
                palette.caution,
                "Margin found, but the result is not reliable yet",
            ),
            Verdict::Failed => (Icon::Error, palette.fault, "Failed"),
            Verdict::NotChecked => (Icon::Info, palette.secondary, "Not checked"),
        };
        let response = Control {
            label: &format!("Iteration {at}"),
            state: if selected {
                ControlState::Selected
            } else {
                ControlState::Ready
            },
        }
        .show_kind(ui, palette, ControlKind::Quiet);
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::Button,
                true,
                selected,
                format!("Show iteration {at}. {text}. {}", iteration.reason),
            )
        });
        status(ui, icon, colour, text);
        if let Some(error) = &outcome.error {
            ui.add(egui::Label::new(error).wrap());
        }
        match previous {
            None => fact(ui, "Change", "first shape"),
            Some(previous) => {
                let changes = differences(&previous.part, &iteration.part);
                if changes.is_empty() {
                    fact(ui, "Change", "none");
                }
                for change in changes {
                    fact(
                        ui,
                        "Change",
                        &format!("{}: {} → {}", change.what, change.before, change.after),
                    );
                }
            }
        }
        fact(ui, "Reason", &iteration.reason);
        for (label, value) in &outcome.facts {
            fact(ui, label, value);
        }
        response.clicked()
    })
}

fn compared_facts(before: &Outcome, after: &Outcome) -> Vec<(String, String, String)> {
    let value = |outcome: &Outcome, label: &str| {
        outcome
            .facts
            .iter()
            .find(|(name, _)| *name == label)
            .map_or_else(|| "none".to_owned(), |(_, value)| value.clone())
    };
    let mut labels: Vec<_> = before.facts.iter().map(|(label, _)| *label).collect();
    for (label, _) in &after.facts {
        if !labels.contains(label) {
            labels.push(label);
        }
    }
    labels
        .into_iter()
        .map(|label| (label.to_owned(), value(before, label), value(after, label)))
        .collect()
}

pub fn comparison_table(ui: &mut egui::Ui, rows: impl Iterator<Item = (String, String, String)>) {
    let palette = Palette::for_ui(ui);
    let gap = 12.;
    egui::Grid::new(ui.next_auto_id())
        .num_columns(3)
        .striped(true)
        .spacing([gap, 6.])
        .max_col_width((ui.available_width() - 2. * gap) / 3.)
        .show(ui, |ui| {
            for title in ["", "Before", "After"] {
                emphasis_label(ui, title, Metrics::BODY);
            }
            ui.end_row();
            for (what, before, after) in rows {
                ui.label(egui::RichText::new(what).color(palette.secondary));
                let changed = before != after;
                ui.monospace(before);
                let after = egui::RichText::new(after).monospace();
                ui.label(if changed { after.strong() } else { after });
                ui.end_row();
            }
        });
}
