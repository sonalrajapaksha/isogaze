use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use isogaze_pipeline::draft::{Iteration, Parameter, Part, record};
use isogaze_pipeline::sketch::Sketch;

use crate::design::{Control, ControlKind, ControlState, Icon, Metrics, Palette, emphasis_label};

use super::drafts::{self, Draft, Outcome, Progress, Verdict, differences, outcome};
use super::model::number;
use super::panels::{button, card, fact, heading, help, status};

const LOOK_AGAIN: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct AgentState {
    project: Option<PathBuf>,
    request: String,
    drafts: Vec<Draft>,
    draft: Option<String>,
    pub iteration: Option<usize>,
    pub compared_with: Option<usize>,
    follows: bool,
    looked: Option<Instant>,
    error: Option<String>,
    edits: BTreeMap<String, f64>,
    reason: String,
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
                    if button(ui, "Review and decide", ControlKind::Primary, true) {
                        action = Some(AgentAction::ReviewProposal);
                    }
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
        if draft.iterations.len() < 2 {
            return;
        }
        heading(ui, "Compare");
        let mut other = self.compared_with;
        ui.horizontal(|ui| {
            ui.label(format!("Iteration {shown} with"));
            egui::ComboBox::from_id_salt("studio-compare")
                .selected_text(
                    other.map_or_else(|| "nothing".into(), |at| format!("iteration {at}")),
                )
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut other, None, "nothing");
                    for at in (0..draft.iterations.len()).filter(|&at| at != shown) {
                        ui.selectable_value(&mut other, Some(at), format!("iteration {at}"));
                    }
                });
        });
        if let Some(before) = other.and_then(|at| draft.iterations.get(at)) {
            let after = &draft.iterations[shown];
            let changes = differences(&before.part, &after.part);
            comparison_table(
                ui,
                changes
                    .into_iter()
                    .map(|it| (it.what, it.before, it.after))
                    .chain(compared_facts(
                        &outcome(&before.result),
                        &outcome(&after.result),
                    )),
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
            .map(|last| last.part.regions.clone())
            .unwrap_or_default()
    }

    pub fn sketch(&self) -> Option<Sketch> {
        self.current()?.iterations.last()?.part.sketch.clone()
    }

    pub fn add_sketch(&mut self, sketch: Sketch, reason: &str) -> Result<usize, String> {
        let draft = self
            .current()
            .filter(|_| self.takes_changes())
            .ok_or("This draft is closed.")?;
        let part = Part {
            sketch: Some(sketch),
            ..draft
                .iterations
                .last()
                .map_or_else(Part::default, |last| last.part.clone())
        };
        let added = add_iteration(&draft.directory, part, reason)?;
        self.looked = None;
        self.follows = true;
        Ok(added)
    }

    pub fn parameters_ui(&mut self, ui: &mut egui::Ui) {
        let palette = Palette::for_ui(ui);
        heading(ui, "Parameters");
        let Some((directory, part)) = self.current().and_then(|draft| {
            Some((
                draft.directory.clone(),
                draft.iterations.last()?.part.clone(),
            ))
        }) else {
            help(
                ui,
                "Parameters belong to a parametric part in a draft. Ask for a part under Agent first. A STEP file has none.",
            );
            return;
        };
        if part.parameters.is_empty() {
            help(ui, "This part declares no parameters.");
            return;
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
            return;
        }
        if self.edits.is_empty() {
            return;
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
        let reason = ui.add(
            egui::TextEdit::singleline(&mut self.reason)
                .desired_width(f32::INFINITY)
                .hint_text("Why do you change it?"),
        );
        reason.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Reason for the change")
        });
        let mut failed = None;
        ui.horizontal(|ui| {
            if button(
                ui,
                "Add to draft",
                ControlKind::Primary,
                !self.reason.trim().is_empty(),
            ) {
                match add_iteration(&directory, edited, &self.reason) {
                    Ok(_) => {
                        self.edits.clear();
                        self.reason.clear();
                        self.looked = None;
                        self.follows = true;
                    }
                    Err(error) => failed = Some(error),
                }
            }
            if button(ui, "Undo my change", ControlKind::Secondary, true) {
                self.edits.clear();
            }
        });
        if let Some(error) = failed {
            status(ui, Icon::Error, palette.fault, &error);
            self.error = Some(error);
        }
    }
}

pub fn add_iteration(directory: &Path, part: Part, reason: &str) -> Result<usize, String> {
    record(
        directory,
        Iteration {
            part,
            reason: format!("Engineer: {}", reason.trim()),
            result: serde_json::json!({}),
            solve_ms: 0,
        },
        usize::MAX,
        u64::MAX,
    )
    .map_err(|error| format!("The change was not saved: {error}"))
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
                ui.add(egui::Label::new(name).truncate());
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
                    "{name}, {} {}, range {range}",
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

fn comparison_table(ui: &mut egui::Ui, rows: impl Iterator<Item = (String, String, String)>) {
    let palette = Palette::for_ui(ui);
    egui::Grid::new(ui.next_auto_id())
        .num_columns(3)
        .striped(true)
        .spacing([12., 6.])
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
