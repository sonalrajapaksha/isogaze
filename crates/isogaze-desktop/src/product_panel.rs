use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread,
};

use eframe::egui;
use isogaze_pipeline::{
    ClaimState, ContactModel, Limit, ProductContent, ProductEntry, ProductError, ProductStore,
};

use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Metrics, Palette, ReviewCell,
    emphasis_label, field_label, review_table,
};
use crate::review_text::{Tone, clean, number};

#[derive(Debug, Default)]
struct Loaded {
    entries: Vec<ProductEntry>,
    claims: Vec<(String, ClaimState)>,
}

#[derive(Debug)]
struct Answer {
    project: PathBuf,
    loaded: Result<Loaded, String>,
    decision: Option<Result<String, String>>,
}

#[derive(Debug, Clone)]
enum Decision {
    Confirm,
    Withdraw(String),
}

#[derive(Debug, Default)]
pub struct ProductPanelState {
    project: Option<PathBuf>,
    loaded: Option<Result<Loaded, String>>,
    waiting: Option<Receiver<Answer>>,
    message: Option<(String, bool)>,
    selected: usize,
    engineer: String,
    reason: String,
    reviewed: Option<String>,
    wanted: Option<String>,
}

impl ProductPanelState {
    pub fn show(&mut self, project: PathBuf, entry: String) {
        self.set_project(project);
        self.wanted = Some(entry);
    }

    pub fn set_project(&mut self, project: PathBuf) {
        if self.project.as_ref() != Some(&project) {
            self.message = None;
            self.selected = 0;
        }
        self.project = Some(project);
        self.start(None);
    }

    fn start(&mut self, decision: Option<(ProductEntry, String, Decision)>) {
        let Some(project) = self.project.clone() else {
            return;
        };
        self.reviewed = None;
        let (sender, receiver) = channel();
        self.waiting = Some(receiver);
        thread::spawn(move || {
            let store = ProductStore::new(&project);
            let decision = decision.map(|(entry, engineer, decision)| {
                decide(&store, &entry, &engineer, decision).map_err(|error| error.to_string())
            });
            let loaded = load(&store).map_err(|error| error.to_string());
            let _ = sender.send(Answer {
                project,
                loaded,
                decision,
            });
        });
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let Some(waiting) = &self.waiting else {
            return;
        };
        match waiting.try_recv() {
            Ok(answer) => {
                self.waiting = None;
                if self.project.as_ref() != Some(&answer.project) {
                    return;
                }
                self.loaded = Some(answer.loaded);
                if let Some(Ok(loaded)) = &self.loaded
                    && let Some(wanted) = self.wanted.take()
                    && let Some(at) = loaded.entries.iter().position(|entry| entry.id == wanted)
                {
                    self.selected = at;
                }
                if let Some(decision) = answer.decision {
                    self.message = Some(match decision {
                        Ok(done) => (done, false),
                        Err(error) => (error, true),
                    });
                }
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            Err(TryRecvError::Disconnected) => {
                self.waiting = None;
                self.loaded = Some(Err("Reading the project stopped".into()));
            }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        self.receive(ctx);
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            emphasis_label(ui, "Requirements", Metrics::HEADING);
            if self.project.is_some() {
                refresh = control(
                    ui,
                    "Refresh",
                    self.waiting.is_none(),
                    ControlKind::Secondary,
                );
            }
        });
        if refresh {
            self.start(None);
        }
        if self.project.is_none() {
            ui.weak("Open a project to see its requirements, assumptions and claims.");
            return;
        }
        if let Some((message, is_error)) = &self.message {
            let tone = if *is_error { Tone::Bad } else { Tone::Good };
            ui.colored_label(tone.color_for(ui), clean(message));
        }
        if self.waiting.is_some() {
            crate::design::checking_notice(ui, "Reading the requirements and checking the claims.");
        }
        let mut decided = None;
        egui::ScrollArea::vertical()
            .id_salt("product_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let loaded = match &self.loaded {
                    Some(Ok(loaded)) if !loaded.entries.is_empty() => loaded,
                    Some(Ok(_)) => {
                        ui.weak("This project has no requirement yet. An agent or `isogaze product propose` can add one.");
                        return;
                    }
                    Some(Err(error)) => {
                        ui.colored_label(Tone::Bad.color_for(ui), clean(error));
                        return;
                    }
                    None => return,
                };
                let states: Vec<_> = loaded
                    .entries
                    .iter()
                    .map(|entry| state(entry, &loaded.claims))
                    .collect();
                let names: Vec<_> = loaded
                    .entries
                    .iter()
                    .zip(&states)
                    .map(|(entry, (state, _))| format!("{}, {}, {state}", entry.id, headline(entry)))
                    .collect();
                let rows: Vec<_> = loaded
                    .entries
                    .iter()
                    .zip(&states)
                    .map(|(entry, (state, tone))| {
                        [
                            ReviewCell::text(&entry.id).emphasis(),
                            ReviewCell::text(headline(entry)),
                            ReviewCell::text(*state).color(tone.color_for(ui)),
                        ]
                    })
                    .collect();
                let columns = [("Entry", 1.0), ("Statement", 2.4), ("State", 1.0)].map(
                    |(label, fraction)| Column {
                        label,
                        fraction,
                        kind: CellKind::Text,
                    },
                );
                if let Some(selected) =
                    review_table(ui, &columns, &rows, Some(&names), Some(self.selected))
                {
                    self.selected = selected;
                    self.reviewed = None;
                }
                let Some(entry) = loaded.entries.get(self.selected) else {
                    return;
                };
                ui.separator();
                draw_entry(ui, entry, &loaded.claims);
                if entry.withdrawn.is_none() {
                    ui.separator();
                    let form = Form {
                        engineer: &mut self.engineer,
                        reason: &mut self.reason,
                        reviewed: &mut self.reviewed,
                        ready: self.waiting.is_none(),
                    };
                    decided = form
                        .ui(ui, entry)
                        .map(|decision| (entry.clone(), self.engineer.trim().to_owned(), decision));
                }
            });
        if decided.is_some() {
            self.start(decided);
        }
    }
}

fn load(store: &ProductStore) -> Result<Loaded, ProductError> {
    Ok(Loaded {
        entries: store.read()?.entries,
        claims: store.claim_states()?,
    })
}

fn decide(
    store: &ProductStore,
    entry: &ProductEntry,
    engineer: &str,
    decision: Decision,
) -> Result<String, ProductError> {
    let update = match decision {
        Decision::Confirm => store.confirm(entry, engineer)?,
        Decision::Withdraw(reason) => store.withdraw(entry, engineer, &reason)?,
    };
    Ok(format!("{} is {}.", update.entry.id, update.entry.state()))
}

fn control(ui: &mut egui::Ui, label: &str, ready: bool, kind: ControlKind) -> bool {
    let button = Control {
        label,
        state: if ready {
            ControlState::Ready
        } else {
            ControlState::Disabled
        },
    }
    .show_kind(ui, Palette::for_ui(ui), kind);
    ready && button.clicked()
}

fn state(entry: &ProductEntry, claims: &[(String, ClaimState)]) -> (&'static str, Tone) {
    let out_of_date = claims
        .iter()
        .any(|(id, state)| *id == entry.id && *state != ClaimState::Current);
    match entry.state() {
        "withdrawn" => ("Withdrawn", Tone::Neutral),
        _ if out_of_date => ("Out of date", Tone::Caution),
        "confirmed" => ("Confirmed", Tone::Good),
        _ => ("Proposed", Tone::Info),
    }
}

fn headline(entry: &ProductEntry) -> String {
    match &entry.content {
        ProductContent::Requirement(wanted) => {
            let (words, limit) = match wanted.limit {
                Limit::AtMost(limit) => ("at most", limit),
                Limit::AtLeast(limit) => ("at least", limit),
            };
            format!(
                "{} {words} {} {}",
                clean(&wanted.quantity),
                number(limit),
                clean(&wanted.unit)
            )
        }
        ProductContent::Assumption(assumption) => clean(&assumption.statement),
        ProductContent::Claim(claim) => format!(
            "{} is met with a margin of {:.1}%",
            claim.requirement,
            100. * claim.evidence.margin
        ),
        ProductContent::Contact(contact) => format!(
            "{} between {} and {}",
            match contact.model {
                ContactModel::Bonded => "Bonded",
                ContactModel::Contact => "Contact",
            },
            clean(&contact.first_name),
            clean(&contact.second_name)
        ),
        ProductContent::Regions(change) => format!(
            "Faces for {}",
            clean(
                &change
                    .regions
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        ),
    }
}

fn draw_entry(ui: &mut egui::Ui, entry: &ProductEntry, claims: &[(String, ClaimState)]) {
    emphasis_label(ui, &entry.id, Metrics::SECTION);
    ui.label(headline(entry));
    let facts = match &entry.content {
        ProductContent::Requirement(wanted) => vec![
            ("Load case", wanted.load_case.clone()),
            ("Safety factor", number(wanted.safety_factor)),
            ("Source", wanted.source.clone()),
        ],
        ProductContent::Assumption(assumption) => vec![
            ("Reason", assumption.reason.clone()),
            ("Effect", assumption.effect.clone()),
        ],
        ProductContent::Claim(claim) => vec![
            ("Value", number(claim.evidence.value)),
            ("Capability", claim.evidence.used.capability.clone()),
            ("Level", claim.evidence.level.to_string()),
            ("Engine", claim.evidence.used.engine.to_string()),
        ],
        ProductContent::Contact(contact) => vec![
            ("Area", format!("{} m²", number(contact.area_m2))),
            ("Distance", format!("{} m", number(contact.distance_m))),
        ],
        ProductContent::Regions(change) => std::iter::once(("Reason", change.reason.clone()))
            .chain(change.regions.iter().map(|(name, faces)| {
                let faces: Vec<_> = faces.iter().map(ToString::to_string).collect();
                ("Region", format!("{name}: {}", faces.join(", ")))
            }))
            .collect(),
    };
    for (name, text) in facts {
        fact(ui, name, &text);
    }
    fact(ui, "Proposed by", &entry.proposed_by);
    if let Some(confirmed) = &entry.confirmed {
        let text = format!("{}, {}", confirmed.engineer, confirmed.at);
        fact(ui, "Confirmed by", &text);
    }
    if let Some(withdrawn) = &entry.withdrawn {
        let reason = withdrawn.reason.as_deref().unwrap_or("no reason");
        let text = format!("{}, {}: {reason}", withdrawn.engineer, withdrawn.at);
        fact(ui, "Withdrawn by", &text);
    }
    for (_, state) in claims.iter().filter(|(id, _)| *id == entry.id) {
        if let ClaimState::OutOfDate(reasons) = state {
            for reason in reasons {
                ui.colored_label(Tone::Caution.color_for(ui), clean(reason));
            }
        }
    }
}

fn fact(ui: &mut egui::Ui, name: &str, text: &str) {
    ui.horizontal_wrapped(|ui| {
        field_label(ui, name, egui::vec2(100.0, Metrics::CONTROL));
        ui.label(clean(text));
    });
}

struct Form<'a> {
    engineer: &'a mut String,
    reason: &'a mut String,
    reviewed: &'a mut Option<String>,
    ready: bool,
}

impl Form<'_> {
    fn ui(self, ui: &mut egui::Ui, entry: &ProductEntry) -> Option<Decision> {
        emphasis_label(ui, "Engineer decision", Metrics::SECTION);
        for (name, text) in [
            ("Engineer", &mut *self.engineer),
            ("Reason", &mut *self.reason),
        ] {
            ui.horizontal_wrapped(|ui| {
                let label = field_label(ui, name, egui::vec2(100.0, Metrics::CONTROL));
                ui.add_enabled(
                    self.ready,
                    egui::TextEdit::singleline(text).desired_width(200.0),
                )
                .labelled_by(label.id);
            });
        }
        let named = self.ready && !self.engineer.trim().is_empty();
        let mut decision = None;
        if entry.confirmed.is_none() {
            let digest = entry.digest();
            let mut checked = self.reviewed.as_ref() == Some(&digest);
            if ui
                .add_enabled(
                    self.ready,
                    egui::Checkbox::new(&mut checked, "I have reviewed this entry"),
                )
                .changed()
            {
                *self.reviewed = checked.then_some(digest);
            }
            if control(ui, "Confirm entry", named && checked, ControlKind::Primary) {
                decision = Some(Decision::Confirm);
            }
        }
        let reason = self.reason.trim();
        if control(
            ui,
            "Withdraw entry",
            named && !reason.is_empty(),
            ControlKind::Secondary,
        ) {
            decision = Some(Decision::Withdraw(reason.to_owned()));
        }
        decision
    }
}
