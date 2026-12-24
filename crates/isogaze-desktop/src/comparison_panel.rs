use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use eframe::egui;

use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Metrics, Palette, ReviewCell,
    emphasis_label, review_table,
};
use isogaze_pipeline::ResultCurrency;
use isogaze_verify::{Verdict, VerificationReport};

use crate::project_review::ReviewedProject;
use crate::review_text::{
    Status, Tone, clean, compact_number, currency_notice, difference, evidence_identity, number,
    parameter_identity, readable_name, short_verdict, verdict_status, with_unit,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComparisonSlot {
    Baseline,
    Candidate,
}

impl ComparisonSlot {
    pub fn label(self) -> &'static str {
        match self {
            Self::Baseline => "Iteration A (Baseline)",
            Self::Candidate => "Iteration B (Candidate)",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ComparisonPanelAction {
    None,
    UseCurrentProject(ComparisonSlot),
    LoadProjectFile(ComparisonSlot, PathBuf),
    Swap,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InputValue {
    Number(f64),
    Text(String),
}

impl InputValue {
    fn shown(&self, unit: &str) -> String {
        match self {
            Self::Number(value) => with_unit(&number(*value), unit),
            Self::Text(text) => with_unit(&clean(text), unit),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputParam {
    pub key: String,
    pub label: String,
    pub value: InputValue,
    pub unit: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResultMetric {
    pub definition_id: String,
    pub definition_version: u32,
    pub method: String,
    pub quantity: String,
    pub unit: String,
    pub value: Option<f64>,
    pub verdict: Verdict,
}

#[derive(Debug, Clone)]
pub struct IterationSnapshot {
    pub project_path: PathBuf,
    pub inputs: Result<Vec<InputParam>, String>,
    pub report: Result<VerificationReport, String>,
    pub currency: ResultCurrency,
}

impl IterationSnapshot {
    pub fn unreadable(project_path: PathBuf, error: String) -> Self {
        Self {
            project_path,
            inputs: Err(error.clone()),
            report: Err(error.clone()),
            currency: ResultCurrency::Unknown(error),
        }
    }

    pub fn metrics(&self) -> Vec<ResultMetric> {
        let Ok(report) = &self.report else {
            return Vec::new();
        };
        let mut metrics = Vec::new();
        for check in &report.checks {
            let metric = |quantity: &str, unit: &str, value| ResultMetric {
                definition_id: check.id.clone(),
                definition_version: check.version,
                method: check.method.clone(),
                quantity: quantity.into(),
                unit: unit.into(),
                value,
                verdict: check.outcome.verdict,
            };
            if check.outcome.evidence.is_empty() {
                metrics.push(metric("verdict", "", None));
            }
            for item in &check.outcome.evidence {
                let unit = if item.unit == "1" { "" } else { &item.unit };
                metrics.push(metric(&item.quantity, unit, item.value));
            }
        }
        metrics
    }
}

impl From<ReviewedProject> for IterationSnapshot {
    fn from(project: ReviewedProject) -> Self {
        Self {
            project_path: project.path,
            inputs: project.inputs,
            report: project.report,
            currency: project.inspection.currency,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputDiffStatus {
    Changed,
    Unchanged,
    Added,
    Removed,
    UnitMismatch,
    AmbiguousDuplicate,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InputDiffRow {
    pub label: String,
    display_label: String,
    pub old: Option<String>,
    pub new: Option<String>,
    pub delta: Option<String>,
    pub status: InputDiffStatus,
}

pub fn compare_inputs(a: &[InputParam], b: &[InputParam], only_changed: bool) -> Vec<InputDiffRow> {
    let mut order: Vec<&str> = Vec::new();
    let mut found: BTreeMap<&str, [Vec<&InputParam>; 2]> = BTreeMap::new();
    for (side, inputs) in [a, b].into_iter().enumerate() {
        for input in inputs {
            let entry = found.entry(&input.key).or_insert_with(|| {
                order.push(&input.key);
                Default::default()
            });
            entry[side].push(input);
        }
    }
    order
        .into_iter()
        .map(|key| input_row(&found[key][0], &found[key][1]))
        .filter(|row| !only_changed || row.status != InputDiffStatus::Unchanged)
        .collect()
}

fn input_row(old: &[&InputParam], new: &[&InputParam]) -> InputDiffRow {
    let shown = |inputs: &[&InputParam]| {
        let values: Vec<_> = inputs
            .iter()
            .map(|input| input.value.shown(&input.unit))
            .collect();
        (!values.is_empty()).then(|| values.join(" and "))
    };
    let mut delta = None;
    let status = match (old, new) {
        ([], [_]) => InputDiffStatus::Added,
        ([_], []) => InputDiffStatus::Removed,
        ([old], [new]) if old.unit != new.unit => InputDiffStatus::UnitMismatch,
        ([old], [new]) if old.value == new.value => InputDiffStatus::Unchanged,
        ([old], [new]) => {
            if let (InputValue::Number(old), InputValue::Number(value)) = (&old.value, &new.value) {
                delta = Some(with_unit(&difference(value - old), &new.unit));
            }
            InputDiffStatus::Changed
        }
        _ => InputDiffStatus::AmbiguousDuplicate,
    };
    let input = new.first().or(old.first());
    let label = input.map(|input| clean(&input.label)).unwrap_or_default();
    let display_label = input
        .and_then(|input| {
            let (document, key) = input.key.split_once('.')?;
            (input.label == format!("{document} {key}"))
                .then(|| parameter_identity(document, key, Some(&input.unit)))
        })
        .unwrap_or_else(|| label.clone());
    InputDiffRow {
        label,
        display_label,
        old: shown(old),
        new: shown(new),
        delta,
        status,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultCompareStatus {
    Same,
    Different,
    VerdictChanged,
    MissingA,
    MissingB,
    NotCurrent,
    NoValue,
    UnitMismatch,
    DefinitionMismatch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResultDiffRow {
    pub definition_id: String,
    pub quantity: String,
    pub old: Option<ResultMetric>,
    pub new: Option<ResultMetric>,
    pub delta: Option<f64>,
    pub status: ResultCompareStatus,
}

pub fn compare_results(a: &IterationSnapshot, b: &IterationSnapshot) -> Vec<ResultDiffRow> {
    let mut order: Vec<(String, String, usize)> = Vec::new();
    let mut found: BTreeMap<(String, String, usize), [Option<ResultMetric>; 2]> = BTreeMap::new();
    for (side, metrics) in [a.metrics(), b.metrics()].into_iter().enumerate() {
        let mut seen: BTreeMap<(String, String), usize> = BTreeMap::new();
        for metric in metrics {
            let name = (metric.definition_id.clone(), metric.quantity.clone());
            let occurrence = seen.entry(name.clone()).or_default();
            let key = (name.0, name.1, *occurrence);
            *occurrence += 1;
            found.entry(key.clone()).or_insert_with(|| {
                order.push(key);
                [None, None]
            })[side] = Some(metric);
        }
    }
    let both_current = a.currency.is_current() && b.currency.is_current();
    order
        .into_iter()
        .map(|key| {
            let [old, new] = found.remove(&key).unwrap_or_default();
            let (status, delta) = compare_metrics(old.as_ref(), new.as_ref(), both_current);
            ResultDiffRow {
                definition_id: key.0,
                quantity: key.1,
                old,
                new,
                delta,
                status,
            }
        })
        .collect()
}

fn compare_metrics(
    old: Option<&ResultMetric>,
    new: Option<&ResultMetric>,
    both_current: bool,
) -> (ResultCompareStatus, Option<f64>) {
    let (Some(old), Some(new)) = (old, new) else {
        let status = if old.is_none() {
            ResultCompareStatus::MissingA
        } else {
            ResultCompareStatus::MissingB
        };
        return (status, None);
    };
    if old.unit != new.unit {
        return (ResultCompareStatus::UnitMismatch, None);
    }
    if old.definition_version != new.definition_version || old.method != new.method {
        return (ResultCompareStatus::DefinitionMismatch, None);
    }
    if !both_current {
        return (ResultCompareStatus::NotCurrent, None);
    }
    let delta = old.value.zip(new.value).map(|(old, new)| new - old);
    let status = if old.verdict != new.verdict {
        ResultCompareStatus::VerdictChanged
    } else {
        match delta {
            None => ResultCompareStatus::NoValue,
            Some(0.0) => ResultCompareStatus::Same,
            Some(_) => ResultCompareStatus::Different,
        }
    };
    (status, delta)
}

#[derive(Debug, Clone, Default)]
pub struct SlotState {
    pub path_input: String,
    pub pending_job: Option<u64>,
    pub snapshot: Option<IterationSnapshot>,
    pub rechecking: bool,
}

#[derive(Debug, Clone)]
pub struct ComparisonPanelState {
    pub baseline: SlotState,
    pub candidate: SlotState,
    pub only_changed_inputs: bool,
}

impl Default for ComparisonPanelState {
    fn default() -> Self {
        Self {
            baseline: SlotState::default(),
            candidate: SlotState::default(),
            only_changed_inputs: true,
        }
    }
}

impl ComparisonPanelState {
    pub fn slot_mut(&mut self, slot: ComparisonSlot) -> &mut SlotState {
        match slot {
            ComparisonSlot::Baseline => &mut self.baseline,
            ComparisonSlot::Candidate => &mut self.candidate,
        }
    }

    pub fn set_loading(&mut self, slot: ComparisonSlot, path: &Path, job_id: u64) {
        *self.slot_mut(slot) = SlotState {
            path_input: path.display().to_string(),
            pending_job: Some(job_id),
            snapshot: None,
            rechecking: false,
        };
    }

    pub fn set_snapshot(&mut self, slot: ComparisonSlot, snapshot: IterationSnapshot) {
        *self.slot_mut(slot) = SlotState {
            path_input: snapshot.project_path.display().to_string(),
            pending_job: None,
            snapshot: Some(snapshot),
            rechecking: false,
        };
    }

    pub fn apply_loaded(&mut self, job_id: u64, snapshot: IterationSnapshot) {
        for slot in [ComparisonSlot::Baseline, ComparisonSlot::Candidate] {
            if self.slot_mut(slot).pending_job == Some(job_id) {
                self.set_snapshot(slot, snapshot);
                return;
            }
        }
    }

    pub fn fail_loading(&mut self, job_id: u64, error: &str) -> bool {
        for slot in [ComparisonSlot::Baseline, ComparisonSlot::Candidate] {
            let state = self.slot_mut(slot);
            if state.pending_job == Some(job_id) {
                let path = PathBuf::from(&state.path_input);
                self.set_snapshot(slot, IterationSnapshot::unreadable(path, error.to_owned()));
                return true;
            }
        }
        false
    }

    pub fn slots_showing(&self, path: &Path) -> Vec<ComparisonSlot> {
        [
            (ComparisonSlot::Baseline, &self.baseline),
            (ComparisonSlot::Candidate, &self.candidate),
        ]
        .into_iter()
        .filter(|(_, slot)| match &slot.snapshot {
            Some(snapshot) => snapshot.project_path == path,
            None => slot.pending_job.is_some() && Path::new(&slot.path_input) == path,
        })
        .map(|(slot, _)| slot)
        .collect()
    }

    pub fn swap(&mut self) {
        std::mem::swap(&mut self.baseline, &mut self.candidate);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> ComparisonPanelAction {
        let mut action = ComparisonPanelAction::None;

        emphasis_label(ui, "Iteration Comparison", Metrics::HEADING);
        ui.horizontal_wrapped(|ui| {
            for (text, name, chosen) in [
                (
                    "Swap A <-> B",
                    "Swap baseline and candidate iterations",
                    ComparisonPanelAction::Swap,
                ),
                (
                    "Set A = Current",
                    "Set iteration A to current project",
                    ComparisonPanelAction::UseCurrentProject(ComparisonSlot::Baseline),
                ),
                (
                    "Set B = Current",
                    "Set iteration B to current project",
                    ComparisonPanelAction::UseCurrentProject(ComparisonSlot::Candidate),
                ),
            ] {
                let button = Control {
                    label: text,
                    state: ControlState::Ready,
                }
                .show_kind(ui, Palette::for_ui(ui), ControlKind::Quiet);
                ctx.accesskit_node_builder(button.id, |node| node.set_label(name));
                if button.clicked() {
                    action = chosen;
                }
            }
        });
        for (slot, letter) in [
            (ComparisonSlot::Baseline, "A"),
            (ComparisonSlot::Candidate, "B"),
        ] {
            if let Some(path) = draw_path_row(ui, ctx, letter, self.slot_mut(slot)) {
                action = ComparisonPanelAction::LoadProjectFile(slot, path);
            }
        }

        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("comparison_panel_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| self.draw_comparison(ui, ctx));

        action
    }

    fn draw_comparison(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let names = shown_paths(
            self.baseline.snapshot.as_ref().map(|a| &*a.project_path),
            self.candidate.snapshot.as_ref().map(|b| &*b.project_path),
        );
        if ui.available_width() >= 680.0 {
            ui.columns(2, |columns| {
                draw_slot_summary(
                    &mut columns[0],
                    ComparisonSlot::Baseline,
                    &self.baseline,
                    &names[0],
                );
                draw_slot_summary(
                    &mut columns[1],
                    ComparisonSlot::Candidate,
                    &self.candidate,
                    &names[1],
                );
            });
        } else {
            draw_slot_summary(ui, ComparisonSlot::Baseline, &self.baseline, &names[0]);
            draw_slot_summary(ui, ComparisonSlot::Candidate, &self.candidate, &names[1]);
        }

        ui.separator();
        let (Some(a), Some(b)) = (&self.baseline.snapshot, &self.candidate.snapshot) else {
            ui.weak(
                "Load both Iteration A and Iteration B to compare inputs, results, and verdicts.",
            );
            return;
        };

        let only_changed = ui.checkbox(&mut self.only_changed_inputs, "Show changed inputs only");
        ctx.accesskit_node_builder(only_changed.id, |node| {
            node.set_label("Show changed inputs only");
        });
        ui.strong(if self.only_changed_inputs {
            "Changed Inputs"
        } else {
            "All Inputs"
        });
        match (&a.inputs, &b.inputs) {
            (Ok(old), Ok(new)) => {
                let rows = compare_inputs(old, new, self.only_changed_inputs);
                if rows.is_empty() {
                    ui.weak(format!("No changes in {} inputs.", new.len()));
                }
                draw_input_table(ui, &rows);
            }
            (old, new) => {
                for (letter, inputs) in [("A", old), ("B", new)] {
                    if let Err(error) = inputs {
                        ui.colored_label(
                            Tone::Bad.color_for(ui),
                            format!("[{letter} INPUTS NOT READ] {}", clean(error)),
                        );
                    }
                }
                ui.colored_label(Tone::Caution.color_for(ui), "The inputs were not compared.");
            }
        }

        ui.separator();
        ui.strong("Results & Verdicts Side by Side");
        let rows = compare_results(a, b);
        if rows.is_empty() {
            ui.weak("No verification results available to compare.");
        }
        draw_result_table(ui, &rows, a, b);
    }
}

fn draw_path_row(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    letter: &str,
    slot: &mut SlotState,
) -> Option<PathBuf> {
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        let label = ui.label(format!("{letter}:"));
        let edit = ui
            .add(
                egui::TextEdit::singleline(&mut slot.path_input)
                    .desired_width(260.0)
                    .align(egui::Align2::RIGHT_CENTER)
                    .hint_text("path of a project.json"),
            )
            .labelled_by(label.id);
        ctx.accesskit_node_builder(edit.id, |node| {
            node.set_label(format!("Iteration {letter} project path"));
        });
        if !edit.has_focus() && !slot.path_input.is_empty() {
            let clip = edit.rect.shrink(2.0);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let painter = ui.painter_at(clip);
            let palette = Palette::for_ui(ui);
            let galley = painter.layout_no_wrap(clean(&slot.path_input), font.clone(), palette.ink);
            if galley.size().x > clip.width() - 8.0 {
                painter.rect_filled(clip, 0, palette.field);
                painter.galley(
                    egui::pos2(
                        clip.right() - 4.0 - galley.size().x,
                        clip.center().y - galley.size().y * 0.5,
                    ),
                    galley,
                    palette.ink,
                );
            }
        }
        let label = format!("Load {letter}");
        let load = Control {
            label: &label,
            state: ControlState::Ready,
        }
        .show_kind(ui, Palette::for_ui(ui), ControlKind::Secondary);
        ctx.accesskit_node_builder(load.id, |node| {
            node.set_label(format!("Load iteration {letter} project"));
        });
        let path = slot.path_input.trim();
        if load.clicked() && !path.is_empty() {
            chosen = Some(PathBuf::from(path));
        }
    });
    chosen
}

pub fn shown_paths(a: Option<&Path>, b: Option<&Path>) -> [String; 2] {
    let shared = match (a, b) {
        (Some(a), Some(b)) if a != b => a
            .components()
            .zip(b.components())
            .take_while(|(a, b)| a == b)
            .count(),
        _ => 0,
    };
    [a, b].map(|path| {
        let Some(path) = path else {
            return String::new();
        };
        let parts: Vec<_> = path.components().collect();
        let start = shared.min(parts.len().saturating_sub(1));
        if parts[..start]
            .iter()
            .all(|part| matches!(part, Component::RootDir | Component::Prefix(_)))
        {
            return clean(&path.display().to_string());
        }
        let shown: PathBuf = std::iter::once(Component::Normal("…".as_ref()))
            .chain(parts[start..].iter().copied())
            .collect();
        clean(&shown.display().to_string())
    })
}

fn draw_slot_summary(ui: &mut egui::Ui, slot: ComparisonSlot, state: &SlotState, path: &str) {
    ui.strong(slot.label());
    if state.pending_job.is_some() {
        let text = if state.rechecking {
            "The project changed. Checking this iteration again."
        } else {
            "Reading iteration."
        };
        crate::design::checking_notice(ui, text);
        return;
    }
    let Some(snapshot) = &state.snapshot else {
        ui.weak("[MISSING] Not loaded");
        return;
    };
    ui.label(path);
    match &snapshot.report {
        Ok(report) => {
            let notice = currency_notice(&snapshot.currency);
            let verdict = verdict_status(report.verdict, &snapshot.currency);
            let title = match &snapshot.currency {
                ResultCurrency::Current => short_verdict(report.verdict, &snapshot.currency),
                ResultCurrency::OutOfDate(_) => "OUT OF DATE".into(),
                ResultCurrency::Unknown(_) => "NOT CONFIRMED".into(),
                ResultCurrency::NoPipeline => "NOT CHECKED".into(),
            };
            egui::Frame::new()
                .fill(Palette::for_ui(ui).chassis)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let status = ui.label(
                        egui::RichText::new(title)
                            .monospace()
                            .size(Metrics::SECTION)
                            .color(verdict.tone.color_for(ui)),
                    );
                    ui.ctx().accesskit_node_builder(status.id, |node| {
                        node.set_label(format!("Verdict: {}", verdict.text))
                    });
                    crate::capability_panel::draw_standing(
                        ui,
                        &isogaze_pipeline::ResultStanding::of_report(report),
                    );
                    if let Some(notice) = notice {
                        let line = notice
                            .text
                            .split_once("] ")
                            .map_or(notice.text.as_str(), |(_, text)| text);
                        ui.add(egui::Label::new(line).halign(egui::Align::Min).wrap());
                    }
                });
        }
        Err(error) => {
            ui.colored_label(
                Tone::Bad.color_for(ui),
                format!("Report unavailable · {}", clean(error)),
            );
        }
    }
}

fn input_status(status: InputDiffStatus) -> Status {
    match status {
        InputDiffStatus::Changed => Status::new("[CHANGED]", Tone::Info),
        InputDiffStatus::Unchanged => Status::new("[SAME]", Tone::Neutral),
        InputDiffStatus::Added => Status::new("[ADDED]", Tone::Info),
        InputDiffStatus::Removed => Status::new("[REMOVED]", Tone::Caution),
        InputDiffStatus::UnitMismatch => {
            Status::new("[UNIT MISMATCH] The values cannot be compared", Tone::Bad)
        }
        InputDiffStatus::AmbiguousDuplicate => Status::new(
            "[DUPLICATE NAME] More than one input has this name, so they cannot be compared",
            Tone::Bad,
        ),
    }
}

fn result_status(status: ResultCompareStatus) -> Status {
    match status {
        ResultCompareStatus::Same => Status::new("[SAME]", Tone::Neutral),
        ResultCompareStatus::Different => Status::new("[CHANGED]", Tone::Info),
        ResultCompareStatus::VerdictChanged => Status::new("[VERDICT CHANGED]", Tone::Caution),
        ResultCompareStatus::NoValue => Status::new(
            "[NO VALUE] Only the verdicts can be compared",
            Tone::Neutral,
        ),
        ResultCompareStatus::MissingA => Status::new("[MISSING A]", Tone::Caution),
        ResultCompareStatus::MissingB => Status::new("[MISSING B]", Tone::Caution),
        ResultCompareStatus::NotCurrent => Status::new(
            "[NOT COMPARED] A or B is not proved to be current",
            Tone::Caution,
        ),
        ResultCompareStatus::UnitMismatch => {
            Status::new("[UNIT MISMATCH] The values cannot be compared", Tone::Bad)
        }
        ResultCompareStatus::DefinitionMismatch => Status::new(
            "[DEFINITION MISMATCH] A and B used different versions of this check",
            Tone::Bad,
        ),
    }
}

fn column<'a>(label: &'a str, fraction: f32, kind: CellKind) -> Column<'a> {
    Column {
        label,
        fraction,
        kind,
    }
}

fn short_status(status: &Status) -> String {
    let text = status
        .text
        .strip_prefix('[')
        .and_then(|text| text.split_once(']'))
        .map_or(status.text.as_str(), |(short, _)| short);
    readable_name(&text.to_lowercase())
}

fn draw_input_table(ui: &mut egui::Ui, inputs: &[InputDiffRow]) {
    if inputs.is_empty() {
        return;
    }
    let rows: Vec<_> = inputs
        .iter()
        .map(|row| {
            let status = input_status(row.status);
            [
                ReviewCell::text(&row.display_label)
                    .semantic(format!("Input {}, status {:?}", row.label, row.status))
                    .detail(&row.label),
                ReviewCell::text(row.old.as_deref().unwrap_or("—")),
                ReviewCell::text(row.new.as_deref().unwrap_or("—")),
                ReviewCell::text(row.delta.as_deref().unwrap_or("—")),
                ReviewCell::text(short_status(&status))
                    .detail(status.text)
                    .color(status.tone.color_for(ui)),
            ]
        })
        .collect();
    review_table(
        ui,
        &[
            column("Parameter", 1.8, CellKind::Label),
            column("Old (A)", 1.0, CellKind::Text),
            column("New (B)", 1.0, CellKind::Text),
            column("Delta", 1.0, CellKind::Text),
            column("Status", 1.0, CellKind::Text),
        ],
        &rows,
        None,
        None,
    );
}

fn comparison_number_pair(old: f64, new: f64) -> [String; 2] {
    if old == new {
        let shared = compact_number(old, &[]);
        return [shared.clone(), shared];
    }
    let before = compact_number(old, &[new]);
    let shown_before = before.parse().unwrap_or(old);
    let after = compact_number(new, &[old, shown_before]);
    [before, after]
}

fn draw_result_table(
    ui: &mut egui::Ui,
    results: &[ResultDiffRow],
    a: &IterationSnapshot,
    b: &IterationSnapshot,
) {
    if results.is_empty() {
        return;
    }
    let rows: Vec<_> = results
        .iter()
        .map(|row| {
            let status = result_status(row.status);
            let paired = row
                .old
                .as_ref()
                .zip(row.new.as_ref())
                .and_then(|(old, new)| {
                    if old.unit != new.unit {
                        return None;
                    }
                    Some(comparison_number_pair(old.value?, new.value?))
                });
            let side = |metric: Option<&ResultMetric>,
                        paired: Option<&String>,
                        snapshot: &IterationSnapshot| {
                let Some(metric) = metric else {
                    return ReviewCell::text("—");
                };
                let verdict = verdict_status(metric.verdict, &snapshot.currency);
                ReviewCell::text(metric.value.map_or_else(
                    || short_verdict(metric.verdict, &snapshot.currency),
                    |value| {
                        paired
                            .cloned()
                            .unwrap_or_else(|| compact_number(value, &[]))
                    },
                ))
                .detail(format!(
                    "{} · {}",
                    metric.value.map_or_else(
                        || "No value".into(),
                        |value| with_unit(&number(value), &metric.unit)
                    ),
                    verdict.text
                ))
                .color(if snapshot.currency.is_current() {
                    Palette::for_ui(ui).ink
                } else {
                    Tone::Caution.color_for(ui)
                })
            };
            let unit = match (&row.old, &row.new) {
                (Some(old), Some(new)) if old.unit != new.unit => {
                    format!("{} / {}", clean(&old.unit), clean(&new.unit))
                }
                (old, new) => old
                    .as_ref()
                    .or(new.as_ref())
                    .map_or_else(String::new, |value| clean(&value.unit)),
            };
            [
                ReviewCell::text(format!(
                    "{}\n{}",
                    evidence_identity(&row.quantity),
                    clean(&row.definition_id)
                ))
                .semantic(format!(
                    "Result {} · {}, status {:?}",
                    row.definition_id, row.quantity, row.status
                )),
                side(row.old.as_ref(), paired.as_ref().map(|pair| &pair[0]), a),
                side(row.new.as_ref(), paired.as_ref().map(|pair| &pair[1]), b),
                ReviewCell::text(row.delta.map_or_else(|| "—".into(), difference)),
                ReviewCell::text(unit),
                ReviewCell::text(short_status(&status))
                    .detail(status.text)
                    .color(status.tone.color_for(ui)),
            ]
        })
        .collect();
    review_table(
        ui,
        &[
            column("Quantity", 1.8, CellKind::Label),
            column(
                if a.currency.is_current() {
                    "A"
                } else {
                    "A · earlier"
                },
                1.0,
                CellKind::Decimal(4),
            ),
            column(
                if b.currency.is_current() {
                    "B"
                } else {
                    "B · earlier"
                },
                1.0,
                CellKind::Decimal(4),
            ),
            column("Difference", 1.05, CellKind::Decimal(4)),
            column("Unit", 0.6, CellKind::Unit),
            column("Status", 1.1, CellKind::Text),
        ],
        &rows,
        None,
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_verify::{
        CheckOutcome, Coverage, Evidence, ReportCheck, ResultIdentity, ResultKind, SolverProvenance,
    };

    #[test]
    fn comparison_numbers_keep_equal_values_compact_and_distinct_values_ordered() {
        let residual = 9.999999999999992e-4;
        assert_eq!(
            comparison_number_pair(residual, residual),
            ["0.001", "0.001"]
        );
        for (a, b) in [(1.0000001, 1.0000002), (1.0000002, 1.0000001)] {
            let [before, after] = comparison_number_pair(a, b);
            let before: f64 = before.parse().unwrap();
            let after: f64 = after.parse().unwrap();
            assert_eq!(before.partial_cmp(&after), a.partial_cmp(&b));
        }
    }

    fn input(key: &str, value: f64, unit: &str) -> InputParam {
        InputParam {
            key: key.into(),
            label: key.into(),
            value: InputValue::Number(value),
            unit: unit.into(),
        }
    }

    fn check(id: &str, version: u32, verdict: Verdict, evidence: &[(&str, f64)]) -> ReportCheck {
        ReportCheck {
            id: id.into(),
            version,
            method: "method".into(),
            thresholds: serde_json::Value::Null,
            outcome: CheckOutcome {
                verdict,
                reason: "reason".into(),
                evidence: evidence
                    .iter()
                    .map(|(unit, value)| Evidence {
                        quantity: "residual".into(),
                        unit: (*unit).into(),
                        value: Some(*value),
                    })
                    .collect(),
            },
        }
    }

    fn iteration(checks: Vec<ReportCheck>, currency: ResultCurrency) -> IterationSnapshot {
        IterationSnapshot {
            project_path: "/projects/a/project.json".into(),
            inputs: Ok(Vec::new()),
            report: Ok(VerificationReport {
                schema_version: 1,
                kind: ResultKind::CalculixLinearCantilever,
                result: ResultIdentity {
                    id: "result".into(),
                    source_sha256: "0".repeat(64),
                    source_generation: 1,
                    supporting_sha256: Default::default(),
                },
                provenance: SolverProvenance {
                    case_id: "case".into(),
                    solver_version: "1".into(),
                },
                verdict: Verdict::Pass,
                checks,
                coverage: Coverage {
                    not_applicable_checks: vec![],
                    limitations: vec![],
                },
                plots: vec![],
                mesh_quality_override: None,
                capability: None,
            }),
            currency,
        }
    }

    #[test]
    fn inputs_with_different_units_or_repeated_names_are_never_compared() {
        let a = [
            input("size", 0.02, "m"),
            input("force", 100., "N"),
            input("twice", 1., "m"),
            input("twice", 2., "m"),
            input("gone", 1., ""),
        ];
        let b = [
            input("size", 0.01, "m"),
            input("force", 100., "kN"),
            input("twice", 1., "m"),
            input("new", 1., ""),
        ];
        let rows = compare_inputs(&a, &b, true);
        let shown: Vec<_> = rows
            .iter()
            .map(|row| (row.label.as_str(), row.status, row.delta.as_deref()))
            .collect();
        assert_eq!(
            shown,
            [
                ("size", InputDiffStatus::Changed, Some("-0.01 m")),
                ("force", InputDiffStatus::UnitMismatch, None),
                ("twice", InputDiffStatus::AmbiguousDuplicate, None),
                ("gone", InputDiffStatus::Removed, None),
                ("new", InputDiffStatus::Added, None),
            ]
        );
        assert_eq!(rows[2].old.as_deref(), Some("1 m and 2 m"));
    }

    #[test]
    fn results_are_compared_only_when_both_are_current_and_mean_the_same() {
        let current = |checks| iteration(checks, ResultCurrency::Current);
        let pass = |version, unit, value| check("c", version, Verdict::Pass, &[(unit, value)]);
        let a = current(vec![pass(1, "N", 2.)]);
        for (b, status, delta) in [
            (
                current(vec![pass(1, "N", 5.)]),
                ResultCompareStatus::Different,
                Some(3.),
            ),
            (
                current(vec![pass(1, "N", 2.)]),
                ResultCompareStatus::Same,
                Some(0.),
            ),
            (
                current(vec![check("c", 1, Verdict::Fail, &[("N", 2.)])]),
                ResultCompareStatus::VerdictChanged,
                Some(0.),
            ),
            (
                current(vec![pass(1, "kN", 2.)]),
                ResultCompareStatus::UnitMismatch,
                None,
            ),
            (
                current(vec![pass(2, "N", 2.)]),
                ResultCompareStatus::DefinitionMismatch,
                None,
            ),
            (current(vec![]), ResultCompareStatus::MissingB, None),
            (
                iteration(
                    vec![pass(1, "N", 5.)],
                    ResultCurrency::OutOfDate("old".into()),
                ),
                ResultCompareStatus::NotCurrent,
                None,
            ),
            (
                iteration(vec![pass(1, "N", 5.)], ResultCurrency::NoPipeline),
                ResultCompareStatus::NotCurrent,
                None,
            ),
        ] {
            let rows = compare_results(&a, &b);
            assert_eq!(rows.len(), 1);
            assert_eq!((rows[0].status, rows[0].delta), (status, delta));
        }
    }

    #[test]
    fn repeated_evidence_keeps_every_value() {
        let side = || {
            iteration(
                vec![check("c", 1, Verdict::Pass, &[("N", 1.), ("N", 2.)])],
                ResultCurrency::Current,
            )
        };
        assert_eq!(compare_results(&side(), &side()).len(), 2);
    }

    #[test]
    fn a_result_reaches_the_slot_that_waits_for_it() {
        let path = |name: &str| PathBuf::from(format!("/projects/{name}/project.json"));
        let loaded = |name: &str| IterationSnapshot::unreadable(path(name), "error".into());
        let shown = |slot: &SlotState| slot.snapshot.as_ref().map(|s| s.project_path.clone());
        let mut panel = ComparisonPanelState::default();
        panel.set_loading(ComparisonSlot::Baseline, &path("a"), 1);
        panel.set_loading(ComparisonSlot::Candidate, &path("b"), 2);
        panel.swap();
        panel.apply_loaded(1, loaded("a"));
        panel.apply_loaded(2, loaded("b"));
        assert_eq!(shown(&panel.baseline), Some(path("b")));
        assert_eq!(shown(&panel.candidate), Some(path("a")));

        panel.set_loading(ComparisonSlot::Baseline, &path("c"), 3);
        panel.set_loading(ComparisonSlot::Baseline, &path("d"), 4);
        panel.apply_loaded(4, loaded("d"));
        panel.apply_loaded(3, loaded("c"));
        assert_eq!(shown(&panel.baseline), Some(path("d")));
        assert_eq!(panel.slots_showing(&path("a")), [ComparisonSlot::Candidate]);
    }

    #[test]
    fn paths_show_the_part_that_differs() {
        let shown = |a: &str, b: &str| shown_paths(Some(Path::new(a)), Some(Path::new(b)));
        assert_eq!(
            shown(
                "/work/beams/before/run/project.json",
                "/work/beams/after/run/project.json"
            ),
            ["…/before/run/project.json", "…/after/run/project.json"]
                .map(|path| path.replace('/', std::path::MAIN_SEPARATOR_STR))
        );
        assert_eq!(
            shown("/a/project.json", "/a/project.json"),
            ["/a/project.json", "/a/project.json"]
        );
    }
}
