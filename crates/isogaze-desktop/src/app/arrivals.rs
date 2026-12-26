use super::*;
use crate::session::Arrival;
use persistence::Leaving;

pub(super) struct RetrySource {
    path: PathBuf,
    project: Option<OpeningProject>,
    run: Option<shown_run::OpeningRun>,
}

impl DesktopApp {
    pub(super) fn next_event(&mut self) -> Option<JobEvent> {
        self.refresh_changed_projects();
        self.update_source_warning();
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
                let retry = self.opening_path.take().map(|path| RetrySource {
                    path,
                    project: self.session.opening.take(),
                    run: self.opening_run.take(),
                });
                self.give_up_opening();
                if !self.jobs.is_opening() {
                    let failed_path = retry.as_ref().map(|r| r.path.clone());
                    self.retry_source = retry;
                    self.record_open_failure(failed_path.as_deref(), error);
                }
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
            | JobEvent::ReadProgress { .. }
            | JobEvent::CatalogDiscovered { .. }
            | JobEvent::SourceLoaded { .. }
            | JobEvent::GraphCommitted { .. }
            | JobEvent::WorkflowCommitted { .. }
            | JobEvent::VolumeSampled { .. }
            | JobEvent::PictureSaved { .. }
            | JobEvent::SolveResourcesRefused { .. }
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
            | JobEvent::ConvergenceActionCompleted { .. }
            | JobEvent::AutosaveDeleted { .. }
            | JobEvent::HealthInspected { .. }
            | JobEvent::RecentSourcesChecked { .. }
            | JobEvent::ProjectRecovered { .. }
            | JobEvent::SourceRelinked { .. } => Some(event),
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

    pub(super) fn poll_multiblock_leaf(&mut self) {
        self.multiblock_browser.poll();
        if self.another_open_is_pending() {
            self.multiblock_browser.take_selected_leaf();
            self.session.incoming_leaf = None;
            return;
        }
        if let Some(leaf) = self.multiblock_browser.take_selected_leaf()
            && self.source_kind == Some(SourceKind::VtmMultiblock)
            && self.source_path.as_deref() == Some(leaf.path.as_path())
            && self.session.incoming_leaf.is_none()
        {
            self.session.incoming_leaf = Some(leaf);
        }
        if self.session.incoming_leaf.is_some() && !self.session.waits_for_an_answer() {
            self.request(Leaving::ShowLeaf);
        }
    }

    pub(super) fn show_multiblock_leaf(&mut self) {
        let Some(leaf) = self.session.incoming_leaf.take() else {
            return;
        };
        if self.another_open_is_pending() {
            return;
        }
        let ds = leaf.dataset;
        self.active_admission = Some(leaf.admission);
        let default_project =
            default_project_for_source(&leaf.source, leaf.path.with_extension("isogaze.json"));
        self.multiblock_browser.note_shown_leaf(&leaf.source);
        self.opened_source = Some(leaf.source);
        self.watch_source(leaf.source_watch);
        self.workflow_project = default_project.ok();
        self.hooks.reset_draft();
        self.session = self.session.next();
        self.committed_workflow = None;
        self.replace_display_dataset(Arc::clone(&ds));
        self.active_field = self
            .active_field
            .clone()
            .filter(|(a, n)| ds.field(*a, n).is_some())
            .or_else(|| default_field_choice(&ds));
        self.time.clear_series();
        let label = self
            .source_path
            .as_deref()
            .map(file_label)
            .unwrap_or_else(|| "multiblock leaf".to_string());
        self.catalog.set_from_dataset(&label, &ds, None);
        self.outline = PipelineOutline::new();
        self.pending_field = None;
        self.forget_filter_opacities();
        self.outline.sync_source_generation(ds.source_generation);
        self.take_baseline();
        self.run_pipeline_with_options(
            self.requested_quality,
            None,
            Duration::ZERO,
            format!("Commit {label} leaf"),
        );
    }

    pub(super) fn record_open_failure(&mut self, path: Option<&Path>, error: String) {
        let presented = transport::open_error_presentation(path, &error);
        self.status_banner = Some((error, true));
        if self.active_dataset.is_none() {
            self.open_error = Some(presented);
        } else {
            self.report(
                format!("{} {}", presented.summary, presented.guidance),
                true,
            );
        }
    }

    pub(super) fn load_source(
        &mut self,
        path: PathBuf,
        delay: Duration,
        project: Option<OpeningProject>,
    ) -> bool {
        self.retry_source = None;
        if let Err(error) = classify_source_path(&path) {
            self.record_open_failure(Some(&path), error);
            return false;
        }
        let selection = project
            .as_ref()
            .map(|opening| {
                isogaze_core::project_source::SourceSelection::from_project(&opening.project)
            })
            .transpose();
        let submitted = match selection {
            Ok(Some(Some(selection))) => {
                self.jobs
                    .submit_open_with_selection(path.clone(), delay, Some(selection))
            }
            Ok(_) => self.jobs.submit_open_source(path.clone(), delay),
            Err(error) => {
                self.record_open_failure(Some(&path), error.to_string());
                return false;
            }
        };
        match submitted {
            Ok(_) => {
                self.opening_path = Some(path.clone());
                self.open_error = None;
                self.viewer_job_id = None;
                self.opening_run = None;
                self.session.arrived = None;
                self.session.opening = project;
                self.status_banner = Some((format!("Loading {}...", path.display()), false));
                true
            }
            Err(error) => {
                self.record_open_failure(Some(&path), format!("Failed to queue open job: {error}"));
                false
            }
        }
    }

    pub(super) fn give_up_opening(&mut self) {
        self.opening_path = None;
        self.jobs.give_up_opening();
        self.session.arrived = None;
        self.session.opening = None;
        self.give_up_opening_run();
    }

    pub(super) fn retry_failed_open(&mut self) {
        if let Some(retry) = self.retry_source.take()
            && self.load_source(retry.path, Duration::ZERO, retry.project)
        {
            self.opening_run = retry.run;
        }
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
        self.opening_path = None;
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
        if let Some(project) = &reopened {
            if self.restore_look(project) {
                self.fit_next_picture = false;
            }
            if project.source_kind == isogaze_core::project::SourceKind::Imported {
                self.wait_for_field((project.display_association, project.display_field.clone()));
            }
        }
        self.take_baseline();
        self.check_viewed_health();
        reopened
    }

    fn warn_about_changed_dataset(&mut self, reopened: Option<&PreviewProject>) {
        let Some(source) = &self.opened_source else {
            return;
        };
        if let Some(reason) = source.save_unavailable_reason() {
            self.messages.push(Message {
                text: format!(
                    "This source can be viewed. Saving a project is unavailable. {reason}"
                ),
                is_error: true,
            });
            return;
        }
        let Some(project) = reopened else {
            return;
        };
        if project.source_sha256 != source.sha256() || source.verify_selection(project).is_err() {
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
