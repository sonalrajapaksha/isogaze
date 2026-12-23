use super::*;
use crate::watcher::ProjectWatcher;
use isogaze_pipeline::ProjectEvidence;

#[derive(Default)]
pub(super) struct Watching {
    watcher: ProjectWatcher,
    evidence: Vec<Arc<ProjectEvidence>>,
    focused: bool,
    recent_checked: bool,
    pub(super) missing_sources: Vec<PathBuf>,
}

impl Watching {
    pub(super) fn is_missing(&self, path: &Path) -> bool {
        self.missing_sources.iter().any(|missing| missing == path)
    }
}

impl DesktopApp {
    pub(super) fn watch_projects(&mut self, ctx: &egui::Context) {
        self.watching.watcher.wake(ctx);
        let focused = ctx.input(|input| input.viewport().focused.unwrap_or(input.focused));
        if focused && !self.watching.focused {
            self.watching.watcher.check_now();
        }
        self.watching.focused = focused;
        self.check_recent_sources();
    }

    fn check_recent_sources(&mut self) {
        if self.open_modal_open && !self.watching.recent_checked {
            let paths = self.recent_sources.entries().to_vec();
            self.watching.recent_checked = self.jobs.submit_check_recent(paths).is_ok();
        } else if !self.open_modal_open {
            self.watching.recent_checked = false;
        }
    }

    pub(super) fn note_evidence(&mut self, event: &JobEvent) {
        let evidence = match event {
            JobEvent::ProjectReviewed { job_id, result, .. }
                if self.latest_inspect_job_id == Some(*job_id) =>
            {
                match result.as_ref() {
                    Ok(project) => &project.evidence,
                    Err(unreadable) => &unreadable.evidence,
                }
            }
            JobEvent::ComparisonIterationLoaded { evidence, .. } => evidence,
            _ => return,
        };
        let shown = self.active_review_project.clone();
        self.watching.evidence.retain(|earlier| {
            earlier != evidence
                && (shown.as_deref() == Some(earlier.project())
                    || !self
                        .comparison_panel
                        .slots_showing(earlier.project())
                        .is_empty())
        });
        self.watching.evidence.push(Arc::clone(evidence));
        self.watching.watcher.watch(self.watching.evidence.clone());
    }

    pub(super) fn refresh_changed_projects(&mut self) {
        let mut changed = Vec::new();
        while let Some(path) = self.watching.watcher.next_change() {
            if !changed.contains(&path) {
                changed.push(path);
            }
        }
        if changed.is_empty() {
            return;
        }
        self.watching
            .evidence
            .retain(|evidence| changed.iter().all(|path| path != evidence.project()));
        self.watching.watcher.watch(self.watching.evidence.clone());
        for path in changed {
            let slots = self.comparison_panel.slots_showing(&path);
            if self.active_review_project.as_ref() == Some(&path) {
                self.refresh_review(path);
                self.verification_panel.rechecking = self.verification_panel.loading;
                self.pipeline_status.rechecking = self.pipeline_status.loading;
            } else {
                self.reload_comparison_slots(&path);
            }
            for slot in slots {
                let state = self.comparison_panel.slot_mut(slot);
                state.rechecking = state.pending_job.is_some();
            }
        }
    }

    fn refresh_review(&mut self, path: PathBuf) {
        let opens_in_viewer = self
            .viewer_job_id
            .is_some_and(|job_id| self.jobs.is_active(job_id));
        self.review_project(path);
        if opens_in_viewer {
            self.viewer_job_id = self.latest_inspect_job_id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{project_persistence::tests::Folder, watcher::CHECK_PERIOD};
    use isogaze_pipeline::ResultCurrency;

    const LIMIT: Duration = Duration::from_secs(5);

    fn poll_until(app: &mut DesktopApp, mut done: impl FnMut(&DesktopApp) -> bool) -> Duration {
        let start = Instant::now();
        loop {
            app.poll_job_events();
            if done(app) {
                return start.elapsed();
            }
            assert!(
                start.elapsed() < Duration::from_secs(20),
                "nothing happened"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn claim_current(app: &mut DesktopApp, folder: &Folder) {
        let shown = app.verification_panel.shown.take().unwrap();
        app.verification_panel.apply_report(
            folder.manifest(),
            shown.report,
            ResultCurrency::Current,
        );
    }

    fn claims_current(app: &DesktopApp) -> bool {
        app.verification_panel
            .shown
            .as_ref()
            .is_some_and(|shown| shown.currency.is_current())
    }

    #[test]
    fn a_result_leaves_the_screen_soon_after_the_project_changed() {
        let folder = Folder::new("watched");
        folder.save("saved");
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.request_open(folder.manifest());
        poll_until(&mut app, |app| {
            app.session.file.is_some() && !app.jobs.has_active_job()
        });
        app.load_comparison_iteration(ComparisonSlot::Baseline, folder.manifest());
        poll_until(&mut app, |app| !app.jobs.has_active_job());
        claim_current(&mut app, &folder);

        app.jobs
            .submit_project_task("Long job".into(), |job_id| {
                std::thread::sleep(CHECK_PERIOD * 2);
                JobEvent::Cancelled {
                    job_id,
                    revision: 0,
                }
            })
            .unwrap();
        folder
            .project("theirs")
            .save_atomic(folder.manifest())
            .unwrap();
        let waited = poll_until(&mut app, |app| !claims_current(app));
        assert!(waited < LIMIT, "{waited:?}");
        poll_until(&mut app, |app| {
            app.verification_panel.shown.is_some() && !app.jobs.has_active_job()
        });
        assert!(app.comparison_panel.baseline.snapshot.is_some());

        let inspections = app.jobs.records().len();
        let start = Instant::now();
        while start.elapsed() < CHECK_PERIOD + CHECK_PERIOD / 2 {
            app.poll_job_events();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(app.jobs.records().len(), inspections);
    }

    #[test]
    fn watcher_withdraws_every_cached_current_result_before_a_reload_finishes() {
        use crate::app::tests::{drawn_text, passing_report};

        let folder = Folder::new("watched-all-panels");
        folder.save("saved");
        let path = folder.manifest();
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.request_open(path.clone());
        poll_until(&mut app, |app| {
            app.session.file.is_some() && !app.jobs.has_active_job()
        });
        let slots = [ComparisonSlot::Baseline, ComparisonSlot::Candidate];
        for slot in slots {
            app.load_comparison_iteration(slot, path.clone());
        }
        poll_until(&mut app, |app| !app.jobs.has_active_job());
        let passing = passing_report();
        app.verification_panel.apply_report(
            path.clone(),
            Ok(passing.clone()),
            ResultCurrency::Current,
        );
        app.pipeline_status
            .inspection
            .as_mut()
            .unwrap()
            .as_mut()
            .unwrap()
            .currency = ResultCurrency::Current;
        for slot in slots {
            let snapshot = app
                .comparison_panel
                .slot_mut(slot)
                .snapshot
                .as_mut()
                .unwrap();
            snapshot.currency = ResultCurrency::Current;
            snapshot.report = Ok(passing.clone());
        }
        let drawn = |app: &mut DesktopApp| {
            [
                drawn_text(|ui| {
                    let ctx = ui.ctx().clone();
                    app.verification_panel.ui(ui, &ctx);
                }),
                drawn_text(|ui| {
                    let ctx = ui.ctx().clone();
                    app.pipeline_status.ui(ui, &ctx);
                }),
                drawn_text(|ui| {
                    let ctx = ui.ctx().clone();
                    app.comparison_panel.ui(ui, &ctx);
                }),
            ]
        };
        let [verification, stages, comparison] = drawn(&mut app);
        assert!(verification.contains("Checked, all checks passed") && comparison.contains("PASS"));
        assert!(stages.contains("STAGES MATCH"));

        folder.project("changed").save_atomic(path).unwrap();
        app.watching.watcher.check_now();
        let started = Instant::now();
        while !app.verification_panel.rechecking {
            app.refresh_changed_projects();
            assert!(started.elapsed() < LIMIT);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(app.verification_panel.shown.is_none());
        assert!(app.pipeline_status.rechecking && app.pipeline_status.inspection.is_none());
        for slot in slots {
            let state = app.comparison_panel.slot_mut(slot);
            assert!(state.rechecking && state.snapshot.is_none() && state.pending_job.is_some());
        }
        for panel in drawn(&mut app) {
            assert!(panel.contains("CHECKING"), "{panel}");
            assert!(
                !["PASS", "CURRENT", "STAGES MATCH"]
                    .iter()
                    .any(|label| panel.contains(label)),
                "{panel}"
            );
        }
    }

    #[test]
    fn a_window_that_gets_the_focus_checks_at_once() {
        let folder = Folder::new("watched-focus");
        folder.save("saved");
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        );
        app.request_open(folder.manifest());
        poll_until(&mut app, |app| {
            app.session.file.is_some() && !app.jobs.has_active_job()
        });
        claim_current(&mut app, &folder);
        folder
            .project("theirs")
            .save_atomic(folder.manifest())
            .unwrap();
        let raw = egui::RawInput {
            focused: true,
            ..Default::default()
        };
        let mut output = egui::Context::default().run_ui(raw, |ui| {
            let ctx = ui.ctx().clone();
            app.watch_projects(&ctx);
        });
        output.textures_delta.clear();
        let waited = poll_until(&mut app, |app| !claims_current(app));
        assert!(waited < CHECK_PERIOD / 2, "{waited:?}");
    }

    fn started() -> DesktopApp {
        DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "headless".into(),
            false,
        )
    }

    fn shows_error(app: &DesktopApp, slot: Option<ComparisonSlot>) -> Option<bool> {
        match slot {
            Some(_) => {
                let snapshot = app.comparison_panel.baseline.snapshot.as_ref()?;
                Some(matches!(&snapshot.report, Err(error) if error.contains("Failed to")))
            }
            None => Some(app.pipeline_status.inspection.as_ref()?.is_err()),
        }
    }

    fn stays_idle(app: &mut DesktopApp) {
        poll_until(app, |app| !app.jobs.has_active_job());
        let jobs = app.jobs.records().len();
        let start = Instant::now();
        while start.elapsed() < CHECK_PERIOD + CHECK_PERIOD / 2 {
            app.poll_job_events();
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(app.jobs.records().len(), jobs);
    }

    #[test]
    fn a_panel_recovers_after_the_project_was_read_half_written() {
        for slot in [None, Some(ComparisonSlot::Baseline)] {
            for opened_whole in [true, false] {
                let folder = Folder::new("half-written");
                folder.save("saved");
                let whole = std::fs::read(folder.manifest()).unwrap();
                let halve = || std::fs::write(folder.manifest(), &whole[..whole.len() / 2]);
                let mut app = started();
                if !opened_whole {
                    halve().unwrap();
                }
                match slot {
                    Some(slot) => app.load_comparison_iteration(slot, folder.manifest()),
                    None => app.review_project(folder.manifest()),
                }
                if opened_whole {
                    poll_until(&mut app, |app| shows_error(app, slot) == Some(false));
                    halve().unwrap();
                }
                poll_until(&mut app, |app| shows_error(app, slot) == Some(true));
                stays_idle(&mut app);
                assert_eq!(shows_error(&app, slot), Some(true));
                std::fs::write(folder.manifest(), &whole).unwrap();
                let waited = poll_until(&mut app, |app| shows_error(app, slot) == Some(false));
                assert!(waited < LIMIT, "{waited:?}");
                stays_idle(&mut app);
            }
        }
    }

    #[test]
    fn a_panel_recovers_when_a_missing_dataset_file_returns() {
        for (source, missing) in [
            ("f-cube.vtu", "f-cube.vtu"),
            ("time-series/f-time.pvd", "f-time.pvd"),
            ("time-series/f-time.pvd", "f-time-000.vtu"),
            ("time-series/f-time.pvd", "f-time-001.vtu"),
        ] {
            let folder = Folder::new("missing-dataset");
            let from = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/phase-02")
                .join(source);
            for entry in std::fs::read_dir(from.parent().unwrap()).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_file() {
                    std::fs::copy(entry.path(), folder.0.join(entry.file_name())).unwrap();
                }
            }
            let source = folder.0.join(from.file_name().unwrap());
            let source = isogaze_core::workflow::open_source(source).unwrap();
            isogaze_core::workflow::default_project_for_source(&source, folder.manifest())
                .unwrap()
                .save_atomic(folder.manifest())
                .unwrap();
            let (file, away) = (folder.0.join(missing), folder.0.join("away"));
            std::fs::rename(&file, &away).unwrap();
            let mut app = started();
            app.review_project(folder.manifest());
            poll_until(&mut app, |app| shows_error(app, None) == Some(true));
            poll_until(&mut app, |app| !app.jobs.has_active_job());
            std::fs::rename(&away, &file).unwrap();
            let waited = poll_until(&mut app, |app| shows_error(app, None) == Some(false));
            assert!(waited < LIMIT, "{missing}: {waited:?}");
        }
    }
}
