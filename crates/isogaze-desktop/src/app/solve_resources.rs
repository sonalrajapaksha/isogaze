use super::DesktopApp;
use crate::{
    jobs::JobEvent,
    project_review::{UnreadableProject, review_project},
    solve_resources::{SaveResources, save},
};
use isogaze_pipeline::ProjectEvidence;
use std::{path::PathBuf, sync::Arc};

impl DesktopApp {
    pub(super) fn save_solve_resources(&mut self, path: PathBuf, request: SaveResources) {
        let budgets = self.jobs.budgets_result();
        let job = self
            .jobs
            .submit_project_task("Save Solve Resources".into(), move |job_id| {
                let result = budgets.and_then(|budget| {
                    save(&path, request, &budget).map_err(|error| error.to_string())
                });
                let reviewed = match result {
                    Ok(()) => review_project(&path),
                    Err(error) => Err(UnreadableProject {
                        error,
                        evidence: Arc::new(ProjectEvidence::of_unreadable(&path)),
                        missing_source: None,
                    }),
                };
                JobEvent::ProjectReviewed {
                    job_id,
                    result: Box::new(reviewed),
                    project_path: path,
                }
            });
        match job {
            Ok(id) => {
                self.latest_inspect_job_id = Some(id);
                self.pipeline_status.saving_resources = true;
            }
            Err(error) => self.status_banner = Some((error, true)),
        }
    }
}
