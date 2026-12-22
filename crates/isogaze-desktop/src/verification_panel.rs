use std::path::PathBuf;

use eframe::egui;
use isogaze_pipeline::ResultCurrency;
use isogaze_verify::{Evidence, ReportCheck, ResultKind, Verdict, VerificationReport};
use serde_json::Value;

const MAX_DISPLAY_TEXT: usize = 240;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerificationPanelAction {
    None,
    Refresh(PathBuf),
}

#[derive(Debug, Clone)]
pub struct VerificationPanelState {
    pub project_path: Option<PathBuf>,
    pub report: Option<VerificationReport>,
    pub error: Option<String>,
    pub unfinished_run: bool,
    pub currency: ResultCurrency,
    pub loading: bool,
    pub selected_check: usize,
}

impl Default for VerificationPanelState {
    fn default() -> Self {
        Self {
            project_path: None,
            report: None,
            error: None,
            unfinished_run: false,
            currency: ResultCurrency::NoPipeline,
            loading: false,
            selected_check: 0,
        }
    }
}

impl VerificationPanelState {
    pub fn set_loading(&mut self, path: PathBuf) {
        self.project_path = Some(path);
        self.loading = true;
        self.error = None;
    }

    pub fn apply_report(
        &mut self,
        project_path: PathBuf,
        report: Result<VerificationReport, String>,
        unfinished_run: bool,
        currency: ResultCurrency,
    ) {
        self.project_path = Some(project_path);
        self.unfinished_run = unfinished_run;
        self.currency = currency;
        self.loading = false;
        match report {
            Ok(r) => {
                self.report = Some(r);
                self.error = None;
            }
            Err(err) => {
                self.report = None;
                self.error = Some(sanitize_text(&err));
            }
        }
        self.selected_check = 0;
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
        }

        if self.unfinished_run {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 70),
                "[UNFINISHED] The last pipeline run did not finish, so no current report is available.",
            );
        }

        if let Some(err) = &self.error {
            if !self.unfinished_run {
                ui.colored_label(
                    egui::Color32::from_rgb(240, 100, 100),
                    format!("[UNAVAILABLE] {}", sanitize_text(err)),
                );
            }
            return action;
        }

        let Some(report) = &self.report else {
            ui.weak("Open a verified project to inspect its Phase 06 verification checks.");
            return action;
        };

        let is_current = !self.unfinished_run && self.currency.is_current();
        match &self.currency {
            ResultCurrency::OutOfDate(reason) => {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 70),
                    format!(
                        "[OUT OF DATE] {} — the report below is from an earlier run.",
                        sanitize_text(reason)
                    ),
                );
            }
            ResultCurrency::Unknown(reason) => {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 190, 70),
                    format!(
                        "[CURRENCY UNKNOWN] {} — the report below is from an earlier run.",
                        sanitize_text(reason)
                    ),
                );
            }
            ResultCurrency::Current | ResultCurrency::NoPipeline => {}
        }

        let (overall_badge, verdict_color) = verdict_badge(report.verdict);
        ui.horizontal(|ui| {
            let (display_verdict, display_color) = if !is_current {
                let tag = match &self.currency {
                    ResultCurrency::Unknown(_) => "CURRENCY UNKNOWN - PRIOR",
                    _ => "OUT OF DATE - PRIOR",
                };
                (
                    format!("[{tag}: {overall_badge}]"),
                    egui::Color32::from_rgb(245, 190, 70),
                )
            } else {
                (overall_badge.to_string(), verdict_color)
            };
            let banner =
                ui.colored_label(display_color, format!("Overall Verdict: {display_verdict}"));
            ctx.accesskit_node_builder(banner.id, |node| {
                node.set_label(format!("Overall verification verdict: {display_verdict}"));
            });
            ui.weak(format!("Kind: {}", result_kind_label(report.kind)));
        });

        ui.horizontal_wrapped(|ui| {
            ui.weak(format!(
                "Case: {}",
                sanitize_text(&report.provenance.case_id)
            ));
            ui.weak("·");
            ui.weak(format!(
                "Solver: {}",
                sanitize_text(&report.provenance.solver_version)
            ));
            ui.weak("·");
            let sha_prefix: String = report.result.source_sha256.chars().take(12).collect();
            ui.weak(format!("Source SHA: {sha_prefix}"));
        });

        if let Some(override_info) = &report.mesh_quality_override {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 70),
                format!(
                    "[OVERRIDE] Mesh accepted by {} at {}: {}",
                    sanitize_text(&override_info.engineer),
                    sanitize_text(&override_info.recorded_at),
                    sanitize_text(&override_info.reason),
                ),
            );
        }

        ui.separator();

        egui::ScrollArea::both()
            .id_salt("verification_checks_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if ui.available_width() >= 540.0 {
                    egui::Grid::new("verification_checks_grid")
                        .num_columns(5)
                        .striped(true)
                        .spacing([8.0, 6.0])
                        .show(ui, |ui| {
                            ui.strong("Check");
                            ui.strong("Verdict");
                            ui.strong("Value & Units");
                            ui.strong("Limit");
                            ui.strong("Reason");
                            ui.end_row();

                            for (idx, check) in report.checks.iter().enumerate() {
                                let selected = self.selected_check == idx;
                                let (display_badge, display_color) =
                                    qualified_check_verdict(check.outcome.verdict, is_current);
                                let values_text = format_evidence_lines(&check.outcome.evidence);
                                let limit_text = format_thresholds_summary(&check.thresholds);
                                let reason_text = sanitize_text(&check.outcome.reason);

                                let row = ui.selectable_label(
                                    selected,
                                    format!("{} (v{})", sanitize_text(&check.id), check.version),
                                );
                                ctx.accesskit_node_builder(row.id, |node| {
                                    node.set_label(check_accessible_label(
                                        check,
                                        &values_text,
                                        &limit_text,
                                        is_current,
                                    ));
                                });
                                if row.clicked() {
                                    self.selected_check = idx;
                                }

                                ui.colored_label(display_color, display_badge);
                                ui.vertical(|ui| {
                                    ui.set_max_width(160.0);
                                    ui.add(egui::Label::new(values_text).wrap());
                                });
                                ui.vertical(|ui| {
                                    ui.set_max_width(110.0);
                                    ui.add(egui::Label::new(limit_text).wrap());
                                });
                                ui.vertical(|ui| {
                                    ui.set_max_width(160.0);
                                    ui.add(egui::Label::new(reason_text).wrap());
                                });
                                ui.end_row();
                            }
                        });
                } else {
                    for (idx, check) in report.checks.iter().enumerate() {
                        let selected = self.selected_check == idx;
                        let (display_badge, display_color) =
                            qualified_check_verdict(check.outcome.verdict, is_current);
                        let values_text = format_evidence_lines(&check.outcome.evidence);
                        let limit_text = format_thresholds_summary(&check.thresholds);
                        let reason_text = sanitize_text(&check.outcome.reason);

                        ui.horizontal_wrapped(|ui| {
                            ui.strong("Check:");
                            let row = ui.selectable_label(
                                selected,
                                format!("{} (v{})", sanitize_text(&check.id), check.version),
                            );
                            ctx.accesskit_node_builder(row.id, |node| {
                                node.set_label(check_accessible_label(
                                    check,
                                    &values_text,
                                    &limit_text,
                                    is_current,
                                ));
                            });
                            if row.clicked() {
                                self.selected_check = idx;
                            }
                            ui.strong("Verdict:");
                            ui.colored_label(display_color, display_badge);
                        });
                        ui.add(egui::Label::new(format!("Value & Units: {values_text}")).wrap());
                        ui.add(egui::Label::new(format!("Limit: {limit_text}")).wrap());
                        ui.add(egui::Label::new(format!("Reason: {reason_text}")).wrap());
                        ui.separator();
                    }
                }

                if !report.coverage.limitations.is_empty() {
                    ui.separator();
                    ui.strong("Coverage & Limitations");
                    for lim in report.coverage.limitations.iter().take(16) {
                        ui.weak(format!("• {}", sanitize_text(lim)));
                    }
                    if report.coverage.limitations.len() > 16 {
                        let extra = report.coverage.limitations.len() - 16;
                        ui.weak(format!("... and {extra} more limitations"));
                    }
                }
            });

        action
    }
}

pub fn verdict_badge(verdict: Verdict) -> (&'static str, egui::Color32) {
    match verdict {
        Verdict::Pass => ("[PASS] Pass", egui::Color32::from_rgb(95, 200, 130)),
        Verdict::Warn => ("[WARN] Warning", egui::Color32::from_rgb(245, 190, 70)),
        Verdict::Fail => ("[FAIL] Fail", egui::Color32::from_rgb(240, 100, 100)),
        Verdict::NotApplicable => (
            "[N/A] Not Applicable",
            egui::Color32::from_rgb(160, 165, 175),
        ),
    }
}

pub fn result_kind_label(kind: ResultKind) -> &'static str {
    match kind {
        ResultKind::SimpleFoamLaminarDuct => "OpenFOAM Laminar Duct",
        ResultKind::CalculixLinearCantilever => "CalculiX Linear Cantilever",
    }
}

pub fn qualified_check_verdict(verdict: Verdict, is_current: bool) -> (String, egui::Color32) {
    let (badge, color) = verdict_badge(verdict);
    if is_current {
        (badge.to_string(), color)
    } else if verdict == Verdict::Pass {
        (
            format!("[PRIOR: {badge}]"),
            egui::Color32::from_rgb(245, 190, 70),
        )
    } else {
        (format!("[PRIOR: {badge}]"), color)
    }
}

pub fn format_evidence_lines(evidence: &[Evidence]) -> String {
    if evidence.is_empty() {
        return "—".to_string();
    }
    let lines: Vec<String> = evidence
        .iter()
        .map(|e| {
            let v = match e.value {
                Some(v) if v.abs() >= 1e4 || (v != 0.0 && v.abs() < 1e-3) => format!("{v:.3e}"),
                Some(v) => format!("{v:.6}"),
                None => "N/A".to_string(),
            };
            let unit = if e.unit.is_empty() {
                "1".to_string()
            } else {
                sanitize_text(&e.unit)
            };
            format!("{}={v} {unit}", sanitize_text(&e.quantity))
        })
        .collect();
    lines.join("\n")
}

pub fn format_thresholds_summary(thresholds: &Value) -> String {
    match thresholds {
        Value::Null => "—".to_string(),
        Value::Object(map) if map.is_empty() => "—".to_string(),
        Value::Object(map) => {
            let parts: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}={}", sanitize_text(k), format_json_scalar(v)))
                .collect();
            sanitize_text(&parts.join(", "))
        }
        other => format_json_scalar(other),
    }
}

fn format_json_scalar(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if f.abs() >= 1e4 || (f != 0.0 && f.abs() < 1e-3) {
                    format!("{f:.3e}")
                } else {
                    format!("{f}")
                }
            } else {
                n.to_string()
            }
        }
        Value::String(s) => sanitize_text(s),
        Value::Array(arr) => {
            if arr.len() <= 4
                && arr.iter().all(|item| {
                    matches!(
                        item,
                        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_)
                    )
                })
            {
                let items: Vec<String> = arr.iter().map(format_json_scalar).collect();
                format!("[{}]", items.join(", "))
            } else {
                format!("[{} items]", arr.len())
            }
        }
        Value::Object(obj) => format!("{{{} fields}}", obj.len()),
    }
}

pub fn check_accessible_label(
    check: &ReportCheck,
    values: &str,
    limit: &str,
    is_current: bool,
) -> String {
    let (badge, _) = qualified_check_verdict(check.outcome.verdict, is_current);
    format!(
        "Check {}, {}, value {}, limit {}, reason {}",
        sanitize_text(&check.id),
        badge,
        values,
        limit,
        sanitize_text(&check.outcome.reason)
    )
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
    let total = cleaned.chars().count();
    if total > MAX_DISPLAY_TEXT {
        let mut out: String = cleaned.chars().take(MAX_DISPLAY_TEXT).collect();
        out.push_str(&format!(
            "... [truncated: showing {MAX_DISPLAY_TEXT} of {total} chars]"
        ));
        out
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warnings_and_failures_have_non_color_signals_distinct_from_pass() {
        let (pass_txt, pass_col) = verdict_badge(Verdict::Pass);
        let (warn_txt, warn_col) = verdict_badge(Verdict::Warn);
        let (fail_txt, fail_col) = verdict_badge(Verdict::Fail);
        let (na_txt, _) = verdict_badge(Verdict::NotApplicable);

        assert!(pass_txt.contains("[PASS]"));
        assert!(warn_txt.contains("[WARN]"));
        assert!(fail_txt.contains("[FAIL]"));
        assert!(na_txt.contains("[N/A]"));
        assert_ne!(pass_txt, warn_txt);
        assert_ne!(pass_txt, fail_txt);
        assert_ne!(warn_txt, fail_txt);
        assert_ne!(pass_col, warn_col);
        assert_ne!(pass_col, fail_col);
    }

    #[test]
    fn untrusted_text_is_bounded_and_sanitized() {
        let dirty = format!("ok\n\x1b[31m{}", "x".repeat(400));
        let clean = sanitize_text(&dirty);
        assert!(clean.contains("truncated"));
        assert!(!clean.contains('\n'));
        assert!(!clean.contains('\x1b'));
    }
}
