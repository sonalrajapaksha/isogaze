use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use eframe::egui;
use isogaze_pipeline::ResultCurrency;
use isogaze_verify::{Verdict, VerificationReport};

use crate::verification_panel::verdict_badge;

const MAX_DISPLAY_TEXT: usize = 240;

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
    pub fn format_display(&self) -> String {
        match self {
            Self::Number(v) => format_number(*v),
            Self::Text(s) => sanitize_text(s),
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
    pub label: String,
    pub project_path: Option<PathBuf>,
    pub inputs: Vec<InputParam>,
    pub input_errors: Vec<String>,
    pub uncomparable_inputs: Vec<String>,
    pub results: Vec<ResultMetric>,
    pub overall_verdict: Option<Verdict>,
    pub currency: ResultCurrency,
    pub stale: bool,
    pub stale_reason: Option<String>,
    pub report_error: Option<String>,
}

impl Default for IterationSnapshot {
    fn default() -> Self {
        Self {
            label: String::new(),
            project_path: None,
            inputs: Vec::new(),
            input_errors: Vec::new(),
            uncomparable_inputs: Vec::new(),
            results: Vec::new(),
            overall_verdict: None,
            currency: ResultCurrency::NoPipeline,
            stale: false,
            stale_reason: None,
            report_error: None,
        }
    }
}

impl IterationSnapshot {
    #[allow(clippy::too_many_arguments)]
    pub fn from_report(
        label: impl Into<String>,
        project_path: Option<PathBuf>,
        inputs: Vec<InputParam>,
        input_errors: Vec<String>,
        uncomparable_inputs: Vec<String>,
        report: Result<VerificationReport, String>,
        unfinished_run: bool,
        currency: ResultCurrency,
    ) -> Self {
        let mut stale = unfinished_run || !currency.is_current();
        let mut stale_reason = if unfinished_run {
            Some("Unfinished pipeline run".to_string())
        } else {
            currency.non_current_reason().map(sanitize_text)
        };

        let (results, overall_verdict, report_error) = match report {
            Ok(rep) => {
                let mut metrics = Vec::new();
                for check in &rep.checks {
                    if check.outcome.evidence.is_empty() {
                        metrics.push(ResultMetric {
                            definition_id: check.id.clone(),
                            definition_version: check.version,
                            method: check.method.clone(),
                            quantity: "verdict".to_string(),
                            unit: String::new(),
                            value: None,
                            verdict: check.outcome.verdict,
                        });
                    } else {
                        for ev in &check.outcome.evidence {
                            metrics.push(ResultMetric {
                                definition_id: check.id.clone(),
                                definition_version: check.version,
                                method: check.method.clone(),
                                quantity: ev.quantity.clone(),
                                unit: ev.unit.clone(),
                                value: ev.value,
                                verdict: check.outcome.verdict,
                            });
                        }
                    }
                }
                (metrics, Some(rep.verdict), None)
            }
            Err(err) => {
                stale = true;
                if stale_reason.is_none() {
                    stale_reason = Some(sanitize_text(&err));
                }
                (Vec::new(), None, Some(sanitize_text(&err)))
            }
        };

        Self {
            label: label.into(),
            project_path,
            inputs,
            input_errors: input_errors
                .into_iter()
                .map(|e| sanitize_text(&e))
                .collect(),
            uncomparable_inputs: uncomparable_inputs
                .into_iter()
                .map(|e| sanitize_text(&e))
                .collect(),
            results,
            overall_verdict,
            currency,
            stale,
            stale_reason,
            report_error,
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
    pub key: String,
    pub label: String,
    pub old_value: Option<InputValue>,
    pub old_unit: Option<String>,
    pub new_value: Option<InputValue>,
    pub new_unit: Option<String>,
    pub delta: Option<f64>,
    pub status: InputDiffStatus,
}

pub fn compare_inputs(a: &[InputParam], b: &[InputParam], only_changed: bool) -> Vec<InputDiffRow> {
    let mut map_a: BTreeMap<&str, &InputParam> = BTreeMap::new();
    let mut map_b: BTreeMap<&str, &InputParam> = BTreeMap::new();
    let mut dup_keys: BTreeSet<String> = BTreeSet::new();
    let mut keys: Vec<String> = Vec::new();

    for p in a {
        if map_a.insert(&p.key, p).is_some() {
            dup_keys.insert(p.key.clone());
        } else {
            keys.push(p.key.clone());
        }
    }
    for p in b {
        if map_b.insert(&p.key, p).is_some() {
            dup_keys.insert(p.key.clone());
        } else if !map_a.contains_key(p.key.as_str()) {
            keys.push(p.key.clone());
        }
    }

    let mut rows = Vec::new();
    for key in keys {
        let pa = map_a.get(key.as_str()).copied();
        let pb = map_b.get(key.as_str()).copied();
        if dup_keys.contains(&key) {
            let label = pb
                .or(pa)
                .map(|p| p.label.clone())
                .unwrap_or_else(|| key.clone());
            let row = InputDiffRow {
                key,
                label,
                old_value: pa.map(|p| p.value.clone()),
                old_unit: pa.map(|p| p.unit.clone()),
                new_value: pb.map(|p| p.value.clone()),
                new_unit: pb.map(|p| p.unit.clone()),
                delta: None,
                status: InputDiffStatus::AmbiguousDuplicate,
            };
            rows.push(row);
            continue;
        }
        let row = match (pa, pb) {
            (Some(old), Some(new)) => {
                if old.unit != new.unit {
                    InputDiffRow {
                        key,
                        label: new.label.clone(),
                        old_value: Some(old.value.clone()),
                        old_unit: Some(old.unit.clone()),
                        new_value: Some(new.value.clone()),
                        new_unit: Some(new.unit.clone()),
                        delta: None,
                        status: InputDiffStatus::UnitMismatch,
                    }
                } else {
                    let (changed, delta) = match (&old.value, &new.value) {
                        (InputValue::Number(va), InputValue::Number(vb)) => {
                            let d = vb - va;
                            (va != vb, d.is_finite().then_some(d))
                        }
                        (InputValue::Text(ta), InputValue::Text(tb)) => (ta != tb, None),
                        _ => (true, None),
                    };
                    InputDiffRow {
                        key,
                        label: new.label.clone(),
                        old_value: Some(old.value.clone()),
                        old_unit: Some(old.unit.clone()),
                        new_value: Some(new.value.clone()),
                        new_unit: Some(new.unit.clone()),
                        delta,
                        status: if changed {
                            InputDiffStatus::Changed
                        } else {
                            InputDiffStatus::Unchanged
                        },
                    }
                }
            }
            (Some(old), None) => InputDiffRow {
                key,
                label: old.label.clone(),
                old_value: Some(old.value.clone()),
                old_unit: Some(old.unit.clone()),
                new_value: None,
                new_unit: None,
                delta: None,
                status: InputDiffStatus::Removed,
            },
            (None, Some(new)) => InputDiffRow {
                key,
                label: new.label.clone(),
                old_value: None,
                old_unit: None,
                new_value: Some(new.value.clone()),
                new_unit: Some(new.unit.clone()),
                delta: None,
                status: InputDiffStatus::Added,
            },
            (None, None) => continue,
        };
        if !only_changed || row.status != InputDiffStatus::Unchanged {
            rows.push(row);
        }
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResultCompareStatus {
    Matched,
    MissingA,
    MissingB,
    Stale,
    UnitMismatch,
    DefinitionMismatch,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResultDiffRow {
    pub definition_id: String,
    pub quantity: String,
    pub old_metric: Option<ResultMetric>,
    pub new_metric: Option<ResultMetric>,
    pub delta: Option<f64>,
    pub status: ResultCompareStatus,
}

pub fn compare_results(a: &IterationSnapshot, b: &IterationSnapshot) -> Vec<ResultDiffRow> {
    let mut map_a: BTreeMap<(String, String, usize), &ResultMetric> = BTreeMap::new();
    let mut map_b: BTreeMap<(String, String, usize), &ResultMetric> = BTreeMap::new();
    let mut counts_a: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut counts_b: BTreeMap<(String, String), usize> = BTreeMap::new();
    let mut keys: Vec<(String, String, usize)> = Vec::new();

    for m in &a.results {
        let base = (m.definition_id.clone(), m.quantity.clone());
        let occ = counts_a.entry(base.clone()).or_insert(0);
        let k = (base.0, base.1, *occ);
        *occ += 1;
        map_a.insert(k.clone(), m);
        keys.push(k);
    }
    for m in &b.results {
        let base = (m.definition_id.clone(), m.quantity.clone());
        let occ = counts_b.entry(base.clone()).or_insert(0);
        let k = (base.0, base.1, *occ);
        *occ += 1;
        map_b.insert(k.clone(), m);
        if !map_a.contains_key(&k) {
            keys.push(k);
        }
    }

    let mut rows = Vec::new();
    for key in keys {
        let ma = map_a.get(&key).copied();
        let mb = map_b.get(&key).copied();
        let (status, delta) = match (ma, mb) {
            (Some(old), Some(new)) => {
                if old.unit != new.unit {
                    (ResultCompareStatus::UnitMismatch, None)
                } else if old.definition_version != new.definition_version
                    || old.method != new.method
                {
                    (ResultCompareStatus::DefinitionMismatch, None)
                } else if a.stale || b.stale {
                    (ResultCompareStatus::Stale, None)
                } else {
                    let delta = match (old.value, new.value) {
                        (Some(va), Some(vb)) => {
                            let d = vb - va;
                            d.is_finite().then_some(d)
                        }
                        _ => None,
                    };
                    (ResultCompareStatus::Matched, delta)
                }
            }
            (Some(_), None) => (ResultCompareStatus::MissingB, None),
            (None, Some(_)) => (ResultCompareStatus::MissingA, None),
            (None, None) => continue,
        };
        rows.push(ResultDiffRow {
            definition_id: key.0,
            quantity: key.1,
            old_metric: ma.cloned(),
            new_metric: mb.cloned(),
            delta,
            status,
        });
    }
    rows
}

#[derive(Debug, Clone)]
pub struct ComparisonPanelState {
    pub baseline: Option<IterationSnapshot>,
    pub candidate: Option<IterationSnapshot>,
    pub path_a_input: String,
    pub path_b_input: String,
    pub only_changed_inputs: bool,
    pub loading_a: bool,
    pub loading_b: bool,
    pub job_id_a: Option<u64>,
    pub job_id_b: Option<u64>,
}

impl Default for ComparisonPanelState {
    fn default() -> Self {
        Self {
            baseline: None,
            candidate: None,
            path_a_input: String::new(),
            path_b_input: String::new(),
            only_changed_inputs: true,
            loading_a: false,
            loading_b: false,
            job_id_a: None,
            job_id_b: None,
        }
    }
}

impl ComparisonPanelState {
    pub fn set_loading(&mut self, slot: ComparisonSlot, path: PathBuf, job_id: u64) {
        match slot {
            ComparisonSlot::Baseline => {
                self.path_a_input = path.display().to_string();
                self.loading_a = true;
                self.job_id_a = Some(job_id);
            }
            ComparisonSlot::Candidate => {
                self.path_b_input = path.display().to_string();
                self.loading_b = true;
                self.job_id_b = Some(job_id);
            }
        }
    }

    pub fn apply_iteration(
        &mut self,
        slot: ComparisonSlot,
        job_id: u64,
        snapshot: IterationSnapshot,
    ) {
        match slot {
            ComparisonSlot::Baseline => {
                if self.job_id_a.is_some() && self.job_id_a != Some(job_id) {
                    return;
                }
                if let Some(p) = &snapshot.project_path {
                    self.path_a_input = p.display().to_string();
                }
                self.baseline = Some(snapshot);
                self.loading_a = false;
                self.job_id_a = None;
            }
            ComparisonSlot::Candidate => {
                if self.job_id_b.is_some() && self.job_id_b != Some(job_id) {
                    return;
                }
                if let Some(p) = &snapshot.project_path {
                    self.path_b_input = p.display().to_string();
                }
                self.candidate = Some(snapshot);
                self.loading_b = false;
                self.job_id_b = None;
            }
        }
    }

    pub fn swap(&mut self) {
        std::mem::swap(&mut self.baseline, &mut self.candidate);
        std::mem::swap(&mut self.path_a_input, &mut self.path_b_input);
        std::mem::swap(&mut self.loading_a, &mut self.loading_b);
        std::mem::swap(&mut self.job_id_a, &mut self.job_id_b);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> ComparisonPanelAction {
        let mut action = ComparisonPanelAction::None;

        ui.horizontal_wrapped(|ui| {
            ui.heading("Iteration Comparison");
            let swap_btn = ui.button("Swap A <-> B");
            ctx.accesskit_node_builder(swap_btn.id, |node| {
                node.set_label("Swap baseline and candidate iterations");
            });
            if swap_btn.clicked() {
                action = ComparisonPanelAction::Swap;
            }

            let cur_a = ui.button("Set A = Current");
            ctx.accesskit_node_builder(cur_a.id, |node| {
                node.set_label("Set iteration A to current project");
            });
            if cur_a.clicked() {
                action = ComparisonPanelAction::UseCurrentProject(ComparisonSlot::Baseline);
            }

            let cur_b = ui.button("Set B = Current");
            ctx.accesskit_node_builder(cur_b.id, |node| {
                node.set_label("Set iteration B to current project");
            });
            if cur_b.clicked() {
                action = ComparisonPanelAction::UseCurrentProject(ComparisonSlot::Candidate);
            }
        });

        ui.horizontal_wrapped(|ui| {
            let lbl_a = ui.label("A:");
            let edit_a = ui
                .add(
                    egui::TextEdit::singleline(&mut self.path_a_input)
                        .desired_width(180.0)
                        .hint_text("baseline project.json"),
                )
                .labelled_by(lbl_a.id);
            ctx.accesskit_node_builder(edit_a.id, |node| {
                node.set_label("Iteration A project path");
            });
            let load_a = ui.button("Load A");
            ctx.accesskit_node_builder(load_a.id, |node| {
                node.set_label("Load iteration A project");
            });
            if load_a.clicked() && !self.path_a_input.trim().is_empty() && !self.loading_a {
                action = ComparisonPanelAction::LoadProjectFile(
                    ComparisonSlot::Baseline,
                    PathBuf::from(self.path_a_input.trim()),
                );
            }
        });
        ui.horizontal_wrapped(|ui| {
            let lbl_b = ui.label("B:");
            let edit_b = ui
                .add(
                    egui::TextEdit::singleline(&mut self.path_b_input)
                        .desired_width(180.0)
                        .hint_text("candidate project.json"),
                )
                .labelled_by(lbl_b.id);
            ctx.accesskit_node_builder(edit_b.id, |node| {
                node.set_label("Iteration B project path");
            });
            let load_b = ui.button("Load B");
            ctx.accesskit_node_builder(load_b.id, |node| {
                node.set_label("Load iteration B project");
            });
            if load_b.clicked() && !self.path_b_input.trim().is_empty() && !self.loading_b {
                action = ComparisonPanelAction::LoadProjectFile(
                    ComparisonSlot::Candidate,
                    PathBuf::from(self.path_b_input.trim()),
                );
            }
        });

        ui.separator();
        if ui.available_width() >= 480.0 {
            ui.columns(2, |cols| {
                render_slot_summary(
                    &mut cols[0],
                    "Iteration A (Baseline)",
                    self.baseline.as_ref(),
                    self.loading_a,
                );
                render_slot_summary(
                    &mut cols[1],
                    "Iteration B (Candidate)",
                    self.candidate.as_ref(),
                    self.loading_b,
                );
            });
        } else {
            render_slot_summary(
                ui,
                "Iteration A (Baseline)",
                self.baseline.as_ref(),
                self.loading_a,
            );
            render_slot_summary(
                ui,
                "Iteration B (Candidate)",
                self.candidate.as_ref(),
                self.loading_b,
            );
        }

        let (Some(a), Some(b)) = (&self.baseline, &self.candidate) else {
            ui.separator();
            ui.weak(
                "Load both Iteration A and Iteration B to compare inputs, results, and verdicts.",
            );
            return action;
        };

        for err in &a.input_errors {
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[A INPUT ERROR] {err}"),
            );
        }
        for err in &b.input_errors {
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[B INPUT ERROR] {err}"),
            );
        }
        for item in &a.uncomparable_inputs {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 70),
                format!("[A UNCOMPARABLE] {item}"),
            );
        }
        for item in &b.uncomparable_inputs {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 70),
                format!("[B UNCOMPARABLE] {item}"),
            );
        }

        ui.separator();
        let cb = ui.checkbox(&mut self.only_changed_inputs, "Show changed inputs only");
        ctx.accesskit_node_builder(cb.id, |node| {
            node.set_label("Show changed inputs only");
        });

        let input_rows = compare_inputs(&a.inputs, &b.inputs, self.only_changed_inputs);
        let result_rows = compare_results(a, b);

        egui::ScrollArea::both()
            .id_salt("comparison_panel_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.strong("Changed Inputs");
                if input_rows.is_empty() {
                    ui.weak("No changed inputs detected.");
                } else if ui.available_width() >= 520.0 {
                    egui::Grid::new("comparison_inputs_grid")
                        .num_columns(5)
                        .striped(true)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("Parameter");
                            ui.strong("Old (A)");
                            ui.strong("New (B)");
                            ui.strong("Delta");
                            ui.strong("Status");
                            ui.end_row();

                            for row in &input_rows {
                                let lbl = ui.label(sanitize_text(&row.label));
                                ctx.accesskit_node_builder(lbl.id, |node| {
                                    node.set_label(format!(
                                        "Input {}, status {:?}",
                                        sanitize_text(&row.label),
                                        row.status
                                    ));
                                });
                                ui.label(format_opt_input(
                                    row.old_value.as_ref(),
                                    row.old_unit.as_deref(),
                                ));
                                ui.label(format_opt_input(
                                    row.new_value.as_ref(),
                                    row.new_unit.as_deref(),
                                ));
                                match row.status {
                                    InputDiffStatus::UnitMismatch => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(245, 190, 70),
                                            "Units differ",
                                        );
                                    }
                                    InputDiffStatus::AmbiguousDuplicate => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(240, 100, 100),
                                            "Duplicate key",
                                        );
                                    }
                                    _ => {
                                        let delta_str = row
                                            .delta
                                            .map(|d| {
                                                let u = row.new_unit.as_deref().unwrap_or("");
                                                if u.is_empty() {
                                                    format_signed_number(d)
                                                } else {
                                                    format!("{} {u}", format_signed_number(d))
                                                }
                                            })
                                            .unwrap_or_else(|| "—".to_string());
                                        ui.label(delta_str);
                                    }
                                }
                                let (badge, color) = input_status_badge(row.status);
                                ui.colored_label(color, badge);
                                ui.end_row();
                            }
                        });
                } else {
                    for row in &input_rows {
                        let (badge, color) = input_status_badge(row.status);
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!("Parameter: {}", sanitize_text(&row.label)));
                            ui.colored_label(color, format!("Status: {badge}"));
                        });
                        ui.add(
                            egui::Label::new(format!(
                                "Old (A): {} | New (B): {}",
                                format_opt_input(row.old_value.as_ref(), row.old_unit.as_deref()),
                                format_opt_input(row.new_value.as_ref(), row.new_unit.as_deref()),
                            ))
                            .wrap(),
                        );
                        let delta_str = match row.status {
                            InputDiffStatus::UnitMismatch => "Units differ".to_string(),
                            InputDiffStatus::AmbiguousDuplicate => "Duplicate key".to_string(),
                            _ => row
                                .delta
                                .map(|d| {
                                    let u = row.new_unit.as_deref().unwrap_or("");
                                    if u.is_empty() {
                                        format_signed_number(d)
                                    } else {
                                        format!("{} {u}", format_signed_number(d))
                                    }
                                })
                                .unwrap_or_else(|| "—".to_string()),
                        };
                        ui.label(format!("Delta: {delta_str}"));
                        ui.separator();
                    }
                }

                ui.separator();
                ui.strong("Results & Verdicts Side by Side");
                if result_rows.is_empty() {
                    ui.weak("No verification results available to compare.");
                } else if ui.available_width() >= 520.0 {
                    egui::Grid::new("comparison_results_grid")
                        .num_columns(6)
                        .striped(true)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("Check / Quantity");
                            ui.strong("A Result");
                            ui.strong("A Verdict");
                            ui.strong("B Result");
                            ui.strong("B Verdict");
                            ui.strong("Comparison");
                            ui.end_row();

                            for row in &result_rows {
                                let name = format!(
                                    "{} · {}",
                                    sanitize_text(&row.definition_id),
                                    sanitize_text(&row.quantity)
                                );
                                let lbl = ui.add(egui::Label::new(&name).wrap());
                                ctx.accesskit_node_builder(lbl.id, |node| {
                                    node.set_label(format!(
                                        "Result {name}, status {:?}",
                                        row.status
                                    ));
                                });

                                ui.label(format_opt_metric(row.old_metric.as_ref(), a.stale));
                                render_opt_verdict(
                                    ui,
                                    row.old_metric.as_ref().map(|m| m.verdict),
                                    a.stale,
                                );
                                ui.label(format_opt_metric(row.new_metric.as_ref(), b.stale));
                                render_opt_verdict(
                                    ui,
                                    row.new_metric.as_ref().map(|m| m.verdict),
                                    b.stale,
                                );

                                match row.status {
                                    ResultCompareStatus::Matched => {
                                        let unit = row
                                            .new_metric
                                            .as_ref()
                                            .map(|m| m.unit.as_str())
                                            .unwrap_or("");
                                        let txt = row
                                            .delta
                                            .map(|d| {
                                                if unit.is_empty() {
                                                    format_signed_number(d)
                                                } else {
                                                    format!("{} {unit}", format_signed_number(d))
                                                }
                                            })
                                            .unwrap_or_else(|| "Matched".to_string());
                                        ui.label(txt);
                                    }
                                    ResultCompareStatus::MissingA => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(245, 190, 70),
                                            "[MISSING A]",
                                        );
                                    }
                                    ResultCompareStatus::MissingB => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(245, 190, 70),
                                            "[MISSING B]",
                                        );
                                    }
                                    ResultCompareStatus::Stale => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(245, 190, 70),
                                            "[STALE]",
                                        );
                                    }
                                    ResultCompareStatus::UnitMismatch => {
                                        let ua = row
                                            .old_metric
                                            .as_ref()
                                            .map(|m| m.unit.as_str())
                                            .unwrap_or("?");
                                        let ub = row
                                            .new_metric
                                            .as_ref()
                                            .map(|m| m.unit.as_str())
                                            .unwrap_or("?");
                                        ui.colored_label(
                                            egui::Color32::from_rgb(240, 100, 100),
                                            format!("[UNIT MISMATCH: {ua} vs {ub}]"),
                                        );
                                    }
                                    ResultCompareStatus::DefinitionMismatch => {
                                        ui.colored_label(
                                            egui::Color32::from_rgb(240, 100, 100),
                                            "[DEFINITION MISMATCH]",
                                        );
                                    }
                                }
                                ui.end_row();
                            }
                        });
                } else {
                    for row in &result_rows {
                        let name = format!(
                            "{} · {}",
                            sanitize_text(&row.definition_id),
                            sanitize_text(&row.quantity)
                        );
                        ui.strong(&name);
                        ui.horizontal_wrapped(|ui| {
                            ui.label(format!(
                                "A: {}",
                                format_opt_metric(row.old_metric.as_ref(), a.stale)
                            ));
                            render_opt_verdict(
                                ui,
                                row.old_metric.as_ref().map(|m| m.verdict),
                                a.stale,
                            );
                            ui.label("| B:");
                            ui.label(format_opt_metric(row.new_metric.as_ref(), b.stale));
                            render_opt_verdict(
                                ui,
                                row.new_metric.as_ref().map(|m| m.verdict),
                                b.stale,
                            );
                        });
                        ui.separator();
                    }
                }
            });

        action
    }
}

fn display_short_path(path: Option<&Path>, fallback: &str) -> String {
    let Some(p) = path else {
        return sanitize_text(fallback);
    };
    let file_name = p.file_name().and_then(|n| n.to_str()).unwrap_or(fallback);
    if let Some(parent) = p
        .parent()
        .and_then(|par| par.file_name())
        .and_then(|n| n.to_str())
    {
        sanitize_text(&format!("{parent}/{file_name}"))
    } else {
        sanitize_text(file_name)
    }
}

fn render_slot_summary(
    ui: &mut egui::Ui,
    title: &str,
    slot: Option<&IterationSnapshot>,
    loading: bool,
) {
    ui.strong(title);
    if loading {
        ui.label("[LOADING] Reading iteration...");
        return;
    }
    let Some(snap) = slot else {
        ui.weak("[MISSING] Not loaded");
        return;
    };
    ui.label(display_short_path(
        snap.project_path.as_deref(),
        &snap.label,
    ));
    if snap.stale {
        let reason = snap.stale_reason.as_deref().unwrap_or("Stale");
        ui.colored_label(
            egui::Color32::from_rgb(245, 190, 70),
            format!("[STALE] {}", sanitize_text(reason)),
        );
    }
    match snap.overall_verdict {
        Some(v) => {
            let (badge, color) = verdict_badge(v);
            if snap.stale && v == Verdict::Pass {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 70),
                    format!("Verdict: [PRIOR: {badge}]"),
                );
            } else {
                ui.colored_label(color, format!("Verdict: {badge}"));
            }
        }
        None => {
            let msg = snap.report_error.as_deref().unwrap_or("No report");
            ui.colored_label(
                egui::Color32::from_rgb(240, 100, 100),
                format!("[MISSING REPORT] {}", sanitize_text(msg)),
            );
        }
    }
}

fn render_opt_verdict(ui: &mut egui::Ui, verdict: Option<Verdict>, stale: bool) {
    match verdict {
        Some(v) => {
            let (badge, color) = verdict_badge(v);
            if stale {
                let text = if v == Verdict::Pass {
                    format!("[PRIOR: {badge}]")
                } else {
                    format!("[STALE] {badge}")
                };
                ui.colored_label(egui::Color32::from_rgb(245, 190, 70), text);
            } else {
                ui.colored_label(color, badge);
            }
        }
        None => {
            ui.colored_label(egui::Color32::from_rgb(245, 190, 70), "[MISSING]");
        }
    }
}

fn format_opt_input(val: Option<&InputValue>, unit: Option<&str>) -> String {
    match val {
        Some(v) => {
            let s = v.format_display();
            match unit {
                Some(u) if !u.is_empty() => format!("{s} {}", sanitize_text(u)),
                _ => s,
            }
        }
        None => "[MISSING]".to_string(),
    }
}

fn format_opt_metric(metric: Option<&ResultMetric>, stale: bool) -> String {
    let Some(m) = metric else {
        return "[MISSING]".to_string();
    };
    let val = match m.value {
        Some(v) => format_number(v),
        None => "—".to_string(),
    };
    let base = if m.unit.is_empty() {
        val
    } else {
        format!("{val} {}", sanitize_text(&m.unit))
    };
    if stale {
        format!("[STALE] {base}")
    } else {
        base
    }
}

fn input_status_badge(status: InputDiffStatus) -> (&'static str, egui::Color32) {
    match status {
        InputDiffStatus::Changed => ("[CHANGED]", egui::Color32::from_rgb(100, 185, 250)),
        InputDiffStatus::Unchanged => ("[SAME]", egui::Color32::from_rgb(160, 165, 175)),
        InputDiffStatus::Added => ("[ADDED]", egui::Color32::from_rgb(95, 200, 130)),
        InputDiffStatus::Removed => ("[REMOVED]", egui::Color32::from_rgb(245, 190, 70)),
        InputDiffStatus::UnitMismatch => {
            ("[UNIT MISMATCH]", egui::Color32::from_rgb(240, 100, 100))
        }
        InputDiffStatus::AmbiguousDuplicate => {
            ("[DUPLICATE KEY]", egui::Color32::from_rgb(240, 100, 100))
        }
    }
}

fn format_number(v: f64) -> String {
    if v.abs() >= 1e4 || (v != 0.0 && v.abs() < 1e-3) {
        format!("{v:.3e}")
    } else {
        format!("{v:.6}")
    }
}

fn format_signed_number(v: f64) -> String {
    let sign = if v > 0.0 { "+" } else { "" };
    format!("{sign}{}", format_number(v))
}

fn is_bidi_override(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

fn sanitize_text(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !is_bidi_override(*c))
        .map(|c| if c.is_control() && c != ' ' { ' ' } else { c })
        .collect();
    if cleaned.chars().count() > MAX_DISPLAY_TEXT {
        let mut out: String = cleaned.chars().take(MAX_DISPLAY_TEXT - 3).collect();
        out.push_str("...");
        out
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_compares_inputs_or_results_with_different_units_or_definitions() {
        let a_inputs = vec![
            InputParam {
                key: "mesh.maximum_size_m".into(),
                label: "Mesh max size".into(),
                value: InputValue::Number(0.02),
                unit: "m".into(),
            },
            InputParam {
                key: "load.force".into(),
                label: "Tip force".into(),
                value: InputValue::Number(100.0),
                unit: "N".into(),
            },
        ];
        let b_inputs = vec![
            InputParam {
                key: "mesh.maximum_size_m".into(),
                label: "Mesh max size".into(),
                value: InputValue::Number(0.01),
                unit: "m".into(),
            },
            InputParam {
                key: "load.force".into(),
                label: "Tip force".into(),
                value: InputValue::Number(100.0),
                unit: "kN".into(),
            },
        ];
        let input_diffs = compare_inputs(&a_inputs, &b_inputs, true);
        assert_eq!(input_diffs.len(), 2);
        assert_eq!(input_diffs[0].status, InputDiffStatus::Changed);
        assert!((input_diffs[0].delta.unwrap() - (-0.01)).abs() < 1e-12);
        assert_eq!(input_diffs[1].status, InputDiffStatus::UnitMismatch);
        assert_eq!(input_diffs[1].delta, None);

        let snap_a = IterationSnapshot {
            label: "A".into(),
            project_path: None,
            inputs: a_inputs,
            input_errors: vec![],
            uncomparable_inputs: vec![],
            results: vec![
                ResultMetric {
                    definition_id: "fea.convergence".into(),
                    definition_version: 2,
                    method: "equilibrium-residual".into(),
                    quantity: "residual".into(),
                    unit: "N".into(),
                    value: Some(1e-6),
                    verdict: Verdict::Pass,
                },
                ResultMetric {
                    definition_id: "fea.bounds".into(),
                    definition_version: 1,
                    method: "displacement-ratio".into(),
                    quantity: "ratio".into(),
                    unit: "1".into(),
                    value: Some(0.001),
                    verdict: Verdict::Pass,
                },
            ],
            overall_verdict: Some(Verdict::Pass),
            currency: ResultCurrency::Current,
            stale: false,
            stale_reason: None,
            report_error: None,
        };
        let snap_b = IterationSnapshot {
            label: "B".into(),
            project_path: None,
            inputs: b_inputs,
            input_errors: vec![],
            uncomparable_inputs: vec![],
            results: vec![
                ResultMetric {
                    definition_id: "fea.convergence".into(),
                    definition_version: 2,
                    method: "equilibrium-residual".into(),
                    quantity: "residual".into(),
                    unit: "kN".into(),
                    value: Some(2e-6),
                    verdict: Verdict::Pass,
                },
                ResultMetric {
                    definition_id: "fea.bounds".into(),
                    definition_version: 2,
                    method: "displacement-ratio".into(),
                    quantity: "ratio".into(),
                    unit: "1".into(),
                    value: Some(0.002),
                    verdict: Verdict::Warn,
                },
            ],
            overall_verdict: Some(Verdict::Warn),
            currency: ResultCurrency::Current,
            stale: false,
            stale_reason: None,
            report_error: None,
        };

        let res_diffs = compare_results(&snap_a, &snap_b);
        assert_eq!(res_diffs.len(), 2);
        assert_eq!(res_diffs[0].status, ResultCompareStatus::UnitMismatch);
        assert_eq!(res_diffs[0].delta, None);
        assert_eq!(res_diffs[1].status, ResultCompareStatus::DefinitionMismatch);
        assert_eq!(res_diffs[1].delta, None);
    }

    #[test]
    fn marks_stale_and_missing_results_explicitly() {
        let snap_a = IterationSnapshot {
            label: "A".into(),
            project_path: None,
            inputs: vec![],
            input_errors: vec![],
            uncomparable_inputs: vec![],
            results: vec![ResultMetric {
                definition_id: "cfd.conservation".into(),
                definition_version: 1,
                method: "mass-balance".into(),
                quantity: "net_mass_flow".into(),
                unit: "kg/s".into(),
                value: Some(1e-8),
                verdict: Verdict::Pass,
            }],
            overall_verdict: Some(Verdict::Pass),
            currency: ResultCurrency::OutOfDate("Unfinished pipeline run".into()),
            stale: true,
            stale_reason: Some("Unfinished pipeline run".into()),
            report_error: None,
        };
        let snap_b = IterationSnapshot {
            label: "B".into(),
            project_path: None,
            inputs: vec![],
            input_errors: vec![],
            uncomparable_inputs: vec![],
            results: vec![],
            overall_verdict: None,
            currency: ResultCurrency::Unknown("Missing report".into()),
            stale: true,
            stale_reason: Some("Missing report".into()),
            report_error: Some("Missing report".into()),
        };

        let diffs = compare_results(&snap_a, &snap_b);
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].status, ResultCompareStatus::MissingB);
    }

    #[test]
    fn keeps_duplicate_evidence_quantities_in_compare_results() {
        let m1 = ResultMetric {
            definition_id: "cfd.bounds".into(),
            definition_version: 1,
            method: "bounds".into(),
            quantity: "peak_speed".into(),
            unit: "m/s".into(),
            value: Some(0.1),
            verdict: Verdict::Pass,
        };
        let m2 = ResultMetric {
            definition_id: "cfd.bounds".into(),
            definition_version: 1,
            method: "bounds".into(),
            quantity: "peak_speed".into(),
            unit: "m/s".into(),
            value: Some(0.2),
            verdict: Verdict::Warn,
        };
        let snap_a = IterationSnapshot {
            label: "A".into(),
            results: vec![m1.clone(), m2.clone()],
            ..Default::default()
        };
        let snap_b = IterationSnapshot {
            label: "B".into(),
            results: vec![m1, m2],
            ..Default::default()
        };
        let diffs = compare_results(&snap_a, &snap_b);
        assert_eq!(diffs.len(), 2);
    }
}
