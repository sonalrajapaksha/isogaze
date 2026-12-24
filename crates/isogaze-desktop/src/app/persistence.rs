use super::*;
use crate::comparison_panel::shown_paths;
use crate::notices::{
    Notice, NoticeAction, closing_notice, health_notices, opened_source_notice, save_notice,
    unprotected_notice,
};
use crate::project_persistence::{
    AutosaveRefusal, DESKTOP_VIEW_EXTENSION, Draft, ProjectFile, ProjectHealth, SaveError,
    SaveRequest, SavedProject, WaitingAutosave,
};
use crate::quit;
use crate::session::SessionId;
use isogaze_core::filters::{FILTERS_EXTENSION, FilterChain};
use isogaze_core::project::ManifestExtensions;

const AUTOSAVE_AFTER: Duration = Duration::from_secs(15);
const AUTOSAVE_RETRY: Duration = Duration::from_secs(5);
const AUTOSAVES_REFUSED_IN_SILENCE: u32 = 2;
const CHECK_EVERY: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Leaving {
    Open(PathBuf),
    ShowLoaded(PathBuf),
    ShowLeaf,
    OpenAutosave(Box<WaitingAutosave>),
    Close,
}

impl Leaving {
    pub(super) fn question(&self) -> String {
        let action = match self {
            Self::Open(path) => format!("open {}", path.display()),
            Self::ShowLoaded(path) => format!("show {}, which is now loaded", path.display()),
            Self::ShowLeaf => "show the selected block".into(),
            Self::OpenAutosave(_) => "open the autosaved version".into(),
            Self::Close => "close Isogaze".into(),
        };
        format!(
            "You have changes that are not saved. What should happen to them before you {action}?"
        )
    }
}

#[derive(Default)]
struct ProjectCheck {
    path: Option<PathBuf>,
    job: Option<u64>,
    health: Option<ProjectHealth>,
}

struct PendingSave {
    job_id: u64,
    path: PathBuf,
    view: PreviewProject,
    then: Option<Leaving>,
}

struct PendingAutosave {
    job_id: u64,
    view: PreviewProject,
    discard_for: Option<Discard>,
}

struct Discard {
    view: Option<TrackedView>,
    then: Leaving,
}

#[derive(PartialEq)]
enum TrackedView {
    Project(Box<PreviewProject>),
    Filters(FilterChain),
}

#[derive(Default)]
pub(super) struct ProjectSession {
    pub(super) file: Option<ProjectFile>,
    pub(super) source_relink: Option<super::relink_source::SourceRelink>,
    pub(super) incoming_leaf: Option<crate::multiblock_browser::SelectedLeaf>,
    pub(super) opening: Option<OpeningProject>,
    pub(super) reopening_solver_autosave: Option<WaitingAutosave>,
    pub(super) arrived: Option<JobEvent>,
    pub(super) released: Option<JobEvent>,
    pub(super) edited_before_commit: bool,
    viewed: ProjectCheck,
    reviewed: ProjectCheck,
    pub(super) question: Option<Leaving>,
    pub(super) save_problem: Option<(PathBuf, SaveError)>,
    pub(super) own_autosave: Option<u64>,
    pub(super) may_close: bool,
    closing: bool,
    recovering: BTreeMap<u64, PathBuf>,
    baseline: Option<TrackedView>,
    discarded: Option<TrackedView>,
    undo_due: Option<SessionId>,
    baseline_due: bool,
    restored: bool,
    save: Option<PendingSave>,
    autosave: Option<PendingAutosave>,
    autosaved: Option<PreviewProject>,
    refused_autosaves: u32,
    deletion: Option<(u64, Option<Discard>)>,
    next_deletion: Option<Instant>,
    changed_since: Option<Instant>,
    next_autosave: Option<Instant>,
    next_check: Option<Instant>,
}

impl ProjectSession {
    pub(super) fn next(&mut self) -> Self {
        Self {
            baseline_due: true,
            reviewed: std::mem::take(&mut self.reviewed),
            save: self.save.take(),
            may_close: self.may_close,
            closing: self.closing,
            recovering: std::mem::take(&mut self.recovering),
            ..Default::default()
        }
    }

    pub(super) fn open_file(&mut self, file: Option<ProjectFile>, autosave: Option<u64>) {
        self.file = file;
        self.restored = autosave.is_some();
        self.own_autosave = autosave;
    }

    pub(super) fn can_refresh_run(&self) -> bool {
        !self.waits_for_an_answer() && self.autosave.is_none()
    }

    pub(super) fn waits_for_an_answer(&self) -> bool {
        self.question.is_some()
            || self.save.is_some()
            || self.deletion.is_some()
            || self
                .autosave
                .as_ref()
                .is_some_and(|autosave| autosave.discard_for.is_some())
    }
}

pub(super) struct OpeningProject {
    pub(super) project: PreviewProject,
    pub(super) file: Option<ProjectFile>,
    pub(super) autosave: Option<u64>,
}

impl DesktopApp {
    fn view(&self) -> Option<PreviewProject> {
        let current = self.workflow_project.as_ref()?;
        let mut view = self
            .hooks
            .draft_project()
            .filter(|draft| draft.source_sha256 == current.source_sha256)
            .unwrap_or(current)
            .clone();
        view.name = current.name.clone();
        view.source_path = String::new();
        view.extensions = ManifestExtensions::default();
        view.quality = to_core_quality(self.committed_quality);
        if let Some((association, field)) = &self.active_field {
            view.display_association = *association;
            view.display_field = field.clone();
        }
        let time = self.time.display_state();
        if let Some(index) = time.displayed_index {
            view.selected_frame_index = index;
        }
        if let Some(displayed) = time.displayed_time {
            view.selected_time = Some(displayed);
        }
        self.record_outline(&mut view);
        self.store_filters(&mut view).ok()?;
        self.store_look(&mut view).ok()?;
        Some(view)
    }

    fn tracked_view(&self) -> Option<TrackedView> {
        self.view()
            .map(|view| TrackedView::Project(Box::new(view)))
            .or_else(|| {
                self.active_dataset
                    .as_ref()
                    .map(|_| TrackedView::Filters(self.outline.saved_filters()))
            })
    }

    pub(super) fn has_unsaved_work(&self) -> bool {
        match (&self.session.baseline, self.tracked_view()) {
            (_, None) => false,
            (_, view) if view == self.session.discarded => false,
            (_, Some(_)) if self.session.restored => true,
            (Some(saved), Some(view)) => *saved != view,
            (None, Some(_)) => false,
        }
    }

    pub(super) fn save_unavailable_reason(&self) -> Option<&str> {
        if !self.hook_caps.project_save_reopen {
            Some("Saving is unavailable in this workspace")
        } else if self.active_dataset.is_none() {
            Some("Open a dataset or solved project before saving")
        } else if let Some(reason) = self
            .opened_source
            .as_ref()
            .and_then(|source| source.save_unavailable_reason())
        {
            Some(reason)
        } else if self.workflow_project.is_none()
            || (self.opened_source.is_none() && self.session.file.is_none())
        {
            Some("Projects cannot reopen this kind of source. Its filters cannot be saved")
        } else if self.save_target().is_none() {
            Some("Enter a project file in the Analysis panel before saving")
        } else {
            None
        }
    }

    fn draft(&self, view: PreviewProject) -> Result<Draft, String> {
        if let Some(reason) = self
            .opened_source
            .as_ref()
            .and_then(|source| source.save_unavailable_reason())
        {
            return Err(reason.to_owned());
        }
        let current = self
            .workflow_project
            .as_ref()
            .ok_or("Open a project before saving")?;
        let mut project = PreviewProject {
            source_path: current.source_path.clone(),
            extensions: current.extensions.clone(),
            ..view.clone()
        };
        self.store_filters(&mut project)?;
        if let Some(look) = view.extensions.get(DESKTOP_VIEW_EXTENSION) {
            project
                .extensions
                .insert(DESKTOP_VIEW_EXTENSION, &look)
                .map_err(|error| error.to_string())?;
        }
        let source = if let Some(source) = &self.opened_source {
            project.source_sha256 = source.sha256().to_string();
            source
                .record_selection(&mut project)
                .map_err(|error| error.to_string())?;
            Some(source.path().to_path_buf())
        } else {
            None
        };
        if source.is_none() && (self.session.file.is_none() || self.shown_run.is_none()) {
            return Err("Projects cannot reopen this kind of source".into());
        }
        Ok(Draft { source, project })
    }

    pub(super) fn with_the_same_saved_state(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.tracked_view();
        let was_saved = before.is_some() && before == self.session.baseline;
        let was_discarded = before.is_some() && before == self.session.discarded;
        change(self);
        if was_saved {
            self.session.baseline = self.tracked_view();
        }
        if was_discarded {
            self.session.discarded = self.tracked_view();
        }
    }

    pub(super) fn take_baseline(&mut self) {
        self.session.baseline = self.tracked_view();
    }

    pub(super) fn view_committed(&mut self) {
        let edited = std::mem::take(&mut self.session.edited_before_commit);
        if std::mem::take(&mut self.session.baseline_due) && !edited {
            self.take_baseline();
        }
        if self.session.baseline == self.tracked_view() {
            self.session.discarded = None;
        }
    }

    pub(super) fn request(&mut self, leaving: Leaving) {
        if leaving == Leaving::Close && !self.protected_jobs().is_empty() {
            self.session.closing = true;
            return;
        }
        if let Some(save) = &mut self.session.save {
            save.then = Some(leaving);
        } else if self.has_unsaved_work() {
            self.session.question = Some(leaving);
        } else {
            self.discard_and_leave(Discard {
                view: self.tracked_view(),
                then: leaving,
            });
        }
    }

    pub(super) fn request_open(&mut self, path: PathBuf) {
        self.request(Leaving::Open(path));
    }

    fn leave(&mut self, leaving: Leaving) {
        match leaving {
            Leaving::Open(path) => self.open_path(path, Duration::ZERO),
            Leaving::ShowLoaded(_) => self.show_loaded_source(),
            Leaving::ShowLeaf => self.show_multiblock_leaf(),
            Leaving::OpenAutosave(autosave) => self.open_autosave(*autosave),
            Leaving::Close => self.session.may_close = true,
        }
    }

    fn open_autosave(&mut self, autosave: WaitingAutosave) {
        if autosave.draft.extensions.get("pipeline").is_some() {
            self.open_pipeline_project(autosave.file.path.clone());
            self.session.reopening_solver_autosave = Some(autosave);
            return;
        }
        let directory = autosave.file.path.parent().unwrap_or(Path::new("."));
        let source = directory.join(&autosave.draft.source_path);
        self.open_path_input = source.display().to_string();
        self.load_source(
            source,
            Duration::ZERO,
            Some(OpeningProject {
                project: *autosave.draft,
                file: Some(autosave.file),
                autosave: Some(autosave.saved_at_ms),
            }),
        );
    }

    pub(super) fn opening_solver_project(&mut self, opening: OpeningProject) -> OpeningProject {
        let Some(autosave) = self
            .session
            .reopening_solver_autosave
            .take()
            .filter(|autosave| {
                opening
                    .file
                    .as_ref()
                    .is_some_and(|file| file.path == autosave.file.path)
            })
        else {
            return opening;
        };
        OpeningProject {
            project: *autosave.draft,
            file: Some(autosave.file),
            autosave: Some(autosave.saved_at_ms),
        }
    }

    pub(super) fn restore_solver_outline(&mut self, project: &PreviewProject, generation: u64) {
        self.outline = PipelineOutline::new();
        self.outline.sync_source_generation(generation);
        if project.extensions.get(FILTERS_EXTENSION).is_some() {
            self.restore_outline(
                project,
                generation,
                self.jobs.authoritative_revision().max(1),
            );
        }
    }

    pub(super) fn refresh_solver_project(&mut self, opening: OpeningProject) {
        let (Some(on_disk), Some(shown), Some(current)) =
            (opening.file, &self.session.file, &mut self.workflow_project)
        else {
            return;
        };
        if on_disk.path != shown.path || self.session.restored {
            return;
        }
        if !same_saved_view(current, &opening.project) {
            return;
        }
        *current = opening.project;
        if let Some(TrackedView::Project(baseline)) = &mut self.session.baseline {
            baseline.source_sha256.clone_from(&current.source_sha256);
            baseline.source_kind = current.source_kind;
        }
        self.session.file = Some(on_disk);
    }

    pub(super) fn save_target(&self) -> Option<PathBuf> {
        self.session
            .file
            .as_ref()
            .map(|file| file.path.clone())
            .or_else(|| {
                self.opened_source.as_ref()?;
                self.hooks.default_project_path().or_else(|| {
                    let source = self.source_path.as_ref()?;
                    let source = if source.is_absolute() {
                        source.clone()
                    } else {
                        std::env::current_dir().ok()?.join(source)
                    };
                    let mut target = source.with_extension("isogaze.json");
                    for ancestor in source
                        .ancestors()
                        .filter(|path| path.file_name().is_some_and(|name| name == "target"))
                    {
                        target = ancestor.with_file_name(target.file_name()?);
                    }
                    Some(target)
                })
            })
    }

    pub(super) fn save_project_to(
        &mut self,
        path: PathBuf,
        replace: Option<String>,
        then: Option<Leaving>,
    ) {
        if self.session.save.is_some() {
            self.status_banner = Some(("The project is already being saved".into(), false));
            return;
        }
        if self.shown_run.is_some()
            && self
                .session
                .file
                .as_ref()
                .is_none_or(|file| file.path != path)
        {
            self.status_banner =
                Some(("Save the solved view to its own project file".into(), true));
            self.stay(then);
            return;
        }
        self.session.save_problem = None;
        let submitted = self
            .view()
            .ok_or_else(|| "Open a dataset before you save a project".to_string())
            .and_then(|view| {
                let draft = self.draft(view.clone())?;
                let opened = self.session.file.clone();
                self.jobs
                    .submit_save_project(SaveRequest {
                        path: path.clone(),
                        draft,
                        opened,
                        replace,
                    })
                    .map(|job_id| (job_id, view))
            });
        match submitted {
            Ok((job_id, view)) => {
                self.session.save = Some(PendingSave {
                    job_id,
                    path,
                    view,
                    then,
                });
            }
            Err(error) => self.session.save_problem = Some((path, SaveError::Other(error))),
        }
    }

    pub(super) fn finish_save(&mut self, job_id: u64, result: Result<SavedProject, SaveError>) {
        let Some(save) = self
            .session
            .save
            .take_if(|pending| pending.job_id == job_id)
        else {
            return;
        };
        let saved = match result {
            Ok(saved) => saved,
            Err(error) => {
                self.status_banner = Some((error.to_string(), true));
                self.session.save_problem = Some((save.path, error));
                self.stay(save.then);
                return;
            }
        };
        self.status_banner = Some((
            format!("Saved project to {}", saved.file.path.display()),
            false,
        ));
        if let Some(text) = saved.warning {
            self.messages.push(Message {
                text,
                is_error: true,
            });
        }
        let path = saved.file.path.clone();
        if let Some(autosave) = self.session.own_autosave.take()
            && let Some(file) = &self.session.file
            && let Err(error) = self
                .jobs
                .submit_delete_autosave(file.path.clone(), autosave)
        {
            self.report_autosave_problem(&AutosaveRefusal::Failed(error));
        }
        let mut saved_view = save.view;
        if self.shown_run.is_some() {
            saved_view
                .source_sha256
                .clone_from(&saved.project.source_sha256);
            saved_view.source_kind = saved.project.source_kind;
            self.workflow_project = Some(saved.project);
        } else if let Some(project) = &mut self.workflow_project {
            project.source_path = saved.project.source_path;
            project.extensions = saved.project.extensions;
        }
        self.session.file = Some(saved.file);
        self.session.baseline = Some(TrackedView::Project(Box::new(saved_view)));
        self.session.restored = false;
        self.session.autosaved = None;
        self.session.changed_since = None;
        if let Some(leaving) = save.then {
            self.request(leaving);
        } else if self
            .active_review_project
            .as_ref()
            .is_none_or(|active| *active == path)
        {
            self.review_project(path);
        } else {
            self.reload_comparison_slots(&path);
        }
    }

    pub(super) fn answer(&mut self, choice: UnsavedChoice) {
        let Some(leaving) = self.session.question.take() else {
            return;
        };
        match choice {
            UnsavedChoice::Cancel => self.stay(Some(leaving)),
            UnsavedChoice::Save => match self.save_target() {
                Some(path) => self.save_project_to(path, None, Some(leaving)),
                None => {
                    self.status_banner = Some((
                        "Enter a project file in the Analysis panel, then save".into(),
                        true,
                    ));
                    self.stay(Some(leaving));
                }
            },
            UnsavedChoice::Discard => self.discard_and_leave(Discard {
                view: self.tracked_view(),
                then: leaving,
            }),
        }
    }

    fn leave_discarded(&mut self, discard: Discard) {
        if !self.has_unsaved_work() {
            self.leave(discard.then);
            return;
        }
        if self.tracked_view() != discard.view {
            self.session.question.get_or_insert(discard.then);
            return;
        }
        self.session.discarded = discard.view;
        self.session.undo_due = Some(self.jobs.session());
        self.leave(discard.then);
    }

    pub(super) fn undo_discarded(&mut self) {
        if self.session.may_close || self.another_open_is_pending() {
            return;
        }
        let Some(session) = self.session.undo_due.take() else {
            return;
        };
        if session != self.jobs.session() {
            return;
        }
        if self.session.discarded != self.tracked_view() {
            self.session.discarded = None;
            return;
        }
        if self.session.restored {
            self.session.discarded = None;
            self.session.restored = false;
            self.take_baseline();
            self.report(
                "The autosaved version was deleted. It is still on the screen. Open the project again to see the saved version".into(),
                false,
            );
            return;
        }
        let Some(saved) = &self.session.baseline else {
            return;
        };
        let TrackedView::Project(saved) = saved else {
            let Some(dataset) = self.active_dataset.clone() else {
                return;
            };
            self.outline = PipelineOutline::new();
            self.forget_filter_opacities();
            self.outline
                .sync_source_generation(dataset.source_generation);
            self.run_pipeline_with_options(
                self.requested_quality,
                None,
                Duration::ZERO,
                "Undo discarded changes".into(),
            );
            return;
        };
        let Some(current) = &self.workflow_project else {
            return;
        };
        let mut project = PreviewProject {
            source_path: current.source_path.clone(),
            extensions: current.extensions.clone(),
            ..saved.as_ref().clone()
        };
        if let Ok(filters) = FilterChain::of(saved) {
            let _ = filters.store(&mut project);
        }
        self.hooks.reset_draft();
        self.active_field = Some((project.display_association, project.display_field.clone()));
        self.restore_look(&saved.as_ref().clone());
        self.workflow_project = Some(project.clone());
        self.session.discarded = self.tracked_view();
        if self.shown_run.is_some() {
            if let Some(dataset) = &self.active_dataset {
                self.restore_solver_outline(&project, dataset.source_generation);
                self.run_pipeline_with_options(
                    self.requested_quality,
                    None,
                    Duration::ZERO,
                    "Undo discarded changes".into(),
                );
            }
            return;
        }
        let time_frame = project
            .selected_time
            .and_then(|time| self.time.request_physical_time(time))
            .map(|(index, _, request)| (index, request));
        self.run_shared_workflow(
            project,
            time_frame,
            Duration::ZERO,
            "Undo discarded changes".into(),
        );
    }

    pub(super) fn recovery_is_in_flight(&self, path: &Path) -> bool {
        self.session
            .recovering
            .values()
            .any(|recovering| recovering == path)
    }

    fn protected_jobs(&self) -> Vec<String> {
        let save = self.session.save.as_ref().map(|save| &save.job_id);
        save.into_iter()
            .chain(self.pending_decisions.keys())
            .chain(self.session.recovering.keys())
            .copied()
            .chain(self.jobs.active_exports())
            .map(|job_id| self.jobs.label(job_id).unwrap_or("Earlier work").to_owned())
            .collect()
    }

    pub(super) fn close_when_finished(&mut self) {
        if self.session.closing
            && !self.session.waits_for_an_answer()
            && self.protected_jobs().is_empty()
        {
            self.session.closing = false;
            self.request(Leaving::Close);
        }
    }

    pub(super) fn settle_project_job(&mut self, event: &JobEvent) {
        let failed = match event {
            JobEvent::ProjectRecovered { job_id, result, .. } => {
                self.session.recovering.remove(job_id);
                result.is_err()
            }
            JobEvent::ProposalDecided { result, .. } => result.is_err(),
            _ => false,
        };
        if failed {
            self.session.closing = false;
        }
    }

    pub(super) fn fail_job(&mut self, job_id: u64, error: &str) -> bool {
        if self.jobs.is_export(job_id) {
            self.session.closing = false;
            return false;
        }
        let failed = || AutosaveRefusal::Failed(error.to_owned());
        let is = |job: Option<u64>| job == Some(job_id);
        let checked = [&self.session.viewed, &self.session.reviewed]
            .into_iter()
            .find(|check| is(check.job))
            .map(|check| check.path.clone());
        if is(self.session.save.as_ref().map(|save| save.job_id)) {
            self.finish_save(job_id, Err(SaveError::Other(error.to_owned())));
        } else if is(self
            .session
            .autosave
            .as_ref()
            .map(|autosave| autosave.job_id))
        {
            self.finish_autosave(job_id, Err(failed()));
        } else if is(self.session.deletion.as_ref().map(|(job_id, _)| *job_id)) {
            self.finish_delete_autosave(job_id, Err(failed()));
        } else if let Some(path) = self.pending_decisions.get(&job_id).cloned() {
            self.session.closing = false;
            self.finish_decision(job_id, path, Err(error.to_owned()));
        } else if let Some(path) = self.session.recovering.remove(&job_id) {
            self.session.closing = false;
            self.finish_recovery(path, Err(error.to_owned()));
        } else if is(self.latest_inspect_job_id)
            && let Some(path) = self.active_review_project.clone()
        {
            self.show_review_error(path, error.to_owned());
        } else if is(self.latest_proposals_job_id) {
            self.proposal_review.apply_load_error(error.to_owned());
        } else if let Some(path) = checked {
            let health = ProjectHealth {
                path: path.unwrap_or_default(),
                problems: vec![error.to_owned()],
                ..Default::default()
            };
            self.apply_health(job_id, health);
        } else {
            return self.comparison_panel.fail_loading(job_id, error);
        }
        true
    }

    fn stay(&mut self, instead_of: Option<Leaving>) {
        self.session.closing = false;
        match instead_of {
            Some(Leaving::ShowLoaded(_)) => self.give_up_opening(),
            Some(Leaving::ShowLeaf) => {
                self.session.incoming_leaf = None;
            }
            _ => {}
        }
    }

    fn discard_and_leave(&mut self, discard: Discard) {
        if let Some(autosave) = &mut self.session.autosave {
            autosave.discard_for = Some(discard);
            return;
        }
        let Some((file, autosave)) = self.session.file.clone().zip(self.session.own_autosave)
        else {
            self.leave_discarded(discard);
            return;
        };
        match self.jobs.submit_delete_autosave(file.path, autosave) {
            Ok(job_id) => self.session.deletion = Some((job_id, Some(discard))),
            Err(error) => {
                self.report_autosave_problem(&AutosaveRefusal::Failed(error));
                self.leave_discarded(discard);
            }
        }
    }

    pub(super) fn finish_delete_autosave(
        &mut self,
        job_id: u64,
        result: Result<(), AutosaveRefusal>,
    ) {
        let deletion = self.session.deletion.take_if(|(job, _)| *job == job_id);
        let is_reverted = matches!(deletion, Some((_, None)));
        let is_kept = is_reverted
            && matches!(
                result,
                Err(AutosaveRefusal::Locked { .. } | AutosaveRefusal::Failed(_))
            );
        if deletion.is_some() && !is_kept {
            self.session.own_autosave = None;
            self.session.autosaved = None;
        }
        match result {
            Ok(()) => self.check_health(),
            Err(AutosaveRefusal::AnotherIsWaiting) if is_reverted => self.check_health(),
            Err(AutosaveRefusal::Locked { .. }) if is_reverted => {}
            Err(refusal) => self.report_autosave_problem(&refusal),
        }
        if let Some((_, Some(discard))) = deletion {
            self.leave_discarded(discard);
        }
    }

    fn delete_reverted_autosave(&mut self, now: Instant) {
        let waits = self.session.waits_for_an_answer()
            || self.session.autosave.is_some()
            || self.session.next_deletion.is_some_and(|due| now < due);
        let (Some(file), Some(autosave)) = (&self.session.file, self.session.own_autosave) else {
            return;
        };
        if waits {
            return;
        }
        self.session.next_deletion = Some(now + AUTOSAVE_RETRY);
        match self
            .jobs
            .submit_delete_autosave(file.path.clone(), autosave)
        {
            Ok(job_id) => self.session.deletion = Some((job_id, None)),
            Err(error) => self.report_autosave_problem(&AutosaveRefusal::Failed(error)),
        }
    }

    pub(super) fn delete_late_autosave(&mut self, path: PathBuf, saved_at_ms: u64) {
        let opening = self.session.opening.as_ref();
        let is_shown = [
            self.session.own_autosave,
            opening.and_then(|opening| opening.autosave),
        ]
        .contains(&Some(saved_at_ms));
        if !is_shown && let Err(error) = self.jobs.submit_delete_autosave(path, saved_at_ms) {
            self.report_autosave_problem(&AutosaveRefusal::Failed(error));
        }
    }

    fn report_autosave_problem(&mut self, refusal: &AutosaveRefusal) {
        let message = Message {
            text: format!("The autosaved version could not be updated: {refusal}"),
            is_error: true,
        };
        if !self.messages.contains(&message) {
            self.messages.push(message);
        }
    }

    pub(super) fn tick_autosave(&mut self, now: Instant) {
        if self.session.file.is_none() || self.session.next_check.is_some_and(|due| now < due) {
            return;
        }
        self.session.next_check = Some(now + CHECK_EVERY);
        if !self.has_unsaved_work() {
            self.session.changed_since = None;
            self.session.refused_autosaves = 0;
            self.delete_reverted_autosave(now);
            return;
        }
        let since = *self.session.changed_since.get_or_insert(now);
        let waits = self.session.save.is_some()
            || self.session.autosave.is_some()
            || self.session.deletion.is_some()
            || self.session.question.is_some()
            || self.session.next_autosave.is_some_and(|due| now < due)
            || now.duration_since(since) < AUTOSAVE_AFTER;
        let (Some(file), Some(view)) = (self.session.file.clone(), self.view()) else {
            return;
        };
        if waits || self.session.autosaved.as_ref() == Some(&view) {
            return;
        }
        self.session.next_autosave = Some(now + AUTOSAVE_AFTER);
        let submitted = self.draft(view.clone()).and_then(|draft| {
            self.jobs
                .submit_autosave(file, draft, self.session.own_autosave)
        });
        match submitted {
            Ok(job_id) => {
                self.session.autosave = Some(PendingAutosave {
                    job_id,
                    view,
                    discard_for: None,
                });
            }
            Err(error) => self.report_autosave_problem(&AutosaveRefusal::Failed(error)),
        }
    }

    pub(super) fn finish_autosave(&mut self, job_id: u64, result: Result<u64, AutosaveRefusal>) {
        let Some(autosave) = self
            .session
            .autosave
            .take_if(|pending| pending.job_id == job_id)
        else {
            return;
        };
        match result {
            Ok(saved_at_ms) => {
                self.session.own_autosave = Some(saved_at_ms);
                self.session.autosaved = Some(autosave.view);
                self.session.refused_autosaves = 0;
            }
            Err(AutosaveRefusal::Locked { .. }) => {
                self.session.refused_autosaves += 1;
                self.session.next_autosave = Some(Instant::now() + AUTOSAVE_RETRY);
            }
            Err(refusal) => {
                self.report_autosave_problem(&refusal);
                self.check_health();
            }
        }
        if let Some(discard) = autosave.discard_for {
            self.discard_and_leave(discard);
        }
    }

    pub(super) fn check_health(&mut self) {
        let viewed = self.session.file.as_ref().map(|file| file.path.clone());
        let reviewed = self
            .active_review_project
            .clone()
            .filter(|path| Some(path) != viewed.as_ref());
        let earlier = std::mem::take(&mut self.session.viewed);
        self.session.viewed = self.start_check(viewed, earlier);
        let earlier = std::mem::take(&mut self.session.reviewed);
        self.session.reviewed = self.start_check(reviewed, earlier);
    }

    fn start_check(&mut self, path: Option<PathBuf>, earlier: ProjectCheck) -> ProjectCheck {
        let Some(path) = path else {
            return ProjectCheck::default();
        };
        let health = earlier.health.filter(|health| health.path == path);
        let job = match self.jobs.submit_inspect_health(path.clone()) {
            Ok(job_id) => Some(job_id),
            Err(error) => {
                self.status_banner = Some((error, true));
                None
            }
        };
        ProjectCheck {
            path: Some(path),
            job,
            health,
        }
    }

    pub(super) fn check_viewed_health(&mut self) {
        let path = self.session.file.as_ref().map(|file| &file.path);
        if path.is_some() && path != self.session.reviewed.path.as_ref() {
            self.check_health();
        }
    }

    pub(super) fn apply_health(&mut self, job_id: u64, health: ProjectHealth) {
        for check in [&mut self.session.viewed, &mut self.session.reviewed] {
            if check.job == Some(job_id) {
                check.job = None;
                check.health = Some(health);
                return;
            }
        }
    }

    fn shown_health(&self) -> Vec<&ProjectHealth> {
        let mut shown: Vec<&ProjectHealth> = Vec::new();
        for check in [&self.session.viewed, &self.session.reviewed] {
            if let Some(health) = &check.health
                && shown.iter().all(|earlier| earlier.path != health.path)
            {
                shown.push(health);
            }
        }
        shown
    }

    pub(super) fn finish_recovery(&mut self, path: PathBuf, result: Result<String, String>) {
        let recovered = result.is_ok();
        if recovered {
            self.session
                .save_problem
                .take_if(|(target, _)| *target == path);
        }
        let shown = self
            .session
            .file
            .as_ref()
            .is_some_and(|file| file.path == path);
        let reviewed = self.active_review_project.as_ref() == Some(&path);
        let (text, is_error) = match result {
            Ok(text) => (text, false),
            Err(error) => (error, true),
        };
        let superseded = self.another_open_is_pending() || !(shown || reviewed);
        let text = if !superseded {
            text
        } else {
            format!("{}: {text}", path.display())
        };
        self.report(text, is_error);
        if superseded {
            self.reload_comparison_slots(&path);
        } else if recovered && !self.has_unsaved_work() && self.session.save.is_none() {
            self.open_pipeline_project(path);
        } else if reviewed {
            self.review_project(path);
        } else {
            self.check_health();
        }
    }

    pub(super) fn notices(&self) -> Vec<Notice> {
        let mut notices = Vec::new();
        if let Some(change) = &self.watching.source_warning {
            notices.push(opened_source_notice(change));
        }
        let closes_after_the_save = self
            .session
            .save
            .as_ref()
            .is_some_and(|save| save.then == Some(Leaving::Close));
        if self.session.closing || closes_after_the_save {
            notices.push(closing_notice(&self.protected_jobs()));
        }
        if let Some(file) = &self.session.file
            && self.session.refused_autosaves >= AUTOSAVES_REFUSED_IN_SILENCE
        {
            notices.push(unprotected_notice(&file.path));
        }
        if let Some((path, error)) = &self.session.save_problem {
            notices.push(save_notice(path, error));
        }
        let shown = self.shown_health();
        let names = match shown[..] {
            [viewed, reviewed] => shown_paths(Some(&viewed.path), Some(&reviewed.path)).to_vec(),
            _ => Vec::new(),
        };
        for (index, health) in shown.into_iter().enumerate() {
            let mut health = health.clone();
            health.autosave = health
                .autosave
                .filter(|found| Some(found.saved_at_ms) != self.session.own_autosave);
            notices.extend(health_notices(
                &health,
                names.get(index).map(String::as_str),
            ));
        }
        notices
    }

    pub(super) fn follow_notice(&mut self, project: &Path, action: NoticeAction) {
        let autosave = self
            .shown_health()
            .into_iter()
            .find(|health| health.path == project)
            .and_then(|health| health.autosave.clone());
        match action {
            NoticeAction::CheckAgain => match self.active_review_project.clone() {
                Some(path) if path == project => self.review_project(path),
                _ => self.check_health(),
            },
            NoticeAction::FindSource => self.trigger_native_open(),
            NoticeAction::Recover => {
                match self.jobs.submit_recover_project(project.to_path_buf()) {
                    Ok(job_id) => {
                        self.session
                            .recovering
                            .insert(job_id, project.to_path_buf());
                    }
                    Err(error) => self.status_banner = Some((error, true)),
                }
            }
            NoticeAction::OpenAutosave => {
                if let Some(autosave) = autosave {
                    self.request(Leaving::OpenAutosave(Box::new(autosave)));
                }
            }
            NoticeAction::DeleteAutosave => {
                if let Some(autosave) = autosave
                    && let Err(error) = self
                        .jobs
                        .submit_delete_autosave(autosave.file.path, autosave.saved_at_ms)
                {
                    self.status_banner = Some((error, true));
                }
            }
            NoticeAction::SaveAgain => {
                if let Some((path, _)) = self.session.save_problem.take() {
                    self.save_project_to(path, None, None);
                }
            }
            NoticeAction::ReplaceStored => {
                if let Some((
                    path,
                    SaveError::ChangedOnDisk { found } | SaveError::AlreadyExists { found, .. },
                )) = self.session.save_problem.take()
                {
                    self.save_project_to(path, Some(found), None);
                }
            }
            NoticeAction::OpenStored => {
                if let Some((path, _)) = self.session.save_problem.take() {
                    self.request_open(path);
                }
            }
            NoticeAction::CloseSaveProblem => self.session.save_problem = None,
            NoticeAction::CloseNow => self.session.may_close = true,
            NoticeAction::StayOpen => {
                self.session.closing = false;
                if let Some(save) = &mut self.session.save {
                    save.then.take_if(|then| *then == Leaving::Close);
                }
            }
        }
    }

    pub(super) fn guard_close(&mut self, ctx: &egui::Context) {
        quit::set_work_at_risk(!self.smoke_mode && self.has_work_at_risk());
        let closing = ctx.input(|input| input.viewport().close_requested());
        let quitting = quit::take_request();
        if (closing || quitting) && !self.smoke_mode && !self.session.may_close {
            self.request(Leaving::Close);
        }
        if self.session.may_close {
            if !closing {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if closing && !self.smoke_mode {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
    }

    fn has_work_at_risk(&self) -> bool {
        !self.protected_jobs().is_empty()
            || self.has_unsaved_work()
            || self.session.own_autosave.is_some()
            || self.session.autosave.is_some()
    }
}

fn same_saved_view(first: &PreviewProject, second: &PreviewProject) -> bool {
    let view = |project: &PreviewProject| {
        let mut core = project.clone();
        core.source_path.clear();
        core.source_sha256.clear();
        core.extensions = ManifestExtensions::default();
        (
            core,
            project.extensions.get(FILTERS_EXTENSION),
            project.extensions.get(DESKTOP_VIEW_EXTENSION),
        )
    };
    let mut second = second.clone();
    second.source_kind = first.source_kind;
    view(first) == view(&second)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnsavedChoice {
    Save,
    Discard,
    Cancel,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::collect_text_rects;
    use crate::project_persistence::{autosave_project, save_project, tests::Folder};
    use isogaze_core::autosave::autosave_path_for;
    use isogaze_core::journal::append_edit;
    use isogaze_core::project_lock::ProjectLock;

    fn settle(app: &mut DesktopApp) {
        crate::app::tests::wait_desktop_idle(app, 30);
    }

    fn opened(folder: &Folder) -> DesktopApp {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".to_string(),
            false,
        );
        app.request_open(folder.manifest());
        settle(&mut app);
        assert_eq!(app.session.file.as_ref().unwrap().path, folder.manifest());
        assert!(!app.has_unsaved_work());
        app
    }

    #[test]
    fn a_viewable_adapter_source_reports_why_saving_is_disabled() {
        if std::env::var_os("ISOGAZE_VTK_PYTHON").is_none() {
            isogaze_test_support::skip(
                "the adapter save availability test: set ISOGAZE_VTK_PYTHON",
            );
            return;
        }
        let folder = Folder::new("large-adapter-save-unavailable");
        let path = folder.0.join("large.e");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-04/tetra-stress.e");
        std::fs::copy(fixture, &path).unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(5 << 30)
            .unwrap();

        let mut app = crate::app::inside::tests::opened("f-cube.vtu");
        app.request_open(path.clone());
        settle(&mut app);
        assert_eq!(app.source_path.as_ref(), Some(&path));
        assert!(app.active_dataset.is_some());
        assert!(
            app.save_unavailable_reason()
                .unwrap()
                .contains("size limit")
        );
        assert!(
            app.messages
                .iter()
                .any(|message| message.text.contains("size limit"))
        );
        app.trigger_save_project();
        assert!(app.status_banner.as_ref().unwrap().0.contains("size limit"));
        assert!(app.session.save.is_none());
        assert!(!path.with_extension("isogaze.json").exists());

        app.add_default_filter("clip");
        settle(&mut app);
        assert!(app.has_unsaved_work());
    }

    #[test]
    fn imported_project_preserves_view_and_can_recover_unsaved_filters() {
        let folder = Folder::new("imported-recovery");
        let source = folder.0.join("panel.obj");
        std::fs::write(&source, "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n").unwrap();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.request_open(source);
        settle(&mut app);
        app.add_default_filter("clip");
        app.outline.set_visible(NodeId(1), false);
        let saved = app.outline.saved_filters();
        assert!(app.has_unsaved_work());
        app.save_project_to(folder.manifest(), None, None);
        settle(&mut app);
        assert_eq!(folder.stored().schema_version, 2);
        assert!(!app.has_unsaved_work());

        let mut app = opened(&folder);
        assert_eq!(app.outline.saved_filters(), saved);
        app.outline.select_node(NodeId(1));
        app.add_default_filter("slice");
        let pending = app.outline.saved_filters();
        assert!(app.has_unsaved_work());
        autosave(&mut app);
        app.request(Leaving::Close);
        assert!(app.session.waits_for_an_answer());
        assert!(!app.session.may_close);

        let mut recovered = opened(&folder);
        assert!(offers(&recovered, NoticeAction::OpenAutosave));
        follow(&mut recovered, NoticeAction::OpenAutosave);
        settle(&mut recovered);
        assert_eq!(recovered.outline.saved_filters(), pending);
        assert!(recovered.has_unsaved_work());
        assert_eq!(FilterChain::of(&folder.stored()).unwrap(), saved);
    }

    #[test]
    fn chained_filters_are_unsaved_work_and_come_back_from_the_project() {
        let folder = Folder::new("chained-filters");
        folder.save("chain");
        let mut app = opened(&folder);
        app.outline.select_node(NodeId(3));
        app.add_default_filter("contour");
        app.outline.set_visible(NodeId(3), false);
        app.outline.set_input(NodeId(6), NodeId(5)).unwrap();
        assert!(app.has_unsaved_work());
        app.save_project_to(folder.manifest(), None, None);
        settle(&mut app);
        assert!(!app.has_unsaved_work(), "{:?}", app.status_banner);
        let saved = app.outline.saved_filters();

        let again = opened(&folder);
        assert_eq!(again.outline.saved_filters(), saved);
        assert_eq!(again.outline.input_of(NodeId(7)), Some(NodeId(3)));
        assert!(!again.outline.is_visible(NodeId(3)));
        assert!(matches!(
            again.committed_outputs.as_ref().unwrap().output[&NodeId(7)],
            ExecutionOutput::Contour(_)
        ));

        app.outline.set_input(NodeId(6), NodeId(1)).unwrap();
        app.outline.remove_node(NodeId(7)).unwrap();
        app.save_project_to(folder.manifest(), None, None);
        settle(&mut app);
        let saved = app.outline.saved_filters();
        assert!(saved.inputs.is_empty() && saved.nodes.is_empty());
        assert_eq!(opened(&folder).outline.saved_filters(), saved);
    }

    #[test]
    fn a_click_on_the_trust_line_opens_the_evidence_beside_the_picture() {
        let folder = Folder::new("trust-line");
        folder.save("trust");
        let mut app = opened(&folder);
        let words = crate::design::TrustState::NotChecked("").summary();
        let ctx = egui::Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        let mut pass = |app: &mut DesktopApp, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1440.0, 900.0),
                )),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| eframe::App::ui(app, ui, &mut frame));
            output.textures_delta.clear();
            collect_text_rects(&output.shapes)
        };
        for _ in 0..3 {
            pass(&mut app, Vec::new());
        }
        let shown = pass(&mut app, Vec::new());
        let place = shown
            .iter()
            .find(|(text, _)| text.starts_with(&words))
            .unwrap_or_else(|| panic!("{words} is not in {shown:?}"))
            .1
            .center();
        pass(&mut app, vec![egui::Event::PointerMoved(place)]);
        for pressed in [true, false] {
            pass(
                &mut app,
                vec![egui::Event::PointerButton {
                    pos: place,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert!(app.area_state.right_drawer_open);
        assert_eq!(
            app.area_state.right_drawer_tab,
            work_areas::ReviewTab::Evidence
        );
        assert_eq!(app.area_state.active, work_areas::WorkArea::Results);
    }

    #[test]
    fn a_project_with_a_removed_and_a_failed_filter_marks_the_failed_filter() {
        let folder = Folder::new("failed-filter");
        folder.save("failed");
        let mut project = PreviewProject::load_safe(folder.manifest())
            .unwrap()
            .project;
        let chain: FilterChain = serde_json::from_str(
            r#"{"nodes":[{"id":7,"input":1,"kind":"contour","field":"absent","value":1},
                {"id":8,"input":7,"kind":"surface"}],"removed":[4]}"#,
        )
        .unwrap();
        chain.store(&mut project).unwrap();
        project.save_atomic(folder.manifest()).unwrap();
        let app = opened(&folder);
        let status = |id| app.outline.node_status(NodeId(id));
        assert_eq!(status(3), NodeStatus::Committed);
        assert!(app.outline.nodes().iter().all(|node| node.id != NodeId(4)));
        assert_eq!(status(7), NodeStatus::Failed);
        assert_eq!(status(8), NodeStatus::Skipped);
        assert!(!app.outline.is_draft_dirty());
    }

    #[test]
    fn hiding_the_model_shows_the_filters_and_keeps_the_camera_frame() {
        let folder = Folder::new("visible-nodes");
        folder.save("visible");
        let mut app = opened(&folder);
        let whole = app.render_snapshot.clone().unwrap();
        assert!(whole.layers.is_empty());
        app.outline.select_node(NodeId(3));
        app.add_default_filter("contour");
        app.run_pipeline_with_options(RenderQuality::Exact, None, Duration::ZERO, "Run".into());
        settle(&mut app);
        let chained = app.render_snapshot.clone().unwrap();
        assert_eq!(chained.layers.len(), 1, "{:?}", app.status_banner);
        assert!(
            chained.layers[0]
                .dataset
                .cells
                .types
                .iter()
                .all(|kind| *kind == 4)
        );
        assert_eq!(chained.dataset.cells.types[..], [12]);

        app.outline.set_visible(NodeId(1), false);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let sliced = app.render_snapshot.clone().unwrap();
        assert_eq!(
            (sliced.origin_f64, sliced.radius),
            (whole.origin_f64, whole.radius)
        );
        assert!(sliced.dataset.cells.types.iter().all(|kind| *kind != 12));

        for id in [3, 4, 7] {
            app.outline.set_visible(NodeId(id), false);
        }
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert!(app.render_snapshot.as_ref().unwrap().triangles.is_empty());
        app.outline.set_visible(NodeId(5), true);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert_eq!(app.render_snapshot.as_ref().unwrap().triangles.len(), 12);

        app.outline.select_node(NodeId(5));
        app.add_default_filter("surface");
        assert!(!app.outline.is_visible(NodeId(5)));
        assert_eq!(app.render_snapshot.as_ref().unwrap().triangles.len(), 12);
    }

    fn edit(app: &mut DesktopApp, name: &str) {
        app.workflow_project.as_mut().unwrap().name = name.into();
        assert!(app.has_unsaved_work());
    }

    fn shown_name(app: &DesktopApp) -> &str {
        &app.workflow_project.as_ref().unwrap().name
    }

    fn autosave(app: &mut DesktopApp) {
        app.session.next_check = None;
        app.session.next_autosave = None;
        let start = Instant::now();
        app.tick_autosave(start);
        app.tick_autosave(start + AUTOSAVE_AFTER + CHECK_EVERY);
        settle(app);
    }

    fn follow(app: &mut DesktopApp, action: NoticeAction) {
        let notice = app
            .notices()
            .into_iter()
            .find(|notice| notice.actions.contains(&action));
        let project = notice.map_or_else(
            || app.session.file.as_ref().unwrap().path.clone(),
            |notice| notice.project,
        );
        app.follow_notice(&project, action);
    }

    fn offers(app: &DesktopApp, action: NoticeAction) -> bool {
        app.notices()
            .iter()
            .any(|notice| notice.actions.contains(&action))
    }

    #[test]
    #[ignore = "requires a disposable copy of a completed solver project"]
    fn a_completed_solver_project_recovers_its_view_without_changing_verification() {
        let path = PathBuf::from(
            std::env::var_os("ISOGAZE_TEST_SOLVED_PROJECT_COPY")
                .expect("path to a disposable copy"),
        )
        .canonicalize()
        .unwrap();
        let before = crate::project_review::review_project(&path).unwrap();
        let solution = before
            .inspection
            .finished_solution()
            .expect("completed solve");
        assert!(
            before
                .inspection
                .stages
                .iter()
                .all(|stage| stage.state == isogaze_pipeline::StageInspectionState::Completed)
        );
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.request_open(path.clone());
        settle(&mut app);
        assert_eq!(app.session.file.as_ref().unwrap().path, path);
        assert_eq!(app.source_path.as_ref(), Some(&solution.path));
        assert!(!app.has_unsaved_work());
        app.add_default_filter("streamlines");
        app.add_default_filter("clip");
        settle(&mut app);
        let filters = app.outline.saved_filters();
        assert!(filters.nodes.len() >= 2);
        autosave(&mut app);
        assert!(autosave_path_for(&path).exists());
        assert_eq!(
            crate::project_review::review_project(&path).unwrap().digest,
            before.digest
        );
        drop(app);

        let mut recovered = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        recovered.request_open(path.clone());
        settle(&mut recovered);
        assert!(
            offers(&recovered, NoticeAction::OpenAutosave),
            "{:?}",
            recovered.notices()
        );
        follow(&mut recovered, NoticeAction::OpenAutosave);
        settle(&mut recovered);
        assert_eq!(recovered.source_path.as_ref(), Some(&solution.path));
        assert_eq!(recovered.outline.saved_filters(), filters);
        assert!(recovered.has_unsaved_work());
        recovered.trigger_save_project();
        settle(&mut recovered);
        assert!(!recovered.has_unsaved_work());
        assert!(!autosave_path_for(&path).exists());

        let after = crate::project_review::review_project(&path).unwrap();
        assert_eq!(before.inspection, after.inspection);
        assert_eq!(before.report, after.report);
        assert_eq!(after.inspection.finished_solution(), Some(solution));
        for key in ["agent_scope", "pipeline", "latest_solve_verification"] {
            assert_eq!(
                after.loaded.project.extensions.get(key),
                before.loaded.project.extensions.get(key)
            );
        }
        assert_eq!(
            after.loaded.project.source_path,
            before.loaded.project.source_path
        );
        assert_eq!(
            after.loaded.project.source_sha256,
            before.loaded.project.source_sha256
        );
        assert_eq!(FilterChain::of(&after.loaded.project).unwrap(), filters);
    }

    #[test]
    fn a_dataset_in_a_target_directory_defaults_to_a_project_outside_it() {
        let folder = Folder::new("save-outside-target");
        let target = folder.0.join("target");
        std::fs::create_dir(&target).unwrap();
        let source = target.join("cube.vtu");
        std::fs::copy(folder.0.join("cube.vtu"), &source).unwrap();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.request_open(source.clone());
        settle(&mut app);
        let path = folder.0.join("cube.isogaze.json");
        assert_eq!(app.save_target(), Some(path.clone()));
        app.trigger_save_project();
        settle(&mut app);
        let saved = PreviewProject::load_safe(path).unwrap();
        assert_eq!(saved.resolved_source_path, source);
        assert_eq!(saved.project.source_path, "target/cube.vtu");
    }

    #[test]
    fn a_save_writes_the_open_file_and_removes_only_its_own_autosave() {
        let folder = Folder::new("app-save");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "edited");
        autosave(&mut app);
        assert_eq!(folder.stored().name, "saved");
        assert!(autosave_path_for(&folder.manifest()).exists());
        assert!(!offers(&app, NoticeAction::OpenAutosave));

        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(folder.stored().name, "edited");
        assert!(!app.has_unsaved_work());
        assert!(!autosave_path_for(&folder.manifest()).exists());

        edit(&mut app, "edited again");
        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(folder.stored().name, "edited again");
        assert!(app.notices().is_empty(), "{:?}", app.notices());
    }

    #[test]
    fn a_saved_project_holds_the_displayed_time() {
        let folder = Folder::new("app-time");
        let series =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/time-series");
        for entry in std::fs::read_dir(series).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), folder.0.join(entry.file_name())).unwrap();
        }
        let source = isogaze_core::workflow::open_source(folder.0.join("f-time.pvd")).unwrap();
        let project = default_project_for_source(&source, folder.manifest()).unwrap();
        project.save_atomic(folder.manifest()).unwrap();
        let mut app = opened(&folder);
        let before = app.time.display_state().displayed_index;

        let frame = app.time.request_index(2).map(|(index, _, id)| (index, id));
        app.run_pipeline_with_options(app.requested_quality, frame, Duration::ZERO, "Step".into());
        settle(&mut app);
        let shown = app.time.display_state();
        assert_ne!(shown.displayed_index, before);
        assert!(app.has_unsaved_work());
        app.trigger_save_project();
        settle(&mut app);
        assert!(!app.has_unsaved_work());
        assert_eq!(folder.stored().selected_time, shown.displayed_time);
        assert_eq!(
            Some(folder.stored().selected_frame_index),
            shown.displayed_index
        );

        let reopened = opened(&folder);
        assert_eq!(
            reopened.time.display_state().displayed_time,
            shown.displayed_time
        );
    }

    #[test]
    fn an_edit_made_while_a_save_runs_stays_unsaved() {
        let folder = Folder::new("app-edit-during-save");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "first");
        app.trigger_save_project();
        edit(&mut app, "second");
        settle(&mut app);
        assert_eq!(folder.stored().name, "first");
        assert_eq!(shown_name(&app), "second");
        assert!(app.has_unsaved_work());
    }

    #[test]
    fn unsaved_work_is_left_only_after_an_answer() {
        let folder = Folder::new("app-leave");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "edited");
        autosave(&mut app);

        app.trigger_reopen_project();
        settle(&mut app);
        assert_eq!(shown_name(&app), "edited");
        app.answer(UnsavedChoice::Cancel);
        settle(&mut app);
        assert_eq!(shown_name(&app), "edited");
        assert!(autosave_path_for(&folder.manifest()).exists());

        app.trigger_reopen_project();
        app.answer(UnsavedChoice::Save);
        settle(&mut app);
        assert_eq!(folder.stored().name, "edited");
        assert_eq!(shown_name(&app), "edited");
        assert!(!app.has_unsaved_work());

        edit(&mut app, "unwanted");
        autosave(&mut app);
        app.trigger_reopen_project();
        app.answer(UnsavedChoice::Discard);
        settle(&mut app);
        assert_eq!(shown_name(&app), "edited");
        assert!(!app.has_unsaved_work());
        assert!(!autosave_path_for(&folder.manifest()).exists());
    }

    #[test]
    fn a_refused_save_does_not_leave_the_unsaved_work() {
        let folder = Folder::new("app-refused");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "edited");
        let lock = ProjectLock::try_acquire(&folder.manifest()).unwrap();
        app.request(Leaving::Close);
        app.answer(UnsavedChoice::Save);
        settle(&mut app);
        assert!(!app.session.may_close);
        assert!(app.has_unsaved_work());
        assert!(offers(&app, NoticeAction::SaveAgain));
        drop(lock);
        follow(&mut app, NoticeAction::SaveAgain);
        settle(&mut app);
        assert_eq!(folder.stored().name, "edited");
        assert!(app.notices().is_empty(), "{:?}", app.notices());
    }

    #[test]
    fn closing_the_window_waits_for_an_answer() {
        let folder = Folder::new("app-close");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "edited");
        let close = |app: &mut DesktopApp| {
            let mut raw = egui::RawInput::default();
            raw.viewports
                .entry(egui::ViewportId::ROOT)
                .or_default()
                .events
                .push(egui::ViewportEvent::Close);
            let mut output = egui::Context::default().run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                app.guard_close(&ctx);
            });
            output.textures_delta.clear();
            output.viewport_output[&egui::ViewportId::ROOT]
                .commands
                .contains(&egui::ViewportCommand::CancelClose)
        };
        assert!(close(&mut app));
        assert_eq!(app.session.question, Some(Leaving::Close));
        app.answer(UnsavedChoice::Discard);
        settle(&mut app);
        assert!(app.session.may_close);
        assert!(!close(&mut app));
    }

    #[test]
    fn an_available_autosave_opens_as_unsaved_work() {
        let folder = Folder::new("app-autosave");
        let file = folder.save("saved");
        autosave_project(&file, folder.draft("rescued"), None).unwrap();
        let mut app = opened(&folder);
        assert_eq!(shown_name(&app), "saved");
        assert!(offers(&app, NoticeAction::OpenAutosave));

        edit(&mut app, "mine");
        autosave(&mut app);
        assert!(offers(&app, NoticeAction::OpenAutosave));
        follow(&mut app, NoticeAction::OpenAutosave);
        assert!(app.session.question.is_some());
        app.answer(UnsavedChoice::Discard);
        settle(&mut app);
        assert_eq!(shown_name(&app), "rescued");
        assert!(app.has_unsaved_work());
        assert_eq!(folder.stored().name, "saved");

        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(folder.stored().name, "rescued");
        assert!(!autosave_path_for(&folder.manifest()).exists());
    }

    #[test]
    fn work_of_another_program_is_replaced_only_on_request() {
        let folder = Folder::new("app-changed");
        let file = folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        save_project(SaveRequest {
            path: folder.manifest(),
            draft: folder.draft("theirs"),
            opened: Some(file),
            replace: None,
        })
        .unwrap();
        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(folder.stored().name, "theirs");
        assert_eq!(shown_name(&app), "mine");
        assert!(offers(&app, NoticeAction::OpenStored));
        follow(&mut app, NoticeAction::ReplaceStored);
        settle(&mut app);
        assert_eq!(folder.stored().name, "mine");
    }

    #[test]
    fn recovery_is_offered_and_keeps_unsaved_work() {
        let folder = Folder::new("app-recovery");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        append_edit(&folder.manifest(), &folder.project("pending"), "edit").unwrap();
        app.trigger_save_project();
        settle(&mut app);
        assert!(offers(&app, NoticeAction::Recover));
        follow(&mut app, NoticeAction::Recover);
        settle(&mut app);
        assert_eq!(folder.stored().name, "pending");
        assert_eq!(shown_name(&app), "mine");
        assert!(app.has_unsaved_work());
        assert!(!offers(&app, NoticeAction::Recover));
    }

    #[test]
    fn a_partly_failed_recovery_is_shown_as_an_error() {
        let folder = Folder::new("app-part-way");
        folder.save("saved");
        let store = isogaze_pipeline::StageStore::path_for(&folder.manifest());
        std::fs::create_dir(&store).unwrap();
        std::fs::write(store.join("active-staging.json"), "damaged").unwrap();
        let mut app = opened(&folder);
        assert!(offers(&app, NoticeAction::Recover));
        follow(&mut app, NoticeAction::Recover);
        settle(&mut app);
        let [message] = &app.messages[..] else {
            panic!("{:?}", app.messages)
        };
        assert!(message.is_error);
        assert!(message.text.starts_with("Recovery is not complete"));
        assert!(!message.text.to_lowercase().contains("recovered"));
        assert!(offers(&app, NoticeAction::Recover));
    }

    #[test]
    fn notices_and_the_question_can_be_read_and_clicked() {
        let folder = Folder::new("app-drawn");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        app.session.save_problem = Some((folder.manifest(), SaveError::Locked { pid: Some(7) }));
        app.request(Leaving::Close);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut names = Vec::new();
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.show_notices(ui);
                let ctx = ui.ctx().clone();
                app.show_unsaved_question(&ctx);
            });
            output.textures_delta.clear();
            names = output
                .platform_output
                .accesskit_update
                .unwrap()
                .nodes
                .into_iter()
                .filter_map(|(_, node)| node.label().or(node.value()).map(str::to_owned))
                .collect();
        }
        for name in [
            "Try to save again",
            "Not now",
            "Save changes",
            "Discard changes",
            "Cancel",
        ] {
            assert!(names.iter().any(|found| found == name), "{name}: {names:?}");
        }
        assert!(names.iter().any(|text| text.contains("process 7")));
    }

    fn second_dataset(folder: &Folder) -> PathBuf {
        let path = folder.0.join("other.vtu");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-mesh.vtu"),
            &path,
        )
        .unwrap();
        path
    }

    #[test]
    fn a_save_during_an_open_belongs_to_the_project_that_was_shown() {
        let folder = Folder::new("save-during-open");
        folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        app.request_open(other.clone());
        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(app.source_path, Some(other));
        if app.session.file.is_some() {
            app.trigger_save_project();
            settle(&mut app);
        }
        assert_eq!(folder.stored().source_path, "cube.vtu");
    }

    #[test]
    fn work_done_while_a_dataset_loads_is_asked_about() {
        let folder = Folder::new("edit-during-open");
        folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        for keep in [true, false] {
            app.request_open(other.clone());
            edit(&mut app, "precious");
            settle(&mut app);
            assert_eq!(shown_name(&app), "precious");
            assert!(app.session.question.is_some());
            app.answer(if keep {
                UnsavedChoice::Cancel
            } else {
                UnsavedChoice::Discard
            });
            settle(&mut app);
            assert_eq!(app.source_path.as_ref() == Some(&other), !keep);
            assert_eq!(app.session.file.is_some(), keep);
            assert_eq!(
                app.workflow_project.as_ref().unwrap().source_sha256,
                app.opened_source.as_ref().unwrap().sha256()
            );
        }
        assert_eq!(folder.stored().name, "saved");
    }

    #[test]
    fn a_failed_open_changes_nothing_that_is_shown() {
        let folder = Folder::new("failed-open");
        folder.save("saved");
        let other = second_dataset(&folder);
        let source = isogaze_core::workflow::open_source(&other).unwrap();
        let path = folder.0.join("b.json");
        let mut project = default_project_for_source(&source, &path).unwrap();
        let mut app = opened(&folder);
        let before = app.view();
        project.display_field = "temperature_of_b".into();
        project.save_atomic(&path).unwrap();
        std::fs::write(&other, "broken").unwrap();
        app.request_open(path);
        settle(&mut app);
        assert_eq!(app.view(), before);
        assert!(!app.has_unsaved_work());
        assert!(app.status_banner.as_ref().unwrap().1);
        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(folder.stored().display_field, before.unwrap().display_field);
    }

    #[test]
    fn a_late_result_of_the_dataset_before_changes_nothing() {
        let folder = Folder::new("late-workflow");
        folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        let old = app.workflow_project.clone().unwrap();
        app.request_open(other);
        app.run_shared_workflow(old, None, Duration::ZERO, "old".into());
        settle(&mut app);
        let source = app.opened_source.as_ref().unwrap().sha256().to_string();
        assert_eq!(app.workflow_project.as_ref().unwrap().source_sha256, source);
        assert!(!app.has_unsaved_work());
    }

    #[test]
    fn a_late_recovery_does_not_take_the_view_back() {
        let folder = Folder::new("late-recovery");
        folder.save("saved");
        let next = Folder::new("late-recovery-next");
        next.save("next");
        let mut app = opened(&folder);
        follow(&mut app, NoticeAction::Recover);
        app.request_open(next.manifest());
        settle(&mut app);
        assert_eq!(app.session.file.as_ref().unwrap().path, next.manifest());
        assert_eq!(app.active_review_project, Some(next.manifest()));
        assert!(
            app.messages[0]
                .text
                .contains(&folder.manifest().display().to_string())
        );
    }

    #[test]
    fn edits_count_as_unsaved_when_the_first_run_fails() {
        let folder = Folder::new("first-run-fails");
        let mut project = folder.project("saved");
        let field = std::mem::replace(&mut project.slice.field, "missing_field".into());
        project.save_atomic(folder.manifest()).unwrap();
        let mut app = opened(&folder);
        edit(&mut app, "repaired");
        let mut fixed = app.workflow_project.clone().unwrap();
        fixed.slice.field = field;
        app.run_shared_workflow(fixed, None, Duration::ZERO, "fixed".into());
        settle(&mut app);
        assert_eq!(shown_name(&app), "repaired");
        assert!(app.has_unsaved_work());
    }

    #[test]
    fn discarded_work_leaves_the_screen_when_no_dataset_replaces_it() {
        let folder = Folder::new("discard-pipeline");
        folder.save("saved");
        let next = Folder::new("discard-pipeline-next");
        let mut project = next.project("next");
        project
            .extensions
            .insert(
                "pipeline",
                r#"{"mesh":"mesh.json","case":"case.json","wall_time_s":10}"#,
            )
            .unwrap();
        project.save_atomic(next.manifest()).unwrap();
        let mut app = opened(&folder);
        edit(&mut app, "unwanted");
        app.request_open(next.manifest());
        app.answer(UnsavedChoice::Discard);
        settle(&mut app);
        assert_eq!(app.active_review_project, Some(next.manifest()));
        assert_eq!(shown_name(&app), "saved");
        assert!(!app.has_unsaved_work());
        let runs = app.jobs.records().iter();
        assert_eq!(runs.filter(|run| run.label.starts_with("Undo")).count(), 1);
        edit(&mut app, "unwanted");
    }

    #[test]
    fn a_replacement_covers_only_the_version_that_was_refused() {
        let folder = Folder::new("replace-version");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        folder
            .project("theirs-1")
            .save_atomic(folder.manifest())
            .unwrap();
        app.trigger_save_project();
        settle(&mut app);
        folder
            .project("theirs-2")
            .save_atomic(folder.manifest())
            .unwrap();
        follow(&mut app, NoticeAction::ReplaceStored);
        settle(&mut app);
        assert_eq!(folder.stored().name, "theirs-2");
        assert!(offers(&app, NoticeAction::ReplaceStored));
        follow(&mut app, NoticeAction::ReplaceStored);
        settle(&mut app);
        assert_eq!(folder.stored().name, "mine");
    }

    #[test]
    fn the_autosave_of_the_viewed_project_stays_offered_beside_a_review() {
        let folder = Folder::new("autosave-beside-review");
        let file = folder.save("saved");
        autosave_project(&file, folder.draft("rescued"), None).unwrap();
        let review = Folder::new("autosave-beside-review-pipeline");
        let mut project = review.project("reviewed");
        project
            .extensions
            .insert(
                "pipeline",
                r#"{"mesh":"mesh.json","case":"case.json","wall_time_s":10}"#,
            )
            .unwrap();
        project.save_atomic(review.manifest()).unwrap();
        let mut app = opened(&folder);
        app.request_open(review.manifest());
        settle(&mut app);
        edit(&mut app, "mine");
        autosave(&mut app);
        assert!(offers(&app, NoticeAction::OpenAutosave));
        follow(&mut app, NoticeAction::DeleteAutosave);
        settle(&mut app);
        autosave(&mut app);
        assert!(!offers(&app, NoticeAction::OpenAutosave));
        assert!(autosave_path_for(&folder.manifest()).exists());
    }

    #[test]
    fn a_crashed_job_does_not_lock_the_window() {
        let folder = Folder::new("crashed-job");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        app.jobs
            .submit_project_task("Crash".into(), |_| panic!("worker fault"))
            .unwrap();
        app.trigger_save_project();
        settle(&mut app);
        assert_eq!(folder.stored().name, "mine");
        app.request(Leaving::Close);
        settle(&mut app);
        assert!(app.session.may_close);
    }

    #[test]
    fn a_crash_ends_the_work_that_waited_for_the_job() {
        let folder = Folder::new("crashed-work");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        let crash = |app: &mut DesktopApp| {
            app.jobs
                .submit_project_task("Crash".into(), |_| panic!("worker fault"))
                .unwrap()
        };
        let job_id = crash(&mut app);
        app.session.save = Some(PendingSave {
            job_id,
            path: folder.manifest(),
            view: app.view().unwrap(),
            then: None,
        });
        let recovery = crash(&mut app);
        app.session.recovering.insert(recovery, folder.manifest());
        let decision = crash(&mut app);
        app.pending_decisions.insert(decision, folder.manifest());
        settle(&mut app);
        assert!(app.protected_jobs().is_empty());
        assert!(offers(&app, NoticeAction::SaveAgain));
        assert!(app.has_unsaved_work());
        assert!(app.messages.iter().any(|message| message.is_error));
    }

    #[test]
    fn closing_waits_for_a_recovery_and_says_so() {
        let folder = Folder::new("close-recovery");
        folder.save("saved");
        let mut app = opened(&folder);
        follow(&mut app, NoticeAction::Recover);
        app.request(Leaving::Close);
        assert!(!app.session.may_close);
        let notices = app.notices();
        let waiting = notices
            .iter()
            .find(|notice| notice.text.contains("[CLOSING]"));
        assert!(waiting.unwrap().text.contains("Recover project.json"));
        follow(&mut app, NoticeAction::StayOpen);
        settle(&mut app);
        assert!(!app.session.may_close);

        follow(&mut app, NoticeAction::Recover);
        app.request(Leaving::Close);
        settle(&mut app);
        assert!(app.session.may_close);
    }

    #[test]
    fn closing_waits_for_a_decision_and_stays_when_it_fails() {
        let folder = Folder::new("close-decision");
        folder.save("saved");
        let mut app = opened(&folder);
        let decide = |app: &mut DesktopApp, result: Result<String, String>| {
            let path = app.session.file.as_ref().unwrap().path.clone();
            let project_path = path.clone();
            let job_id = app
                .jobs
                .submit_project_task("Approve p-0001".into(), |job_id| {
                    JobEvent::ProposalDecided {
                        job_id,
                        project_path,
                        result,
                    }
                })
                .unwrap();
            app.pending_decisions.insert(job_id, path);
            app.request(Leaving::Close);
            assert!(!app.session.may_close);
            assert!(offers(app, NoticeAction::CloseNow));
            settle(app);
        };
        decide(&mut app, Err("the disk is full".into()));
        assert!(!app.session.may_close);
        assert!(!offers(&app, NoticeAction::CloseNow));
        decide(&mut app, Ok("done".into()));
        assert!(app.session.may_close);
    }

    #[test]
    fn a_window_that_waits_can_be_closed_at_once() {
        let folder = Folder::new("close-now");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        app.trigger_save_project();
        app.request(Leaving::Close);
        assert!(!app.session.may_close);
        follow(&mut app, NoticeAction::CloseNow);
        assert!(app.session.may_close);
    }

    #[test]
    fn work_without_an_autosave_is_announced() {
        let folder = Folder::new("no-autosave");
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "mine");
        let announced = |app: &DesktopApp| {
            app.notices()
                .iter()
                .any(|notice| notice.text.contains("[NO AUTOSAVE]"))
        };
        let lock = ProjectLock::try_acquire(&folder.manifest()).unwrap();
        autosave(&mut app);
        assert!(!announced(&app));
        autosave(&mut app);
        assert!(announced(&app));
        drop(lock);
        autosave(&mut app);
        assert!(!announced(&app));
        assert!(autosave_path_for(&folder.manifest()).exists());
    }

    #[test]
    fn only_one_dropped_file_is_opened_and_the_rest_are_mentioned() {
        let folder = Folder::new("dropped");
        folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        app.open_dropped(vec![other.clone()]);
        assert!(app.messages.is_empty());
        app.open_dropped(vec![other.clone(), folder.manifest()]);
        settle(&mut app);
        assert_eq!(app.source_path, Some(other));
        assert!(app.messages[0].text.contains("2 dropped files"));
    }

    #[cfg(unix)]
    #[test]
    fn opening_a_project_through_a_link_refreshes_the_comparison() {
        let folder = Folder::new("linked");
        folder.save("saved");
        let link = folder.0.join("link.json");
        std::os::unix::fs::symlink(folder.manifest(), &link).unwrap();
        let mut app = opened(&folder);
        app.load_comparison_iteration(ComparisonSlot::Baseline, folder.manifest());
        settle(&mut app);
        let loads = |app: &DesktopApp| {
            let records = app.jobs.records().iter();
            records
                .filter(|record| record.label.starts_with("Load "))
                .count()
        };
        let before = loads(&app);
        app.request_open(link);
        settle(&mut app);
        assert!(loads(&app) > before);
        assert_eq!(app.active_review_project, Some(folder.manifest()));
    }

    fn long_job(app: &mut DesktopApp, time: Duration) {
        app.jobs
            .submit_project_task("Long job".into(), move |job_id| {
                std::thread::sleep(time);
                JobEvent::Cancelled {
                    job_id,
                    revision: 0,
                }
            })
            .unwrap();
    }

    #[test]
    fn a_dataset_opened_after_discard_takes_nothing_from_the_project_before() {
        for (case, edited_while_it_loads, as_project) in [
            ("first", false, false),
            ("loading", true, false),
            ("project", false, true),
            ("project-loading", true, true),
        ] {
            let folder = Folder::new(&format!("discard-{case}"));
            folder.save("saved");
            let other = second_dataset(&folder);
            let source = isogaze_core::workflow::open_source(&other).unwrap();
            let manifest = folder.0.join("other.json");
            let mut expected = default_project_for_source(&source, &manifest).unwrap();
            if as_project {
                expected.name = "other project".into();
                expected.save_atomic(&manifest).unwrap();
            }
            let mut app = opened(&folder);
            if !edited_while_it_loads {
                edit(&mut app, "unwanted");
            }
            app.request_open(if as_project { manifest } else { other.clone() });
            if edited_while_it_loads {
                edit(&mut app, "unwanted");
                settle(&mut app);
            }
            app.answer(UnsavedChoice::Discard);
            settle(&mut app);
            let shown = app.workflow_project.clone().unwrap();
            assert_eq!(shown.source_sha256, source.sha256(), "{case}");
            assert_eq!(shown.name, expected.name, "{case}");
            assert!(!app.has_unsaved_work(), "{case}");

            let target = folder.0.join("saved-again.json");
            app.save_project_to(target.clone(), None, None);
            settle(&mut app);
            let stored = std::fs::read_to_string(&target).unwrap();
            let stored = PreviewProject::from_json(&stored).unwrap();
            assert_eq!(stored.source_path, "other.vtu", "{case}");
            assert_eq!(stored.name, expected.name, "{case}");
            assert_eq!(stored.contour, expected.contour, "{case}");
        }
    }

    #[test]
    fn a_result_of_another_dataset_is_not_shown() {
        let folder = Folder::new("foreign-result");
        folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        let first = app.workflow_project.clone().unwrap();
        let source = app.opened_source.clone().unwrap();
        app.request_open(other);
        settle(&mut app);
        let second = app.workflow_project.clone().unwrap();
        assert_ne!(first.source_sha256, second.source_sha256);
        app.jobs
            .submit_workflow_run("Wrong dataset", first, source, None, Duration::ZERO)
            .unwrap();
        settle(&mut app);
        assert_eq!(app.workflow_project, Some(second));
        let messages = &app.messages;
        assert!(messages.iter().any(|message| message.is_error
            && message.text.contains("Wrong dataset")
            && message.text.contains("another dataset")));
    }

    #[test]
    fn a_project_whose_dataset_changed_opens_runs_and_saves() {
        let folder = Folder::new("changed-dataset");
        folder.save("saved");
        let dataset = folder.0.join("cube.vtu");
        let solved_again = std::fs::read_to_string(&dataset)
            .unwrap()
            .replace("135.0", "136.0");
        std::fs::write(&dataset, solved_again).unwrap();
        let observed = isogaze_core::workflow::open_source(&dataset).unwrap();
        assert_ne!(folder.stored().source_sha256, observed.sha256());

        let mut app = opened(&folder);
        let warned = |app: &DesktopApp| {
            let messages = &app.messages;
            messages.iter().any(|message| {
                message.text.contains("changed after the project was saved")
                    && message.text.contains(observed.sha256())
            })
        };
        assert!(warned(&app));
        let ran = |job: &crate::jobs::JobRecord| job.state == crate::jobs::JobState::Completed;
        assert!(app.jobs.records().iter().all(ran));
        let outputs = |app: &DesktopApp| {
            let committed = app.committed_workflow.as_ref().expect("results are shown");
            committed.output.revision
        };
        let first = outputs(&app);
        assert!(!app.has_unsaved_work());

        let mut changed = app.workflow_project.clone().unwrap();
        changed.contour.isovalue = 101.0;
        app.run_shared_workflow(changed, None, Duration::ZERO, "Changed contour".into());
        settle(&mut app);
        assert!(outputs(&app) > first);
        let shown = app.workflow_project.as_ref().unwrap();
        assert_eq!(shown.contour.isovalue, 101.0);
        assert!(app.has_unsaved_work());

        app.trigger_save_project();
        settle(&mut app);
        assert!(!app.has_unsaved_work());
        assert_eq!(folder.stored().source_sha256, observed.sha256());
        assert_eq!(folder.stored().contour.isovalue, 101.0);
        let after_save = outputs(&app);
        let again = app.workflow_project.clone().unwrap();
        app.run_shared_workflow(again, None, Duration::ZERO, "Same again".into());
        settle(&mut app);
        assert!(outputs(&app) > after_save);

        let reopened = opened(&folder);
        outputs(&reopened);
        assert!(!warned(&reopened));
        assert_eq!(
            reopened.workflow_project.as_ref().unwrap().contour.isovalue,
            101.0
        );
    }

    #[test]
    fn an_autosave_warns_about_a_dataset_that_changed_before_it_opened() {
        for changes in [false, true] {
            let folder = Folder::new("changed-autosave-dataset");
            let file = folder.save("saved");
            autosave_project(&file, folder.draft("rescued"), None).unwrap();
            let mut app = opened(&folder);
            assert!(offers(&app, NoticeAction::OpenAutosave));
            let dataset = folder.0.join("cube.vtu");
            if changes {
                let solved_again = std::fs::read_to_string(&dataset)
                    .unwrap()
                    .replace("135.0", "136.0");
                std::fs::write(&dataset, solved_again).unwrap();
            }
            follow(&mut app, NoticeAction::OpenAutosave);
            settle(&mut app);
            assert_eq!(shown_name(&app), "rescued");
            assert!(app.committed_workflow.is_some());
            let source = app.opened_source.as_ref().unwrap().sha256();
            let warnings = app.messages.iter().filter(|message| {
                message.is_error
                    && message.text.contains("changed after the project was saved")
                    && message.text.contains(source)
            });
            assert_eq!(warnings.count(), usize::from(changes));
        }
    }

    #[test]
    fn a_pick_in_the_old_picture_does_not_survive_a_time_step() {
        let folder = Folder::new("pick-during-seek");
        folder.save("saved");
        let mut app = opened(&folder);
        let series = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/time-series/f-time.pvd");
        app.open_path(series, Duration::ZERO);
        settle(&mut app);
        let (index, time, request) = app.time.request_index(1).unwrap();
        app.seek_to_time_frame(index, time, request, Duration::from_millis(300));
        app.pick_viewport(&egui::Context::default(), [0.5, 0.5]);
        assert!(app.last_pick.is_some());
        settle(&mut app);
        assert!(app.last_pick.is_none());
    }

    #[test]
    fn work_like_the_discarded_work_counts_as_unsaved_again() {
        let folder = Folder::new("discarded-again");
        folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        edit(&mut app, "first");
        app.request_open(other);
        app.answer(UnsavedChoice::Discard);
        edit(&mut app, "second");
        settle(&mut app);
        assert!(app.session.question.is_some());
        app.answer(UnsavedChoice::Cancel);
        settle(&mut app);
        edit(&mut app, "first");
        app.request(Leaving::Close);
        assert_eq!(app.session.question, Some(Leaving::Close));
    }

    #[test]
    fn work_done_after_discard_was_pressed_is_asked_about() {
        for autosave_is_running in [false, true] {
            let folder = Folder::new(&format!("edit-after-discard-{autosave_is_running}"));
            folder.save("saved");
            let other = second_dataset(&folder);
            let mut app = opened(&folder);
            edit(&mut app, "unwanted");
            if autosave_is_running {
                long_job(&mut app, Duration::from_millis(300));
                let start = Instant::now();
                app.session.next_check = None;
                app.tick_autosave(start);
                app.tick_autosave(start + AUTOSAVE_AFTER + CHECK_EVERY);
                assert!(app.session.autosave.is_some());
            } else {
                autosave(&mut app);
                assert!(app.session.own_autosave.is_some());
            }
            app.request_open(other.clone());
            long_job(&mut app, Duration::from_millis(300));
            app.answer(UnsavedChoice::Discard);
            app.poll_job_events();
            edit(&mut app, "precious");
            settle(&mut app);
            assert_eq!(shown_name(&app), "precious");
            assert!(app.has_unsaved_work());
            assert_eq!(app.session.question, Some(Leaving::Open(other.clone())));

            app.answer(UnsavedChoice::Save);
            settle(&mut app);
            assert_eq!(folder.stored().name, "precious");
            assert_eq!(app.source_path, Some(other));
        }
    }

    #[test]
    fn closing_waits_for_an_export_and_stays_when_it_fails() {
        let folder = Folder::new("close-export");
        folder.save("saved");
        let mut app = opened(&folder);
        let export = |app: &mut DesktopApp, target: PathBuf| {
            let request = ExportRequest {
                history_csv: None,
                slice_csv: Some(target),
                history_svg: None,
                history_png: None,
                figure_spec: FigureSpec::default_history("p"),
                overwrite: OverwritePolicy::FailIfExists,
            };
            app.run_exact_export(request, Duration::from_millis(100), "Exact Export".into());
            app.request(Leaving::Close);
            assert!(!app.session.may_close);
            assert!(app.has_work_at_risk());
            assert!(offers(app, NoticeAction::CloseNow));
            settle(app);
        };
        export(&mut app, folder.manifest());
        assert!(!app.session.may_close);
        assert!(!offers(&app, NoticeAction::CloseNow));
        let target = folder.0.join("slice.csv");
        export(&mut app, target.clone());
        assert!(app.session.may_close);
        assert!(target.exists());
    }

    #[test]
    fn a_refresh_keeps_the_confirmation_of_an_unchanged_proposal() {
        let proposal = crate::app::tests::pending_proposal();
        let loaded = |rationale: &str, inputs_changed: bool| {
            let mut proposal = proposal.clone();
            proposal.rationale = rationale.into();
            let staleness = isogaze_pipeline::Staleness {
                project: inputs_changed,
                ..Default::default()
            };
            crate::project_review::LoadedProposals {
                path: "/p/project.json".into(),
                proposals: vec![crate::proposal_review_panel::ProposalView {
                    proposal,
                    staleness,
                }],
                ..Default::default()
            }
        };
        for (rationale, inputs_changed, kept) in [
            ("same", false, true),
            ("other", false, false),
            ("same", true, false),
        ] {
            let mut panel = crate::proposal_review_panel::ProposalReviewState::default();
            let first = loaded("same", false);
            let target = (
                first.path.clone(),
                first.proposals[0].proposal.clone(),
                false,
            );
            panel.apply_loaded(first);
            panel.confirm_approve = true;
            panel.confirmed_target = Some(target);
            panel.set_loading("/p/project.json".into());
            panel.apply_loaded(loaded(rationale, inputs_changed));
            assert_eq!(panel.confirm_approve, kept, "{rationale} {inputs_changed}");
            assert_eq!(panel.confirmed_target.is_some(), kept);
            panel.set_loading("/other/project.json".into());
            assert!(!panel.confirm_approve && panel.confirmed_target.is_none());
        }
    }

    fn autosave_exists(folder: &Folder) -> bool {
        autosave_path_for(&folder.manifest()).exists()
    }

    fn check_now(app: &mut DesktopApp) {
        app.session.next_check = None;
        app.tick_autosave(Instant::now());
    }

    fn revert(app: &mut DesktopApp) {
        app.workflow_project.as_mut().unwrap().name = "saved".into();
        assert!(!app.has_unsaved_work());
    }

    fn with_autosave(name: &str) -> (Folder, DesktopApp) {
        let folder = Folder::new(name);
        folder.save("saved");
        let mut app = opened(&folder);
        edit(&mut app, "edited");
        autosave(&mut app);
        assert!(autosave_exists(&folder));
        (folder, app)
    }

    #[test]
    fn reverted_edits_do_not_stay_in_an_autosave() {
        let (folder, mut app) = with_autosave("reverted");
        revert(&mut app);
        check_now(&mut app);
        settle(&mut app);
        assert!(!autosave_exists(&folder));
        assert!(app.notices().is_empty(), "{:?}", app.notices());
        assert!(!offers(&opened(&folder), NoticeAction::OpenAutosave));

        edit(&mut app, "edited again");
        autosave(&mut app);
        assert!(autosave_exists(&folder));
        assert!(app.messages.is_empty(), "{:?}", app.messages);
    }

    #[test]
    fn leaving_after_a_revert_removes_the_autosave_first() {
        for running in [false, true] {
            for closes in [false, true] {
                let folder = Folder::new("reverted-leave");
                folder.save("saved");
                let other = second_dataset(&folder);
                let mut app = opened(&folder);
                edit(&mut app, "edited");
                if running {
                    app.jobs
                        .submit_project_task("Slow".into(), |job_id| {
                            std::thread::sleep(Duration::from_millis(400));
                            JobEvent::Cancelled {
                                job_id,
                                revision: 0,
                            }
                        })
                        .unwrap();
                    app.session.next_check = None;
                    let start = Instant::now();
                    app.tick_autosave(start);
                    app.tick_autosave(start + AUTOSAVE_AFTER + CHECK_EVERY);
                    assert!(app.session.autosave.is_some());
                } else {
                    autosave(&mut app);
                    assert!(autosave_exists(&folder));
                }
                revert(&mut app);
                assert!(app.has_work_at_risk());
                if closes {
                    app.request(Leaving::Close);
                    assert!(!app.session.may_close);
                } else {
                    app.request_open(other.clone());
                }
                settle(&mut app);
                assert!(app.session.question.is_none());
                assert!(!autosave_exists(&folder), "{running} {closes}");
                assert_eq!(app.session.may_close, closes);
                assert_eq!(app.source_path == Some(other), !closes);
                assert!(app.messages.is_empty(), "{:?}", app.messages);
            }
        }
    }

    #[test]
    fn an_edit_made_while_a_reverted_autosave_is_removed_is_asked_about() {
        let (folder, mut app) = with_autosave("reverted-edit");
        revert(&mut app);
        app.request(Leaving::Close);
        edit(&mut app, "new work");
        settle(&mut app);
        assert!(!app.session.may_close);
        assert_eq!(app.session.question, Some(Leaving::Close));
        app.answer(UnsavedChoice::Cancel);
        autosave(&mut app);
        assert!(autosave_exists(&folder));
        assert_eq!(shown_name(&app), "new work");
    }

    #[test]
    fn an_autosave_that_ends_after_its_session_is_removed() {
        let folder = Folder::new("late-autosave");
        let file = folder.save("saved");
        let other = second_dataset(&folder);
        let mut app = opened(&folder);
        app.request_open(other.clone());
        app.jobs
            .submit_autosave(file, folder.draft("thrown away"), None)
            .unwrap();
        settle(&mut app);
        assert_eq!(app.source_path, Some(other));
        assert!(!autosave_exists(&folder));
        assert!(app.messages.is_empty(), "{:?}", app.messages);
    }

    #[test]
    fn a_revert_keeps_the_autosave_of_another_session_and_offers_it() {
        let (folder, mut app) = with_autosave("reverted-foreign");
        std::fs::remove_file(autosave_path_for(&folder.manifest())).unwrap();
        std::thread::sleep(Duration::from_millis(5));
        let file = app.session.file.clone().unwrap();
        autosave_project(&file, folder.draft("theirs"), None).unwrap();
        revert(&mut app);
        check_now(&mut app);
        settle(&mut app);
        assert!(autosave_exists(&folder));
        assert!(offers(&app, NoticeAction::OpenAutosave));
        let jobs = app.jobs.records().len();
        app.session.next_deletion = None;
        check_now(&mut app);
        assert_eq!(app.jobs.records().len(), jobs);
    }

    #[test]
    fn a_locked_project_loses_the_reverted_autosave_after_the_lock() {
        let (folder, mut app) = with_autosave("reverted-locked");
        let lock = ProjectLock::try_acquire(&folder.manifest()).unwrap();
        revert(&mut app);
        check_now(&mut app);
        settle(&mut app);
        assert!(autosave_exists(&folder));
        let jobs = app.jobs.records().len();
        check_now(&mut app);
        assert_eq!(app.jobs.records().len(), jobs);
        drop(lock);
        app.session.next_check = None;
        app.tick_autosave(Instant::now() + AUTOSAVE_RETRY);
        settle(&mut app);
        assert!(!autosave_exists(&folder));
        assert!(app.messages.is_empty(), "{:?}", app.messages);
    }

    #[test]
    fn an_opened_autosave_is_kept_until_its_work_is_saved() {
        let folder = Folder::new("restored-kept");
        let file = folder.save("saved");
        autosave_project(&file, folder.draft("rescued"), None).unwrap();
        let mut app = opened(&folder);
        follow(&mut app, NoticeAction::OpenAutosave);
        settle(&mut app);
        check_now(&mut app);
        settle(&mut app);
        assert!(autosave_exists(&folder));
        assert!(app.has_unsaved_work());
    }
}
