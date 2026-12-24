use super::DesktopApp;
use crate::{
    jobs::JobEvent,
    project_review::review_project,
    solve_resources::{SaveResources, save},
};
use std::path::PathBuf;

impl DesktopApp {
    pub(super) fn save_solve_resources(&mut self, path: PathBuf, request: SaveResources) {
        let budgets = self.jobs.budgets_result();
        let job = self
            .jobs
            .submit_project_task("Save Solve Resources".into(), move |job_id| {
                let result = budgets.and_then(|budget| {
                    save(&path, request, &budget).map_err(|error| error.to_string())
                });
                if let Err(error) = result {
                    return JobEvent::SolveResourcesRefused { job_id, error };
                }
                JobEvent::ProjectReviewed {
                    job_id,
                    result: Box::new(review_project(&path)),
                    project_path: path,
                }
            });
        match job {
            Ok(id) => {
                self.latest_inspect_job_id = Some(id);
                self.pipeline_status.saving_resources = true;
            }
            Err(error) => self.show_resource_refusal(error),
        }
    }

    pub(super) fn show_resource_refusal(&mut self, error: String) {
        self.pipeline_status.saving_resources = false;
        if let Some(editor) = &mut self.pipeline_status.resource_editor {
            editor.error = Some(error);
        } else {
            self.status_banner = Some((error, true));
        }
    }
}
