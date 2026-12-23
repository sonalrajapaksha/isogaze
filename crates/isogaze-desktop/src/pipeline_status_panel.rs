use std::path::PathBuf;

use eframe::egui;
use isogaze_pipeline::{
    ProjectInspection, ResultCurrency, StageEntryStatus, StageInspectionState, StageName,
};

use crate::review_text::{Tone, clean, currency_notice, stage_status};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineStatusAction {
    None,
    Refresh(PathBuf),
}

#[derive(Debug, Clone, Default)]
pub struct PipelineStatusState {
    pub project_path: Option<PathBuf>,
    pub inspection: Option<Result<ProjectInspection, String>>,
    pub loading: bool,
    pub selected_stage: usize,
}

impl PipelineStatusState {
    pub fn set_loading(&mut self, path: PathBuf) {
        self.project_path = Some(path);
        self.inspection = None;
        self.loading = true;
    }

    pub fn apply_inspection(
        &mut self,
        project_path: PathBuf,
        inspection: Result<ProjectInspection, String>,
    ) {
        self.project_path = Some(project_path);
        self.inspection = Some(inspection);
        self.loading = false;
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) -> PipelineStatusAction {
        let mut action = PipelineStatusAction::None;

        ui.horizontal_wrapped(|ui| {
            ui.heading("Pipeline Status");
            if let Some(path) = &self.project_path {
                let btn = ui.button("Refresh");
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
        ui.weak(format!("Project: {}", clean(&path.display().to_string())));
        if self.loading {
            ui.label("[LOADING] Checking the stored stages...");
        }
        let inspection = match &self.inspection {
            Some(Ok(inspection)) => inspection,
            Some(Err(error)) => {
                ui.colored_label(Tone::Bad.color(), format!("[ERROR] {}", clean(error)));
                return action;
            }
            None => return action,
        };

        ui.separator();
        egui::ScrollArea::vertical()
            .id_salt("pipeline_status_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match currency_notice(&inspection.currency) {
                    Some(notice) => ui.colored_label(notice.tone.color(), notice.text),
                    None => ui.colored_label(
                        Tone::Good.color(),
                        "[CURRENT] Every stage matches the project as it is now.",
                    ),
                };
                if inspection.currency == ResultCurrency::NoPipeline {
                    return;
                }
                ui.weak(format!(
                    "Stage store: {}",
                    clean(&inspection.store_path.display().to_string())
                ));
                for (index, entry) in inspection.stages.iter().enumerate() {
                    ui.separator();
                    let status = stage_status(&entry.state, &inspection.currency);
                    ui.horizontal_wrapped(|ui| {
                        ui.strong("Stage:");
                        let row = ui.selectable_label(
                            self.selected_stage == index,
                            stage_label(entry.stage),
                        );
                        ctx.accesskit_node_builder(row.id, |node| {
                            node.set_label(stage_accessible_label(entry, &inspection.currency));
                        });
                        if row.clicked() {
                            self.selected_stage = index;
                        }
                        ui.colored_label(status.tone.color(), format!("State: {}", status.text));
                    });
                    ui.label(format!(
                        "Revision: v{} | Reuse: {} | Time: {}",
                        entry.code_revision,
                        reuse_label(&entry.state),
                        time_label(entry)
                    ));
                    if let Some(reason) = stage_reason(entry) {
                        ui.colored_label(status.tone.color(), format!("Reason: {reason}"));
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
