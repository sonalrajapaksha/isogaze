use std::path::PathBuf;

use eframe::egui;
use isogaze_pipeline::ResultCurrency;
use isogaze_verify::{Evidence, ReportCheck, ResultKind, VerificationReport};
use serde_json::Value;

use crate::review_text::{
    Tone, clean, currency_notice, json_text, number, verdict_status, with_unit,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationPanelAction {
    None,
    Refresh(PathBuf),
}

#[derive(Debug, Clone, Default)]
pub struct VerificationPanelState {
    pub project_path: Option<PathBuf>,
    pub shown: Option<ShownReport>,
    pub loading: bool,
    pub selected_check: usize,
}

#[derive(Debug, Clone)]
pub struct ShownReport {
    pub report: Result<VerificationReport, String>,
    pub currency: ResultCurrency,
}

impl VerificationPanelState {
    pub fn set_loading(&mut self, path: PathBuf) {
        *self = Self {
            project_path: Some(path),
            loading: true,
            ..Self::default()
        };
    }

    pub fn apply_report(
        &mut self,
        project_path: PathBuf,
        report: Result<VerificationReport, String>,
        currency: ResultCurrency,
    ) {
        *self = Self {
            project_path: Some(project_path),
            shown: Some(ShownReport { report, currency }),
            ..Self::default()
        };
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> VerificationPanelAction {
        let mut action = VerificationPanelAction::None;

        ui.horizontal_wrapped(|ui| {
            ui.heading("Verification Report");
            if let Some(path) = &self.project_path {
                let btn = ui.button("Reload Report");
                ctx.accesskit_node_builder(btn.id, |node| {
                    node.set_label("Reload verification report");
                });
                if btn.clicked() && !self.loading {
                    action = VerificationPanelAction::Refresh(path.clone());
                }
            }
        });

        if self.loading {
            ui.label("[LOADING] Reading verification report...");
            return action;
        }
        let Some(shown) = &self.shown else {
            ui.weak("Open a verified project to inspect its verification checks.");
            return action;
        };

        egui::ScrollArea::vertical()
            .id_salt("verification_checks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if let Some(notice) = currency_notice(&shown.currency) {
                    ui.colored_label(notice.tone.color(), notice.text);
                }
                match &shown.report {
                    Ok(report) => {
                        draw_report(ui, ctx, report, &shown.currency, &mut self.selected_check)
                    }
                    Err(error) => {
                        ui.colored_label(
                            Tone::Bad.color(),
                            format!("[NO REPORT] {}", clean(error)),
                        );
                    }
                }
            });

        action
    }
}

fn draw_report(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    report: &VerificationReport,
    currency: &ResultCurrency,
    selected_check: &mut usize,
) {
    let overall = verdict_status(report.verdict, currency);
    let banner = ui.colored_label(
        overall.tone.color(),
        format!("Overall Verdict: {}", overall.text),
    );
    ctx.accesskit_node_builder(banner.id, |node| {
        node.set_label(format!("Overall verification verdict: {}", overall.text));
    });
    ui.weak(format!("Kind: {}", result_kind_label(report.kind)));
    ui.weak(format!("Case: {}", clean(&report.provenance.case_id)));
    ui.weak(format!(
        "Solver: {}",
        clean(&report.provenance.solver_version)
    ));
    ui.weak(format!(
        "Source SHA-256: {}",
        clean(&report.result.source_sha256)
    ));

    if let Some(accepted) = &report.mesh_quality_override {
        ui.colored_label(
            Tone::Caution.color(),
            format!(
                "[OVERRIDE] Mesh accepted by {} at {}: {}",
                clean(&accepted.engineer),
                clean(&accepted.recorded_at),
                clean(&accepted.reason),
            ),
        );
    }

    for (index, check) in report.checks.iter().enumerate() {
        ui.separator();
        let verdict = verdict_status(check.outcome.verdict, currency);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Check:");
            let row = ui.selectable_label(
                *selected_check == index,
                format!("{} (v{})", clean(&check.id), check.version),
            );
            ctx.accesskit_node_builder(row.id, |node| {
                node.set_label(check_accessible_label(check, currency));
            });
            if row.clicked() {
                *selected_check = index;
            }
        });
        ui.colored_label(verdict.tone.color(), format!("Verdict: {}", verdict.text));
        ui.label(format!("Reason: {}", clean(&check.outcome.reason)));
        draw_lines(
            ui,
            "Value & Units:",
            &evidence_lines(&check.outcome.evidence),
        );
        draw_lines(ui, "Limit:", &threshold_lines(&check.thresholds));
    }

    ui.separator();
    ui.strong("Coverage & Limitations");
    for check in &report.coverage.not_applicable_checks {
        ui.weak(format!("Not applicable: {}", clean(check)));
    }
    for limitation in &report.coverage.limitations {
        ui.weak(format!("• {}", clean(limitation)));
    }
}

fn draw_lines(ui: &mut egui::Ui, title: &str, lines: &[String]) {
    if let [line] = lines {
        ui.label(format!("{title} {line}"));
        return;
    }
    ui.label(title);
    ui.indent(title, |ui| {
        for line in lines {
            ui.label(line);
        }
    });
}

pub fn result_kind_label(kind: ResultKind) -> &'static str {
    match kind {
        ResultKind::SimpleFoamLaminarDuct => "OpenFOAM Laminar Duct",
        ResultKind::CalculixLinearCantilever => "CalculiX Linear Cantilever",
    }
}

pub fn evidence_lines(evidence: &[Evidence]) -> Vec<String> {
    if evidence.is_empty() {
        return vec!["none recorded".into()];
    }
    evidence
        .iter()
        .map(|item| {
            let unit = if item.unit == "1" {
                "(no unit)"
            } else {
                &item.unit
            };
            let value = item.value.map_or_else(
                || "not available".into(),
                |value| with_unit(&number(value), unit),
            );
            format!("{} = {value}", clean(&item.quantity))
        })
        .collect()
}

pub fn threshold_lines(thresholds: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    collect_thresholds("", thresholds, &mut lines);
    if lines.is_empty() {
        lines.push("none declared".into());
    }
    lines
}

fn collect_thresholds(name: &str, value: &Value, lines: &mut Vec<String>) {
    match value {
        Value::Null if name.is_empty() => {}
        Value::Object(fields) => {
            for (field, value) in fields {
                let field = clean(field);
                let name = if name.is_empty() {
                    field
                } else {
                    format!("{name}.{field}")
                };
                collect_thresholds(&name, value, lines);
            }
        }
        value if name.is_empty() => lines.push(json_text(value)),
        value => lines.push(format!("{name} = {}", json_text(value))),
    }
}

pub fn check_accessible_label(check: &ReportCheck, currency: &ResultCurrency) -> String {
    format!(
        "Check {}, {}, value {}, limit {}, reason {}",
        clean(&check.id),
        verdict_status(check.outcome.verdict, currency).text,
        evidence_lines(&check.outcome.evidence).join("; "),
        threshold_lines(&check.thresholds).join("; "),
        clean(&check.outcome.reason)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_and_limit_has_its_own_line_with_its_unit() {
        let item = |quantity: &str, unit: &str, value| Evidence {
            quantity: quantity.into(),
            unit: unit.into(),
            value,
        };
        assert_eq!(
            evidence_lines(&[
                item("residual", "N", Some(1.7612345e-6)),
                item("ratio", "1", Some(0.25)),
                item("peak", "Pa", None),
            ]),
            [
                "residual = 1.7612345e-6 N",
                "ratio = 0.25 (no unit)",
                "peak = not available",
            ]
        );
        assert_eq!(
            threshold_lines(&serde_json::json!({
                "areas_m2": [1, 2, 3, 4, 5, 6],
                "ratio": {"max": 0.5, "min": null},
            })),
            [
                "areas_m2 = [1, 2, 3, 4, 5, 6]",
                "ratio.max = 0.5",
                "ratio.min = none",
            ]
        );
    }
}
