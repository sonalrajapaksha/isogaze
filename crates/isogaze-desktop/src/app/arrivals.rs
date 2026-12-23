use super::*;
use crate::session::Arrival;
use persistence::Leaving;

impl DesktopApp {
    pub(super) fn next_event(&mut self) -> Option<JobEvent> {
        self.refresh_changed_projects();
        loop {
            self.close_when_finished();
            self.show_arrived_source();
            self.undo_discarded();
            if let Some(event) = self.session.released.take() {
                return Some(event);
            }
            let event = match self.jobs.next_event()? {
                Arrival::Current(event) => self.current_event(event),
                Arrival::Opening(event) => self.opening_event(event),
                Arrival::Late(event) => self.late_event(event),
            };
            if let Some(event) = event {
                if let JobEvent::Failed { job_id, error, .. } = &event
                    && self.fail_job(*job_id, error)
                {
                    continue;
                }
                self.settle_project_job(&event);
                self.note_evidence(&event);
                self.refresh_slots_behind_a_link(&event);
                return Some(event);
            }
        }
    }

    fn current_event(&mut self, event: JobEvent) -> Option<JobEvent> {
        let workflow_source = match &event {
            JobEvent::WorkflowCommitted {
                job_id,
                read_sha256,
                ..
            }
            | JobEvent::GraphCommitted {
                job_id,
                workflow: Some((_, read_sha256)),
                ..
            } => Some((job_id, read_sha256)),
            _ => None,
        };
        if let Some((job_id, read_sha256)) = workflow_source
            && let Some(source) = &self.opened_source
            && read_sha256 != source.sha256()
        {
            let label = self.jobs.label(*job_id).unwrap_or("An earlier run");
            self.report(
                format!("{label}: its result is not shown, because it was computed from another dataset than the open one. Run it again"),
                true,
            );
            return None;
        }
        if matches!(
            event,
            JobEvent::GraphCommitted { .. } | JobEvent::WorkflowCommitted { .. }
        ) {
            self.session.edited_before_commit = self.has_unsaved_work();
        }
        Some(event)
    }

    fn opening_event(&mut self, event: JobEvent) -> Option<JobEvent> {
        match event {
            JobEvent::SourceLoaded { .. } => {
                self.session.arrived = Some(event);
                None
            }
            JobEvent::CatalogDiscovered { .. } if self.active_dataset.is_none() => Some(event),
            JobEvent::Failed { error, .. } => {
                self.give_up_opening();
                self.status_banner = Some((error, true));
                None
            }
            JobEvent::Cancelled { .. } => {
                self.give_up_opening();
                self.status_banner = Some(("Opening was cancelled".into(), false));
                None
            }
            _ => None,
        }
    }

    fn late_event(&mut self, event: JobEvent) -> Option<JobEvent> {
        match event {
            JobEvent::Stage { .. }
            | JobEvent::CatalogDiscovered { .. }
            | JobEvent::SourceLoaded { .. }
            | JobEvent::GraphCommitted { .. }
            | JobEvent::WorkflowCommitted { .. }
            | JobEvent::VolumeSampled { .. }
            | JobEvent::PictureSaved { .. }
            | JobEvent::Cancelled { .. } => None,
            JobEvent::Autosaved {
                project_path,
                result,
                ..
            } => {
                if let Ok(saved_at_ms) = result {
                    self.delete_late_autosave(project_path, saved_at_ms);
                }
                None
            }
            JobEvent::ExportCompleted { artifacts, .. } => {
                self.report(
                    format!(
                        "Exported {} file(s) of the dataset that was open before",
                        artifacts.len()
                    ),
                    false,
                );
                None
            }
            JobEvent::Failed { job_id, error, .. } => {
                if self.fail_job(job_id, &error) {
                    return None;
                }
                let label = self.jobs.label(job_id).unwrap_or("An earlier job");
                self.report(format!("{label}: {error}"), true);
                None
            }
            JobEvent::ProjectSaved { result, .. } => {
                match *result {
                    Ok(saved) => self.report(
                        format!("Saved project to {}", saved.file.path.display()),
                        false,
                    ),
                    Err(error) => self.report(error.to_string(), true),
                }
                None
            }
            JobEvent::ProjectReviewed { .. }
            | JobEvent::ComparisonIterationLoaded { .. }
            | JobEvent::ProposalsLoaded { .. }
            | JobEvent::ProposalDecided { .. }
            | JobEvent::AutosaveDeleted { .. }
            | JobEvent::HealthInspected { .. }
            | JobEvent::RecentSourcesChecked { .. }
            | JobEvent::ProjectRecovered { .. } => Some(event),
        }
    }

    fn refresh_slots_behind_a_link(&mut self, event: &JobEvent) {
        if let JobEvent::ProjectReviewed {
            project_path,
            result,
            ..
        } = event
            && let Ok(project) = result.as_ref()
            && project.path != *project_path
        {
            self.reload_comparison_slots(&project.path);
        }
    }

    pub(super) fn open_dropped(&mut self, dropped: Vec<PathBuf>) {
        let count = dropped.len();
        let Some(path) = dropped.into_iter().next() else {
            return;
        };
        if count > 1 {
            self.report(
                format!(
                    "Only one file can be open. Of the {count} dropped files, only {} is opened",
                    path.display()
                ),
                true,
            );
        }
        self.request_open(path);
    }

    pub(super) fn report(&mut self, text: String, is_error: bool) {
        self.messages.push(Message { text, is_error });
    }

    pub(super) fn load_source(
        &mut self,
        path: PathBuf,
        delay: Duration,
        project: Option<OpeningProject>,
    ) -> bool {
        if let Err(error) = classify_source_path(&path) {
            self.status_banner = Some((error, true));
            return false;
        }
        match self.jobs.submit_open_source(path.clone(), delay) {
            Ok(_) => {
                self.viewer_job_id = None;
                self.opening_run = None;
                self.session.arrived = None;
                self.session.opening = project;
                self.status_banner = Some((format!("Loading {}...", path.display()), false));
                true
            }
            Err(error) => {
                self.status_banner = Some((format!("Failed to queue open job: {error}"), true));
                false
            }
        }
    }

    pub(super) fn give_up_opening(&mut self) {
        self.jobs.give_up_opening();
        self.session.arrived = None;
        self.session.opening = None;
        self.give_up_opening_run();
    }

    pub(super) fn another_open_is_pending(&self) -> bool {
        self.jobs.is_opening()
            || self
                .viewer_job_id
                .is_some_and(|job_id| self.jobs.is_active(job_id))
    }

    fn show_arrived_source(&mut self) {
        let Some(JobEvent::SourceLoaded { path, .. }) = &self.session.arrived else {
            return;
        };
        if self.session.waits_for_an_answer() {
            return;
        }
        if self.refreshes_shown_run() {
            if self.session.can_refresh_run() {
                self.show_loaded_source();
            }
        } else {
            let path = path.clone();
            self.request(Leaving::ShowLoaded(path));
        }
    }

    pub(super) fn show_loaded_source(&mut self) {
        let Some(event) = self.session.arrived.take() else {
            return;
        };
        self.jobs.show_opening();
        self.show_opening_run();
        if !self.keep_view
            && let Some(OpeningProject { project, .. }) = &self.session.opening
        {
            self.project_name = project.name.clone();
            self.active_field = Some((project.display_association, project.display_field.clone()));
            self.requested_quality = from_core_quality(project.quality);
        }
        self.session.released = Some(event);
    }

    pub(super) fn source_loaded(
        &mut self,
        default_project: Option<Box<PreviewProject>>,
        keeps_view: bool,
    ) -> Option<PreviewProject> {
        if keeps_view {
            if let Some(opening) = self.session.opening.take() {
                self.refresh_solver_project(opening);
            }
            return None;
        }
        self.hooks.reset_draft();
        let opening = self
            .session
            .opening
            .take()
            .filter(|_| self.opened_source.is_some() || self.shown_run.is_some());
        self.session = self.session.next();
        self.committed_workflow = None;
        self.last_export_artifacts.clear();
        self.committed_quality = self.requested_quality;
        let reopened = opening.map(|opening| {
            self.session.open_file(opening.file, opening.autosave);
            opening.project
        });
        self.warn_about_changed_dataset(reopened.as_ref());
        self.workflow_project = reopened.clone().or(default_project.map(|project| *project));
        if let Some(project) = &reopened
            && self.restore_look(project)
        {
            self.fit_next_picture = false;
        }
        self.take_baseline();
        self.check_viewed_health();
        reopened
    }

    fn warn_about_changed_dataset(&mut self, reopened: Option<&PreviewProject>) {
        let (Some(project), Some(source)) = (reopened, &self.opened_source) else {
            return;
        };
        if project.source_sha256 != source.sha256() {
            self.messages.push(Message {
                text: format!(
                    "The dataset of this project changed after the project was saved. Saving will record the dataset as it is now ({})",
                    source.sha256()
                ),
                is_error: true,
            });
        }
    }
}
