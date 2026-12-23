use std::path::PathBuf;

use eframe::egui;

use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Metrics, Palette, ReviewCell,
    emphasis_label, review_table,
};
use isogaze_pipeline::ResultCurrency;
use isogaze_verify::{Evidence, ReportCheck, ResultKind, VerificationReport};
use serde_json::Value;

use crate::review_text::{
    Tone, clean, compact_number, currency_notice, json_text, number, readable_name, short_verdict,
    verdict_status, with_unit,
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
            emphasis_label(ui, "Verification Report", Metrics::HEADING);
            if let Some(path) = &self.project_path {
                let btn = Control {
                    label: "Reload Report",
                    state: if self.loading {
                        ControlState::Loading
                    } else {
                        ControlState::Ready
                    },
                }
                .show_kind(ui, Palette::for_ui(ui), ControlKind::Secondary);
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
            .show(ui, |ui| match &shown.report {
                Ok(report) => {
                    draw_report(ui, ctx, report, &shown.currency, &mut self.selected_check)
                }
                Err(error) => {
                    if let Some(notice) = currency_notice(&shown.currency) {
                        ui.colored_label(notice.tone.color_for(ui), notice.text);
                    }
                    ui.colored_label(
                        Tone::Bad.color_for(ui),
                        format!("[NO REPORT] {}", clean(error)),
                    );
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
    let palette = Palette::for_ui(ui);
    let title = match currency {
        ResultCurrency::Current => short_verdict(report.verdict, currency),
        ResultCurrency::OutOfDate(_) => "OUT OF DATE".into(),
        ResultCurrency::Unknown(_) => "NOT CONFIRMED".into(),
        ResultCurrency::NoPipeline => "NOT CHECKED".into(),
    };
    egui::Frame::new()
        .fill(palette.chassis)
        .inner_margin(Metrics::PANEL_INSET)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let label = ui.colored_label(
                overall.tone.color_for(ui),
                egui::RichText::new(title)
                    .monospace()
                    .size(Metrics::HEADING),
            );
            ctx.accesskit_node_builder(label.id, |node| {
                node.set_label(format!("Overall verification verdict: {}", overall.text));
            });
            if let Some(notice) = currency_notice(currency) {
                let description = notice
                    .text
                    .split_once("] ")
                    .map_or(notice.text.as_str(), |(_, text)| text);
                ui.label(description);
            }
        });
    if let Some(accepted) = &report.mesh_quality_override {
        ui.colored_label(
            Tone::Caution.color_for(ui),
            format!(
                "Mesh override by {} at {}: {}",
                clean(&accepted.engineer),
                clean(&accepted.recorded_at),
                clean(&accepted.reason),
            ),
        );
    }

    let rows: Vec<_> = report
        .checks
        .iter()
        .map(|check| {
            let pair = summary_measurement(check);
            let limits = threshold_lines(&check.thresholds);
            let (value, limit, unit) = if let Some((measurement, limit)) = pair {
                (
                    measurement
                        .value
                        .map_or_else(|| "—".into(), |value| compact_number(value, &[limit])),
                    number(limit),
                    clean(&measurement.unit),
                )
            } else {
                let count = check
                    .outcome
                    .evidence
                    .iter()
                    .filter(|item| item.value.is_some())
                    .count();
                (
                    if count == 0 {
                        "—".into()
                    } else {
                        format!("{count} measured")
                    },
                    if limits.len() == 1 {
                        limits[0].chars().take(40).collect()
                    } else {
                        format!("{} limits", limits.len())
                    },
                    "—".into(),
                )
            };
            let value =
                ReviewCell::text(value).detail(evidence_lines(&check.outcome.evidence).join("\n"));
            let reason = clean(&check.outcome.reason);
            let summary: String = reason.chars().take(113).collect();
            let summary = if reason.starts_with(&summary) && summary.len() < reason.len() {
                format!("{summary}…")
            } else {
                summary
            };
            let status = verdict_status(check.outcome.verdict, currency);
            [
                ReviewCell::text(readable_name(&check.id))
                    .detail(check_accessible_label(check, currency))
                    .emphasis(),
                value,
                ReviewCell::text(limit).detail(limits.join("\n")),
                ReviewCell::text(unit),
                ReviewCell::text(summary).detail(reason),
                ReviewCell::text(short_verdict(check.outcome.verdict, currency))
                    .color(status.tone.color_for(ui))
                    .detail(status.text),
            ]
        })
        .collect();
    let names: Vec<_> = report
        .checks
        .iter()
        .map(|check| check_accessible_label(check, currency))
        .collect();
    let columns = [
        Column {
            label: "Check",
            fraction: 1.2,
            kind: CellKind::Label,
        },
        Column {
            label: "Value",
            fraction: 1.0,
            kind: CellKind::Decimal(4),
        },
        Column {
            label: "Limit",
            fraction: 1.1,
            kind: CellKind::Text,
        },
        Column {
            label: "Unit",
            fraction: 0.5,
            kind: CellKind::Unit,
        },
        Column {
            label: "Reason",
            fraction: 2.1,
            kind: CellKind::Text,
        },
        Column {
            label: "Verdict",
            fraction: 1.1,
            kind: CellKind::Text,
        },
    ];
    let mut draw_checks = |ui: &mut egui::Ui| {
        ui.strong("Checks");
        if let Some(row) = review_table(ui, &columns, &rows, Some(&names), Some(*selected_check)) {
            *selected_check = row;
        }
        *selected_check
    };
    if ui.available_width() >= 960.0 {
        let width = ui.available_width();
        ui.horizontal_top(|ui| {
            let selected = ui
                .allocate_ui_with_layout(
                    egui::vec2(width * 0.66 - Metrics::GAP, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(width * 0.66 - Metrics::GAP);
                        draw_checks(ui)
                    },
                )
                .inner;
            ui.allocate_ui_with_layout(
                egui::vec2(width * 0.34, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(width * 0.34);
                    if let Some(check) = report.checks.get(selected) {
                        draw_check_evidence(ui, check);
                    }
                },
            );
        });
    } else {
        let selected = draw_checks(ui);
        if let Some(check) = report.checks.get(selected) {
            ui.separator();
            draw_check_evidence(ui, check);
        }
    }
    egui::CollapsingHeader::new("Report details").show(ui, |ui| {
        let details = format!(
            "Kind: {}\nCase: {}\nSolver: {}\nSource SHA-256: {}",
            result_kind_label(report.kind),
            clean(&report.provenance.case_id),
            clean(&report.provenance.solver_version),
            clean(&report.result.source_sha256),
        );
        ui.label(&details);
        if ui.button("Copy report details").clicked() {
            ctx.copy_text(details);
        }
    });
    ui.separator();
    ui.strong("Coverage & Limitations");
    for check in &report.coverage.not_applicable_checks {
        ui.weak(format!("Not applicable: {}", clean(check)));
    }
    for limitation in &report.coverage.limitations {
        ui.weak(format!("• {}", clean(limitation)));
    }
}

fn summary_measurement(check: &ReportCheck) -> Option<(&Evidence, f64)> {
    let find = |quantity| {
        check
            .outcome
            .evidence
            .iter()
            .find(|item| item.quantity == quantity)
    };
    let (quantity, evidence_limit, threshold) = match (check.id.as_str(), check.version) {
        ("fea.convergence", 3) => (
            "equilibrium_residual_norm",
            Some("allowed_residual_norm"),
            None,
        ),
        ("fea.force-balance", 1) => ("net_force_norm", Some("allowed_net_force_norm"), None),
        ("fea.physical-bounds", 1) => (
            "displacement_to_length",
            None,
            Some("maximum_displacement_ratio"),
        ),
        ("fea.mesh-quality", 1) => (
            "minimum_scaled_jacobian",
            None,
            Some("minimum_scaled_jacobian"),
        ),
        ("fea.reference-comparison", 3) | ("cfd.reference-comparison", 1) => {
            ("absolute_error", Some("allowed_error"), None)
        }
        _ => return None,
    };
    let measurement = find(quantity)?;
    let limit = if let Some(quantity) = evidence_limit {
        let limit = find(quantity)?;
        if limit.unit != measurement.unit {
            return None;
        }
        limit.value?
    } else {
        if measurement.unit != "1" {
            return None;
        }
        check.thresholds.get(threshold?)?.as_f64()?
    };
    Some((measurement, limit))
}

fn numeric_limits(thresholds: &Value) -> Vec<f64> {
    fn collect(value: &Value, limits: &mut Vec<f64>) {
        match value {
            Value::Number(number) => limits.extend(number.as_f64()),
            Value::Array(values) => values.iter().for_each(|value| collect(value, limits)),
            Value::Object(values) => values.values().for_each(|value| collect(value, limits)),
            _ => {}
        }
    }
    let mut limits = Vec::new();
    collect(thresholds, &mut limits);
    limits
}

fn draw_check_evidence(ui: &mut egui::Ui, check: &ReportCheck) {
    ui.strong(format!("{} · evidence", readable_name(&check.id)));
    let limits = numeric_limits(&check.thresholds);
    let rows: Vec<_> = check
        .outcome
        .evidence
        .iter()
        .map(|item| {
            let full = item.value.map_or_else(|| "Unavailable".into(), number);
            [
                ReviewCell::text(readable_name(&item.quantity)).detail(clean(&item.quantity)),
                ReviewCell::text(
                    item.value
                        .map_or_else(|| "—".into(), |value| compact_number(value, &limits)),
                )
                .detail(full),
                ReviewCell::text(clean(&item.unit)),
            ]
        })
        .collect();
    let columns = [
        Column {
            label: "Measurement",
            fraction: 1.8,
            kind: CellKind::Label,
        },
        Column {
            label: "Value & Units",
            fraction: 1.2,
            kind: CellKind::Decimal(5),
        },
        Column {
            label: "Unit",
            fraction: 0.5,
            kind: CellKind::Unit,
        },
    ];
    if rows.is_empty() {
        ui.weak("No measurements recorded.");
    } else {
        review_table(ui, &columns, &rows, None, None);
    }
    ui.label(format!("Reason: {}", clean(&check.outcome.reason)));
    draw_lines(ui, "Limit:", &threshold_lines(&check.thresholds));
    let exact = evidence_lines(&check.outcome.evidence);
    if ui.button("Copy exact evidence").clicked() {
        ui.ctx().copy_text(exact.join("\n"));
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
