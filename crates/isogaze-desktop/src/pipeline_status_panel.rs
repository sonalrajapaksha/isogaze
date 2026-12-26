use std::path::PathBuf;

use eframe::egui;

use crate::design::{
    CellKind, Column, Control, ControlKind, ControlState, Icon, Metrics, Palette, ReviewCell,
    emphasis_label, paint_icon, review_table,
};
use isogaze_pipeline::{
    ProjectInspection, ResultCurrency, StageEntryStatus, StageInspectionState, StageName,
};

use crate::solve_resources::{ResourceEditor, SaveResources};

use crate::review_text::{Tone, capitalize_reason, clean, currency_notice, stage_status};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineStatusAction {
    None,
    Refresh(PathBuf),
    SaveResources(PathBuf, SaveResources),
    OpenConvergenceAssistant,
}

#[derive(Debug, Clone, Default)]
pub struct PipelineStatusState {
    pub project_path: Option<PathBuf>,
    pub inspection: Option<Result<ProjectInspection, String>>,
    pub loading: bool,
    pub rechecking: bool,
    pub selected_stage: usize,
    pub(crate) resource_editor: Option<ResourceEditor>,
    pub(crate) saving_resources: bool,
    pub repair_count: usize,
    pub has_convergence_stop: bool,
}

impl PipelineStatusState {
    pub fn set_loading(&mut self, path: PathBuf) {
        self.project_path = Some(path);
        self.inspection = None;
        self.resource_editor = None;
        self.loading = true;
        self.rechecking = false;
        self.saving_resources = false;
        self.repair_count = 0;
        self.has_convergence_stop = false;
    }

    pub fn set_convergence_summary(&mut self, repair_count: usize, has_stop: bool) {
        self.repair_count = repair_count;
        self.has_convergence_stop = has_stop;
    }

    pub fn apply_inspection(
        &mut self,
        project_path: PathBuf,
        inspection: Result<ProjectInspection, String>,
    ) {
        self.project_path = Some(project_path);
        self.inspection = Some(inspection);
        self.loading = false;
        self.rechecking = false;
        self.saving_resources = false;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> PipelineStatusAction {
        let mut action = PipelineStatusAction::None;

        ui.horizontal_wrapped(|ui| {
            emphasis_label(ui, "Pipeline Status", Metrics::HEADING);
            if let Some(path) = &self.project_path {
                let btn = Control {
                    label: "Refresh",
                    state: if self.loading {
                        ControlState::Loading
                    } else {
                        ControlState::Ready
                    },
                }
                .show_kind(ui, Palette::for_ui(ui), ControlKind::Secondary);
                ctx.accesskit_node_builder(btn.id, |node| {
                    node.set_label("Refresh pipeline status");
                });
                if btn.clicked() && !self.loading {
                    action = PipelineStatusAction::Refresh(path.clone());
                }
            }
        });

        let Some(path) = &self.project_path else {
            ui.weak("Open a pipeline project (.isogaze.json) to inspect stage status.");
            return action;
        };
        ui.label(format!("Project: {}", clean(&path.display().to_string())));
        if self.loading {
            let text = if self.rechecking {
                "The project changed. Checking the stored stages again."
            } else {
                "Reading the stored stages."
            };
            crate::design::checking_notice(ui, text);
        }
        let inspection = match &self.inspection {
            Some(Ok(inspection)) => inspection,
            Some(Err(error)) => {
                ui.colored_label(Tone::Bad.color_for(ui), format!("[ERROR] {}", clean(error)));
                return action;
            }
            None => return action,
        };

        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("pipeline_status_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let banner = match &inspection.currency {
                    ResultCurrency::Current => ("STAGES MATCH", Tone::Good),
                    ResultCurrency::OutOfDate(_) => ("OUT OF DATE", Tone::Caution),
                    ResultCurrency::Unknown(_) => ("NOT CONFIRMED", Tone::Caution),
                    ResultCurrency::NoPipeline => ("NO PIPELINE", Tone::Neutral),
                };
                egui::Frame::new()
                    .fill(Palette::for_ui(ui).chassis)
                    .inner_margin(Metrics::PANEL_INSET)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(banner.0)
                                .monospace()
                                .size(Metrics::HEADING)
                                .color(banner.1.color_for(ui)),
                        );
                        if let Some(notice) = currency_notice(&inspection.currency) {
                            ui.label(
                                notice
                                    .text
                                    .split_once("] ")
                                    .map_or(notice.text.as_str(), |(_, text)| text),
                            );
                        } else {
                            ui.label("Every stage matches the project as it is now.");
                        }
                    });
                if inspection.currency == ResultCurrency::NoPipeline {
                    return;
                }

                if let Some(editor) = &mut self.resource_editor
                    && let Some(save) = editor.ui(ui, self.saving_resources)
                {
                    action = PipelineStatusAction::SaveResources(path.clone(), save);
                }

                if self.has_convergence_stop || self.repair_count > 0 {
                    let palette = Palette::for_ui(ui);
                    let (icon, color, text) = if self.has_convergence_stop {
                        (
                            Icon::Warning,
                            palette.caution,
                            "Nonlinear convergence stop recorded. Inspect cause and allowed repairs."
                                .to_owned(),
                        )
                    } else {
                        (
                            Icon::Info,
                            palette.accent,
                            format!(
                                "Solve used {} automatic convergence {}.",
                                self.repair_count,
                                if self.repair_count == 1 {
                                    "repair"
                                } else {
                                    "repairs"
                                }
                            ),
                        )
                    };
                    egui::Frame::new()
                        .fill(palette.chassis)
                        .corner_radius(Metrics::CORNER)
                        .inner_margin(egui::Margin::same(Metrics::GAP as i8))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.horizontal_wrapped(|ui| {
                                let (icon_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(14.0, 14.0),
                                    egui::Sense::hover(),
                                );
                                paint_icon(ui.painter(), icon_rect, icon, color);
                                ui.colored_label(color, text);
                                if (Control {
                                    label: "Open Convergence Assistant",
                                    state: ControlState::Ready,
                                })
                                .show_kind(ui, palette, ControlKind::Secondary)
                                .clicked()
                                {
                                    action = PipelineStatusAction::OpenConvergenceAssistant;
                                }
                            });
                        });
                    ui.add_space(Metrics::UNIT);
                }

                let rows: Vec<_> = inspection
                    .stages
                    .iter()
                    .map(|entry| {
                        let status = stage_status(&entry.state, &inspection.currency);
                        let state = status
                            .text
                            .split_once("] ")
                            .map_or(status.text.as_str(), |(_, text)| text);
                        let signature = entry.signature.as_deref().unwrap_or("None");
                        let reason = stage_reason(entry);
                        let preview = capitalize_reason(reason.as_deref().unwrap_or(""))
                            .chars()
                            .take(85)
                            .collect::<String>();
                        [
                            ReviewCell::text(stage_label(entry.stage)).emphasis(),
                            ReviewCell::text(state).color(status.tone.color_for(ui)),
                            ReviewCell::text(format!("v{}", entry.code_revision)).detail(signature),
                            ReviewCell::text(
                                if matches!(entry.state, StageInspectionState::Completed) {
                                    "Reusable"
                                } else {
                                    "Recheck"
                                },
                            )
                            .detail(reuse_label(&entry.state)),
                            ReviewCell::text(time_label(entry)),
                            ReviewCell::text(preview).detail(
                                reason.unwrap_or_else(|| "No failure reason recorded.".into()),
                            ),
                        ]
                    })
                    .collect();
                let names: Vec<_> = inspection
                    .stages
                    .iter()
                    .map(|entry| stage_accessible_label(entry, &inspection.currency))
                    .collect();
                let columns = [
                    Column {
                        label: "Stage",
                        fraction: 0.9,
                        kind: CellKind::Label,
                    },
                    Column {
                        label: "State",
                        fraction: 1.0,
                        kind: CellKind::Text,
                    },
                    Column {
                        label: "Revision",
                        fraction: 0.7,
                        kind: CellKind::Text,
                    },
                    Column {
                        label: "Reuse",
                        fraction: 0.8,
                        kind: CellKind::Text,
                    },
                    Column {
                        label: "Time",
                        fraction: 0.7,
                        kind: CellKind::Decimal(2),
                    },
                    Column {
                        label: "Reason",
                        fraction: 1.8,
                        kind: CellKind::Text,
                    },
                ];
                if let Some(selected) =
                    review_table(ui, &columns, &rows, Some(&names), Some(self.selected_stage))
                {
                    self.selected_stage = selected;
                }
                if let Some(stage) = inspection.stages.get(self.selected_stage) {
                    ui.separator();
                    emphasis_label(
                        ui,
                        &format!("{} evidence", stage_label(stage.stage)),
                        Metrics::SECTION,
                    );
                    egui::CollapsingHeader::new("Stage details").show(ui, |ui| {
                        ui.label(format!(
                            "Stage store: {}",
                            clean(&inspection.store_path.display().to_string())
                        ));
                        if let Some(signature) = &stage.signature {
                            ui.monospace(format!("Signature: {}", clean(signature)));
                        }
                    });
                    ui.label(format!("Reuse: {}", reuse_label(&stage.state)));
                    if let Some(reason) = stage_reason(stage) {
                        ui.label(capitalize_reason(&reason));
                    }
                }
            });

        action
    }
}

pub fn stage_label(stage: StageName) -> &'static str {
    match stage {
        StageName::Geometry => "Geometry",
        StageName::Mesh => "Mesh",
        StageName::Case => "Case",
        StageName::Solve => "Solve",
        StageName::Verify => "Verify",
    }
}

fn reuse_label(state: &StageInspectionState) -> &'static str {
    match state {
        StageInspectionState::Completed => "the next run can reuse it",
        StageInspectionState::NotRun => "nothing stored",
        StageInspectionState::CurrencyUnknown(_) => "not confirmed",
        _ => "the next run repeats it",
    }
}

fn time_label(entry: &StageEntryStatus) -> String {
    entry
        .wall_ms
        .map_or_else(|| "not recorded".into(), |time| format!("{time} ms"))
}

fn stage_reason(entry: &StageEntryStatus) -> Option<String> {
    let state = match &entry.state {
        StageInspectionState::OutOfDate(reason)
        | StageInspectionState::CurrencyUnknown(reason)
        | StageInspectionState::Damaged(reason) => Some(clean(reason)),
        StageInspectionState::MissingArtifact => Some("the stored files are missing".into()),
        StageInspectionState::Completed | StageInspectionState::NotRun => None,
    };
    let failure = entry
        .failure_reason
        .as_deref()
        .map(|failure| format!("failed checks: {}", clean(failure)));
    let reasons: Vec<_> = state.into_iter().chain(failure).collect();
    (!reasons.is_empty()).then(|| reasons.join("; "))
}

pub fn stage_accessible_label(entry: &StageEntryStatus, currency: &ResultCurrency) -> String {
    format!(
        "Stage {}, {}, revision {}, reuse {}, time {}, failure {}",
        stage_label(entry.stage),
        stage_status(&entry.state, currency).text,
        entry.code_revision,
        reuse_label(&entry.state),
        time_label(entry),
        stage_reason(entry).unwrap_or_else(|| "none".into())
    )
}
