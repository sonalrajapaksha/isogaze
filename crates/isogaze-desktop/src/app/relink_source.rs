use super::*;
use crate::design::{ControlKind, Metrics, emphasis_label};
use isogaze_core::relink::RelinkDecision;
use isogaze_pipeline::{PipelineInputKind, relink_pipeline_input};

pub(super) struct SourceRelink {
    project: PathBuf,
    missing: PathBuf,
    replacement: String,
    accept_changed: bool,
    waiting: Option<u64>,
    error: Option<String>,
}

impl DesktopApp {
    pub(super) fn offer_source_relink(&mut self, project: PathBuf, missing: &Path) {
        self.session.source_relink = Some(SourceRelink {
            project,
            missing: missing.to_path_buf(),
            replacement: String::new(),
            accept_changed: false,
            waiting: None,
            error: None,
        });
    }

    pub(super) fn show_source_relink(&mut self, ctx: &egui::Context) {
        let Some(relink) = &mut self.session.source_relink else {
            return;
        };
        let mut choose = false;
        let mut cancel = false;
        egui::Modal::new(egui::Id::unique("missing_project_source")).show(ctx, |ui| {
            ui.set_max_width(450.0);
            emphasis_label(ui, "Find the project source", Metrics::HEADING);
            ui.label(format!(
                "Isogaze could not find {}.",
                relink.missing.display()
            ));
            ui.label("Enter the new location of the file.");
            ui.add(
                egui::TextEdit::singleline(&mut relink.replacement).desired_width(f32::INFINITY),
            )
            .on_hover_text("New file location");
            ui.checkbox(
                &mut relink.accept_changed,
                "Accept a file whose content has changed",
            );
            if let Some(error) = &relink.error {
                ui.label(error);
            }
            ui.horizontal(|ui| {
                choose = chrome::ui_control(
                    ui,
                    "Relink and open",
                    ControlKind::Primary,
                    relink.waiting.is_none() && !relink.replacement.trim().is_empty(),
                )
                .clicked();
                cancel =
                    chrome::ui_control(ui, "Cancel", ControlKind::Quiet, relink.waiting.is_none())
                        .clicked();
            });
        });
        if cancel {
            self.session.source_relink = None;
        } else if choose {
            let project_path = relink.project.clone();
            let replacement = PathBuf::from(relink.replacement.trim());
            let replacement = if replacement.is_absolute() {
                replacement
            } else {
                project_path
                    .parent()
                    .unwrap_or(Path::new("."))
                    .join(replacement)
            };
            let decision = if relink.accept_changed {
                RelinkDecision::AcceptChangedContent
            } else {
                RelinkDecision::RequireMatchingFingerprint
            };
            let submitted = self
                .jobs
                .submit_project_task("Relink source".into(), move |job_id| {
                    let result = relink_pipeline_input(
                        &project_path,
                        PipelineInputKind::Source,
                        replacement,
                        decision,
                    )
                    .map(|outcome| format!("Linked {}", outcome.new_path))
                    .map_err(|error| error.to_string());
                    JobEvent::SourceRelinked {
                        job_id,
                        project_path,
                        result,
                    }
                });
            match submitted {
                Ok(job_id) => {
                    relink.waiting = Some(job_id);
                    relink.error = None;
                }
                Err(error) => relink.error = Some(error),
            }
        }
    }

    pub(super) fn finish_source_relink(
        &mut self,
        job_id: u64,
        path: PathBuf,
        result: Result<String, String>,
    ) {
        let Some(relink) = self
            .session
            .source_relink
            .as_mut()
            .filter(|relink| relink.waiting == Some(job_id))
        else {
            return;
        };
        match result {
            Ok(message) => {
                self.session.source_relink = None;
                self.report(message, false);
                self.request_open(path);
            }
            Err(error) => {
                relink.waiting = None;
                relink.error = Some(error);
            }
        }
    }
}
