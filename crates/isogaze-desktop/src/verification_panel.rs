use std::{path::PathBuf, sync::Arc};

use eframe::egui;

use crate::convergence_assistant::{ConvergenceAssistantAction, draw_compact_repair_summary};
use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Icon, Metrics, Palette, ReviewCell,
    emphasis_label, focus_ring, paint_icon, review_table,
};
use crate::structural_outputs::{StructuralOutputAction, draw_full_summary};
use isogaze_core::Association;
use isogaze_pipeline::{Diagnosis, GeneralEvidence, RepairRecord, ResultCurrency, ResultStanding};
use isogaze_verify::{Evidence, ReportCheck, ResultKind, Verdict, VerificationReport};
use serde_json::Value;

use crate::review_text::{
    Tone, clean, compact_number, currency_notice, evidence_identity, json_text, number,
    readable_name, short_verdict, verdict_status, with_unit,
};

#[derive(Debug, Clone, PartialEq)]
pub enum VerificationPanelAction {
    None,
    Refresh(PathBuf),
    LocatePoint { position: [f64; 3], label: String },
    SelectField(Association, String),
    OpenConvergenceAssistant,
}

#[derive(Debug, Clone, Default)]
pub struct VerificationPanelState {
    pub project_path: Option<PathBuf>,
    pub shown: Option<ShownReport>,
    pub loading: bool,
    pub rechecking: bool,
    pub selected_check: usize,
    pub repairs: Vec<RepairRecord>,
    pub active_stop: Option<Diagnosis>,
    pub structural_evidence: Option<Arc<GeneralEvidence>>,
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
        let same_project = self.project_path.as_ref() == Some(&project_path);
        let repairs = if same_project {
            std::mem::take(&mut self.repairs)
        } else {
            Vec::new()
        };
        let active_stop = if same_project {
            self.active_stop.take()
        } else {
            None
        };
        let structural_evidence = if same_project {
            self.structural_evidence.clone()
        } else {
            None
        };
        *self = Self {
            project_path: Some(project_path),
            shown: Some(ShownReport { report, currency }),
            repairs,
            active_stop,
            structural_evidence,
            ..Self::default()
        };
    }

    pub fn set_convergence_context(
        &mut self,
        repairs: Vec<RepairRecord>,
        active_stop: Option<Diagnosis>,
    ) {
        self.repairs = repairs;
        self.active_stop = active_stop;
    }

    pub fn set_structural_evidence(&mut self, evidence: Option<Arc<GeneralEvidence>>) {
        self.structural_evidence = evidence;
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
            let text = if self.rechecking {
                "The project changed. Checking the verification result again."
            } else {
                "Reading verification report."
            };
            crate::design::checking_notice(ui, text);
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
                    draw_report(ui, ctx, report, &shown.currency, &mut self.selected_check);
                    if !self.repairs.is_empty() || self.active_stop.is_some() {
                        ui.add_space(Metrics::GAP);
                        if let ConvergenceAssistantAction::LocatePoint { position, label } =
                            draw_compact_repair_summary(
                                ui,
                                ctx,
                                &self.repairs,
                                self.active_stop.as_ref(),
                            )
                        {
                            action = VerificationPanelAction::LocatePoint { position, label };
                        }
                        if (Control {
                            label: "Open Convergence Assistant",
                            state: ControlState::Ready,
                        })
                        .show_kind(ui, Palette::for_ui(ui), ControlKind::Quiet)
                        .clicked()
                        {
                            action = VerificationPanelAction::OpenConvergenceAssistant;
                        }
                    }
                    if let Some(evidence) = &self.structural_evidence {
                        ui.separator();
                        let standing = ResultStanding::of_report(report);
                        match draw_full_summary(ui, evidence, &standing.outputs, None) {
                            StructuralOutputAction::None => {}
                            StructuralOutputAction::LocatePoint { position, label } => {
                                action = VerificationPanelAction::LocatePoint { position, label };
                            }
                            StructuralOutputAction::SelectField(assoc, name) => {
                                action = VerificationPanelAction::SelectField(assoc, name);
                            }
                        }
                    }
                }
                Err(error) => {
                    if let Some(notice) = currency_notice(&shown.currency) {
                        ui.colored_label(notice.tone.color_for(ui), notice.text);
                    }
                    ui.colored_label(
                        Tone::Bad.color_for(ui),
                        format!("[NO REPORT] {}", clean(error)),
                    );
                    if !self.repairs.is_empty() || self.active_stop.is_some() {
                        ui.add_space(Metrics::GAP);
                        if let ConvergenceAssistantAction::LocatePoint { position, label } =
                            draw_compact_repair_summary(
                                ui,
                                ctx,
                                &self.repairs,
                                self.active_stop.as_ref(),
                            )
                        {
                            action = VerificationPanelAction::LocatePoint { position, label };
                        }
                        if (Control {
                            label: "Open Convergence Assistant",
                            state: ControlState::Ready,
                        })
                        .show_kind(ui, Palette::for_ui(ui), ControlKind::Secondary)
                        .clicked()
                        {
                            action = VerificationPanelAction::OpenConvergenceAssistant;
                        }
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
    let palette = Palette::for_ui(ui);
    let (summary_headline, summary_detail) = report_summary_sentence(report, currency);
    let overall_icon = match (currency, report.verdict) {
        (ResultCurrency::Current, Verdict::Pass) => Icon::Check,
        (ResultCurrency::Current, Verdict::Fail) => Icon::Error,
        (ResultCurrency::Current, Verdict::Warn) | (ResultCurrency::OutOfDate(_), _) => {
            Icon::Warning
        }
        _ => Icon::Info,
    };
    egui::Frame::new()
        .fill(palette.chassis)
        .corner_radius(Metrics::CORNER)
        .inner_margin(Metrics::PANEL_INSET)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                paint_icon(
                    ui.painter(),
                    icon_rect,
                    overall_icon,
                    overall.tone.color_for(ui),
                );
                let label = ui.colored_label(
                    overall.tone.color_for(ui),
                    egui::RichText::new(&summary_headline).size(Metrics::SECTION),
                );
                ctx.accesskit_node_builder(label.id, |node| {
                    node.set_label(format!("Overall verification verdict: {}", overall.text));
                });
            });
            if let Some(detail) = &summary_detail {
                ui.label(egui::RichText::new(detail).small().color(palette.secondary));
            }
            if let Some(notice) = currency_notice(currency) {
                let description = notice
                    .text
                    .split_once("] ")
                    .map_or(notice.text.as_str(), |(_, text)| text);
                ui.label(
                    egui::RichText::new(description)
                        .small()
                        .color(palette.secondary),
                );
            }
        });
    crate::capability_panel::draw_standing(
        ui,
        &isogaze_pipeline::ResultStanding::of_report(report),
    );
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
            let (value, limit, unit, limit_detail) =
                if let Some((measurement, limit, direction)) = pair {
                    let (value, bound) = display_pair(measurement.value.unwrap_or(limit), limit);
                    (
                        value,
                        format!("{} {bound}", direction.mark()),
                        clean(&measurement.unit),
                        format!(
                            "{} {} {}\n{}",
                            direction.mark(),
                            number(limit),
                            clean(&measurement.unit),
                            limits.join("\n")
                        ),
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
                            let limit = &limits[0];
                            let mut label: String = limit.chars().take(40).collect();
                            if label.len() < limit.len() {
                                label.push('…');
                            }
                            label
                        } else {
                            format!("{} limits", limits.len())
                        },
                        "—".into(),
                        limits.join("\n"),
                    )
                };
            let value =
                ReviewCell::text(value).detail(evidence_lines(&check.outcome.evidence).join("\n"));
            let reason = clean(&check.outcome.reason);
            let summary: String = reason.chars().take(113).collect();
            let summary = if reason.starts_with(&summary) && summary.len() < reason.len() {
                format!("{summary}… · more")
            } else {
                summary
            };
            let status = verdict_status(check.outcome.verdict, currency);
            [
                ReviewCell::text(readable_name(&check.id))
                    .detail(check_accessible_label(check, currency))
                    .emphasis(),
                value,
                ReviewCell::text(limit).detail(limit_detail),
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
        draw_check_list(ui, ctx, report, currency, selected_check, palette);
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

fn report_summary_sentence(
    report: &VerificationReport,
    currency: &ResultCurrency,
) -> (String, Option<String>) {
    let failed: Vec<String> = report
        .checks
        .iter()
        .filter(|check| check.outcome.verdict == Verdict::Fail)
        .map(|check| readable_name(&check.id))
        .collect();
    let warned: Vec<String> = report
        .checks
        .iter()
        .filter(|check| check.outcome.verdict == Verdict::Warn)
        .map(|check| readable_name(&check.id))
        .collect();
    let named_issues = || {
        let mut names = failed.clone();
        names.extend(warned.iter().cloned());
        (!names.is_empty()).then(|| names.join(", "))
    };
    match currency {
        ResultCurrency::Current => match report.verdict {
            Verdict::Pass => ("Checked, all checks passed".to_owned(), None),
            Verdict::Fail => {
                let f = failed.len().max(1);
                let headline = if warned.is_empty() {
                    format!("Checked, with {f} {}", plural(f, "failure", "failures"))
                } else {
                    let w = warned.len();
                    format!(
                        "Checked, with {f} {} and {w} {}",
                        plural(f, "failure", "failures"),
                        plural(w, "warning", "warnings")
                    )
                };
                (headline, named_issues())
            }
            Verdict::Warn => {
                let w = warned.len().max(1);
                (
                    format!("Checked, with {w} {}", plural(w, "warning", "warnings")),
                    named_issues(),
                )
            }
            Verdict::NotApplicable => ("Checked, no checks apply".to_owned(), None),
        },
        ResultCurrency::OutOfDate(_) => ("Out of date".to_owned(), named_issues()),
        ResultCurrency::Unknown(_) => ("Not confirmed".to_owned(), named_issues()),
        ResultCurrency::NoPipeline => ("Not checked".to_owned(), named_issues()),
    }
}

fn plural<'a>(count: usize, singular: &'a str, plural: &'a str) -> &'a str {
    if count == 1 { singular } else { plural }
}

fn verdict_word(verdict: Verdict, currency: &ResultCurrency) -> String {
    let base = match verdict {
        Verdict::Pass => "Pass",
        Verdict::Warn => "Warning",
        Verdict::Fail => "Fail",
        Verdict::NotApplicable => "Not applicable",
    };
    match currency {
        ResultCurrency::Current => base.to_owned(),
        ResultCurrency::OutOfDate(_) => format!("Earlier: {base}"),
        ResultCurrency::Unknown(_) => format!("Unconfirmed: {base}"),
        ResultCurrency::NoPipeline => format!("Stored: {base}"),
    }
}

fn verdict_icon(verdict: Verdict) -> Icon {
    match verdict {
        Verdict::Pass => Icon::Check,
        Verdict::Warn => Icon::Warning,
        Verdict::Fail => Icon::Error,
        Verdict::NotApplicable => Icon::Info,
    }
}

fn draw_check_list(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    report: &VerificationReport,
    currency: &ResultCurrency,
    selected_check: &mut usize,
    palette: Palette,
) {
    let mut active: Vec<usize> = report
        .checks
        .iter()
        .enumerate()
        .filter(|(_, check)| check.outcome.verdict != Verdict::NotApplicable)
        .map(|(index, _)| index)
        .collect();
    active.sort_by_key(|&index| match report.checks[index].outcome.verdict {
        Verdict::Fail => 0_u8,
        Verdict::Warn => 1,
        Verdict::Pass => 2,
        Verdict::NotApplicable => 3,
    });
    let not_applicable: Vec<usize> = report
        .checks
        .iter()
        .enumerate()
        .filter(|(_, check)| check.outcome.verdict == Verdict::NotApplicable)
        .map(|(index, _)| index)
        .collect();

    ui.strong("Checks");
    for index in active {
        draw_check_row(
            ui,
            ctx,
            &report.checks[index],
            index,
            currency,
            selected_check,
            palette,
        );
    }
    if !not_applicable.is_empty() {
        ui.add_space(Metrics::UNIT);
        egui::CollapsingHeader::new(format!("Not applicable ({})", not_applicable.len()))
            .id_salt("verification_not_applicable_group")
            .show(ui, |ui| {
                for index in not_applicable {
                    draw_check_row(
                        ui,
                        ctx,
                        &report.checks[index],
                        index,
                        currency,
                        selected_check,
                        palette,
                    );
                }
            });
    }
}

fn draw_check_row(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    check: &ReportCheck,
    index: usize,
    currency: &ResultCurrency,
    selected_check: &mut usize,
    palette: Palette,
) {
    let is_selected = *selected_check == index;
    let status = verdict_status(check.outcome.verdict, currency);
    let badge_color = status.tone.color_for(ui);
    let badge_text = verdict_word(check.outcome.verdict, currency);
    let name = readable_name(&check.id);
    let reason = clean(&check.outcome.reason);
    let avail_w = ui.available_width().max(140.0);

    let body_font = egui::TextStyle::Body.resolve(ui.style());
    let small_font = egui::TextStyle::Small.resolve(ui.style());
    let badge_galley = ui
        .painter()
        .layout_no_wrap(badge_text, small_font.clone(), badge_color);
    let badge_block_w = 13.0 + 4.0 + badge_galley.size().x;
    let name_max_w = (avail_w - 20.0 - badge_block_w - 8.0).max(40.0);
    let name_galley = ui
        .painter()
        .layout(name, body_font, palette.ink, name_max_w);
    let reason_galley = ui.painter().layout(
        reason,
        small_font,
        palette.secondary,
        (avail_w - 20.0).max(40.0),
    );
    let top_h = name_galley.size().y.max(badge_galley.size().y).max(16.0);
    let total_h = (8.0 + top_h + 4.0 + reason_galley.size().y + 8.0).max(44.0);

    let (rect, resp) = ui.allocate_exact_size(egui::vec2(avail_w, total_h), egui::Sense::click());
    let fill = if is_selected {
        palette.selected
    } else if resp.hovered() {
        palette.hover
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, Metrics::CORNER, fill);
    }
    if is_selected {
        ui.painter().vline(
            rect.left() + 1.0,
            rect.y_range(),
            egui::Stroke::new(2.0, palette.accent),
        );
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(Metrics::DIVIDER, palette.divider),
    );

    let top_y = rect.top() + 8.0;
    ui.painter().galley(
        egui::pos2(rect.left() + 10.0, top_y),
        name_galley,
        palette.ink,
    );
    let badge_x = rect.right() - 10.0 - badge_galley.size().x;
    let icon_rect = egui::Rect::from_center_size(
        egui::pos2(badge_x - 4.0 - 6.5, top_y + top_h * 0.5),
        egui::vec2(13.0, 13.0),
    );
    paint_icon(
        ui.painter(),
        icon_rect,
        verdict_icon(check.outcome.verdict),
        badge_color,
    );
    ui.painter().galley(
        egui::pos2(badge_x, top_y + (top_h - badge_galley.size().y) * 0.5),
        badge_galley,
        badge_color,
    );
    ui.painter().galley(
        egui::pos2(rect.left() + 10.0, top_y + top_h + 4.0),
        reason_galley,
        palette.secondary,
    );

    let accessible = check_accessible_label(check, currency);
    ctx.accesskit_node_builder(resp.id, |node| {
        node.set_label(accessible);
    });
    focus_ring(ui, &resp, palette);
    if resp.clicked() {
        *selected_check = index;
    }

    if is_selected {
        egui::Frame::new()
            .fill(palette.field)
            .stroke(egui::Stroke::new(1.0, palette.divider))
            .corner_radius(Metrics::CORNER)
            .inner_margin(egui::Margin::same(8))
            .show(ui, |ui| {
                ui.set_min_width((avail_w - 18.0).max(100.0));
                draw_check_evidence(ui, check);
            });
        ui.add_space(Metrics::UNIT);
    }
}

#[derive(Clone, Copy)]
enum LimitDirection {
    AtMost,
    AtLeast,
}

impl LimitDirection {
    fn mark(self) -> &'static str {
        match self {
            Self::AtMost => "≤",
            Self::AtLeast => "≥",
        }
    }

    fn accepts(self, measurement: f64, limit: f64) -> bool {
        match self {
            Self::AtMost => measurement <= limit,
            Self::AtLeast => measurement >= limit,
        }
    }
}

enum LimitSource {
    Evidence(&'static str),
    Threshold(&'static str),
    ScalarThreshold,
}

enum CheckSummary {
    Count,
    Pair(&'static str, LimitSource, LimitDirection),
}

fn summary_policy(id: &str, version: u32) -> Option<CheckSummary> {
    use CheckSummary::{Count, Pair};
    use LimitDirection::{AtLeast, AtMost};
    use LimitSource::{Evidence, ScalarThreshold, Threshold};
    Some(match (id, version) {
        ("fea.convergence", 3) => Pair(
            "equilibrium_residual_norm",
            Evidence("allowed_residual_norm"),
            AtMost,
        ),
        ("fea.force-balance", 2) => {
            Pair("net_force_norm", Evidence("allowed_net_force_norm"), AtMost)
        }
        ("fea.physical-bounds", 1) => Pair(
            "displacement_to_length",
            Threshold("maximum_displacement_ratio"),
            AtMost,
        ),
        ("fea.mesh-quality", 1) => Pair(
            "minimum_scaled_jacobian",
            Threshold("minimum_scaled_jacobian"),
            AtLeast,
        ),
        ("fea.reference-comparison", 3) | ("cfd.reference-comparison", 1) => {
            Pair("absolute_error", Evidence("allowed_error"), AtMost)
        }
        ("contact.pair-forces", 1) => Pair("largest_net_force_relative", ScalarThreshold, AtMost),
        ("contact.stabilisation", 1) => {
            Pair("largest_spring_force_relative", ScalarThreshold, AtMost)
        }
        ("contact.missing-pair", 1) => Pair("deepest_overlap_to_element", ScalarThreshold, AtMost),
        ("contact.small-sliding", 1) => Pair("largest_slip_to_element", ScalarThreshold, AtMost),
        ("bolt.preload", 1) => Pair("largest_preload_error", ScalarThreshold, AtMost),
        ("bolt.strength", 1) => Pair("largest_stress_to_strength", ScalarThreshold, AtMost),
        ("bolt.low-preload", 1) => Pair("smallest_preload_to_strength", ScalarThreshold, AtLeast),
        ("hand.estimate-comparison", 1) => Pair("relative_difference", ScalarThreshold, AtMost),
        ("thermal.radiation-screen", 1) => Pair("maximum_temperature", ScalarThreshold, AtMost),
        ("fea.boundary-consistency", 1)
        | ("fea.accuracy-range", 1)
        | ("cfd.residuals", 2)
        | ("cfd.mesh-quality", 2)
        | ("cfd.mass-balance", 2)
        | ("cfd.physical-bounds", 1)
        | ("cfd.boundary-consistency", 1)
        | ("cfd.accuracy-range", 1)
        | ("contact.open-pairs", 1)
        | ("contact.penetration", 1)
        | ("contact.pressure-resolution", 1)
        | ("nonlinear.force-balance", _)
        | ("nonlinear.moment-balance", _)
        | ("nonlinear.element-distortion", _)
        | ("nonlinear.mesh-resolution", _)
        | ("large-displacement.small-strain", _)
        | ("plasticity.curve-range", _)
        | ("plasticity.small-theory", _)
        | ("statics.force-balance", _)
        | ("statics.moment-balance", _)
        | ("statics.node-equilibrium", _)
        | ("statics.small-displacement", _)
        | ("statics.elastic-yield", _)
        | ("frequency.rigid-body-modes", _)
        | ("frequency.effective-mass", _)
        | ("frequency.enough-modes", _)
        | ("frequency.mesh-resolution", _)
        | ("prestressed.preload-equilibrium", _)
        | ("prestressed.critical-speed-margin", _)
        | ("harmonic.modes-cover-range", _)
        | ("harmonic.missing-modes", _)
        | ("harmonic.mesh-resolution", _)
        | ("harmonic.damping-source", _)
        | ("harmonic.small-amplitude", _)
        | ("transient.time-step", _)
        | ("transient.damping-source", _)
        | ("transient.energy-balance", _)
        | ("transient.modes-cover-range", _)
        | ("transient.small-displacement", _)
        | ("random.modes-cover-range", _)
        | ("random.damping-source", _)
        | ("random.psd-positive", _)
        | ("random.small-amplitude", _)
        | ("spectrum.modes-cover-range", _)
        | ("spectrum.damping-source", _)
        | ("spectrum.effective-mass-fraction", _)
        | ("spectrum.small-amplitude", _)
        | ("fatigue.singular-corner", _)
        | ("fatigue.curve-source", _)
        | ("fatigue.surface-size-source", _)
        | ("fatigue.scatter-reported", _)
        | ("buckling.load-direction", _)
        | ("buckling.movement-before-buckling", _)
        | ("buckling.yield-before-buckling", _)
        | ("buckling.mesh-resolution", _)
        | ("buckling.linear-value-alone", _)
        | ("thermal.positive-temperature", _)
        | ("thermal.energy-balance", _)
        | ("thermal.material-temperature", _)
        | ("thermal.final-time", _)
        | ("thermal.mechanical-balance", _)
        | ("thermal.reference-temperature", _)
        | ("material.elastic-stability", _)
        | ("creep.time-resolution", _)
        | ("hyperelastic.stability", _)
        | ("user-material.sandbox", _)
        | ("collapse.bracket", _)
        | ("collapse.imperfection", _)
        | ("joints.cut-force", _)
        | ("joints.equilibrium", _)
        | ("sections.support-reaction", _)
        | ("sections.section-match", _)
        | ("hand.axial-bar", _)
        | ("analysis.solver-finished", _)
        | ("analysis.mesh-quality", _)
        | ("analysis.expected-values", _) => Count,
        _ => return None,
    })
}

fn summary_measurement(check: &ReportCheck) -> Option<(&Evidence, f64, LimitDirection)> {
    let CheckSummary::Pair(quantity, source, direction) = summary_policy(&check.id, check.version)?
    else {
        return None;
    };
    let find = |quantity| {
        check
            .outcome
            .evidence
            .iter()
            .find(|item| item.quantity == quantity)
    };
    let measurement = find(quantity)?;
    let value = measurement.value.filter(|value| value.is_finite())?;
    let limit = match source {
        LimitSource::Evidence(quantity) => {
            let limit = find(quantity)?;
            if limit.unit != measurement.unit {
                return None;
            }
            limit.value?
        }
        LimitSource::Threshold(key) => {
            if measurement.unit != "1" {
                return None;
            }
            check.thresholds.get(key)?.as_f64()?
        }
        LimitSource::ScalarThreshold => check.thresholds.as_f64()?,
    };
    let matches_verdict = match check.outcome.verdict {
        isogaze_verify::Verdict::Pass => direction.accepts(value, limit),
        isogaze_verify::Verdict::Fail => !direction.accepts(value, limit),
        _ => false,
    };
    (limit.is_finite() && matches_verdict).then_some((measurement, limit, direction))
}

fn display_pair(value: f64, limit: f64) -> (String, String) {
    let value_label = compact_number(value, &[limit]);
    let shown_value = value_label.parse().unwrap_or(value);
    let limit_label = compact_number(limit, &[value, shown_value]);
    (value_label, limit_label)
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
    let thresholds = numeric_limits(&check.thresholds);
    let rows: Vec<_> = check
        .outcome
        .evidence
        .iter()
        .map(|item| {
            let limits: Vec<_> = thresholds
                .iter()
                .copied()
                .chain(
                    check
                        .outcome
                        .evidence
                        .iter()
                        .filter(|other| other.unit == item.unit)
                        .filter_map(|other| other.value)
                        .filter(|other| Some(*other) != item.value),
                )
                .collect();
            let full = item.value.map_or_else(|| "Unavailable".into(), number);
            [
                ReviewCell::text(evidence_identity(&item.quantity)).detail(clean(&item.quantity)),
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
            label: "Value",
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
        ResultKind::Analysis(capability) => capability.title(),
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
    fn compact_bounds_never_make_an_unequal_pair_look_equal() {
        for (value, limit) in [
            (0.9999999999, 1.0),
            (1.0000000001, 1.0),
            (0.001, 0.0009999999999999992),
        ] {
            let (shown_value, shown_limit) = display_pair(value, limit);
            let shown_value = shown_value.parse::<f64>().unwrap();
            let shown_limit = shown_limit.parse::<f64>().unwrap();
            assert_eq!(
                value.partial_cmp(&limit),
                shown_value.partial_cmp(&shown_limit)
            );
        }
        assert_eq!(
            display_pair(1.7642577372983763e-6, 0.0009999999999999992),
            ("1.76426e-6".into(), "0.001".into())
        );
    }

    #[test]
    fn both_solvers_have_an_explicit_policy_for_every_check_and_version() {
        use isogaze_verify::*;
        let mut kinds_seen = [false; 2];
        for line in include_str!("../../../fixtures/phase-06/verification.jsonl").lines() {
            let fixture: Value = serde_json::from_str(line).unwrap();
            let Ok(inputs) =
                serde_json::from_value::<VerificationInputs>(fixture["inputs"].clone())
            else {
                continue;
            };
            let reference = ReferenceTolerance {
                absolute: 1e-12,
                relative: 0.03,
            };
            let (kind, thresholds) = match &inputs {
                VerificationInputs::SimpleFoamLaminarDuct(_) => (
                    0,
                    VerificationThresholds::SimpleFoamLaminarDuct(CfdThresholds {
                        convergence: CfdConvergence {
                            initial_residual_max: [("p".into(), 1e-5)].into(),
                            monitor_relative_span_max: [("volume_flow".into(), 0.001)].into(),
                            monitor_window: 3,
                        },
                        mesh: CfdMeshLimits {
                            minimum_volume_m3: 0.0,
                            maximum_non_orthogonality_deg: 65.0,
                            maximum_skewness: 4.0,
                            maximum_aspect_ratio: 10.0,
                        },
                        conservation: MassBalanceTolerance {
                            declared_inflow_kg_s: 1.0,
                            relative: 1e-6,
                        },
                        bounds: CfdBounds {
                            absolute_pressure_max_pa: None,
                            temperature_max_k: None,
                            velocity_max_m_s: None,
                        },
                        reference,
                    }),
                ),
                VerificationInputs::CalculixLinearCantilever(_) => (
                    1,
                    VerificationThresholds::CalculixLinearCantilever(FeaThresholds {
                        convergence: FeaConvergence {
                            residual_to_load_max: 1e-5,
                        },
                        mesh: FeaMeshLimits {
                            minimum_scaled_jacobian: 0.2,
                            maximum_aspect_ratio: 20.0,
                            maximum_distortion: 0.5,
                        },
                        conservation: ForceBalanceTolerance { relative: 1e-4 },
                        bounds: FeaBounds {
                            maximum_displacement_ratio: 0.01,
                        },
                        reference,
                    }),
                ),
            };
            let request = VerificationRequest {
                inputs,
                thresholds,
                result: ResultIdentity {
                    id: "summary-fixture".into(),
                    source_sha256: "0".repeat(64),
                    source_generation: 1,
                    supporting_sha256: Default::default(),
                },
                provenance: SolverProvenance {
                    case_id: "fixture".into(),
                    solver_version: "fixture".into(),
                },
            };
            let report = request.run().unwrap();
            kinds_seen[kind] = true;
            for check in report.checks {
                assert!(
                    summary_policy(&check.id, check.version).is_some(),
                    "new verification check {} v{} needs a summary policy",
                    check.id,
                    check.version
                );
                if let Some((evidence, threshold, direction)) = summary_measurement(&check) {
                    let full_value = evidence.value.unwrap();
                    let (shown_value, shown_threshold) = display_pair(full_value, threshold);
                    assert_eq!(
                        direction.accepts(
                            shown_value.parse().unwrap(),
                            shown_threshold.parse().unwrap()
                        ),
                        check.outcome.verdict == Verdict::Pass,
                        "{}",
                        check.id
                    );
                }
            }
        }
        assert_eq!(kinds_seen, [true, true]);
    }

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
