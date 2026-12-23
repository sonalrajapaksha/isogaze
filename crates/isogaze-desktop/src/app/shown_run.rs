use super::*;
use isogaze_pipeline::FinishedSolution;

pub(super) struct ShownRun {
    project: PathBuf,
    signature: String,
}

impl ShownRun {
    pub(super) fn project(&self) -> &Path {
        &self.project
    }
}

pub(super) struct OpeningRun {
    run: ShownRun,
    keeps_view: bool,
}

pub(super) struct WaitingRun {
    project: PathBuf,
    finished: FinishedSolution,
}

impl DesktopApp {
    pub(super) fn show_run(
        &mut self,
        project: &Path,
        finished: Option<FinishedSolution>,
        open_in_viewer: bool,
    ) {
        let latest = self
            .opening_run
            .as_ref()
            .map(|opening| &opening.run)
            .or(self.shown_run.as_ref())
            .filter(|run| run.project == project);
        self.waiting_run = None;
        let Some(finished) = finished else {
            if latest.is_some() && !open_in_viewer {
                self.status_banner = Some((
                    "The project changed. The 3D view shows the result of the earlier run until a new run finishes"
                        .into(),
                    false,
                ));
            }
            return;
        };
        let is_newer = latest.is_some_and(|run| run.signature != finished.signature);
        let fills_empty_view = latest.is_none() && self.active_dataset.is_none();
        if !(open_in_viewer || is_newer || fills_empty_view) {
            return;
        }
        if !open_in_viewer && self.opening_run.is_none() && self.another_open_is_pending() {
            self.waiting_run = Some(WaitingRun {
                project: project.to_path_buf(),
                finished,
            });
            return;
        }
        if open_in_viewer {
            self.open_path_input = finished.path.display().to_string();
        }
        let keeps_view = !open_in_viewer
            && self
                .shown_run
                .as_ref()
                .is_some_and(|run| run.project == project);
        if self.load_source(finished.path, Duration::ZERO, None) {
            self.opening_run = Some(OpeningRun {
                run: ShownRun {
                    project: project.to_path_buf(),
                    signature: finished.signature,
                },
                keeps_view,
            });
        }
    }

    pub(super) fn show_opening_run(&mut self) {
        self.waiting_run = None;
        let opening = self.opening_run.take();
        self.keep_view = opening.as_ref().is_some_and(|opening| opening.keeps_view);
        self.shown_run = opening.map(|opening| opening.run);
    }

    pub(super) fn give_up_opening_run(&mut self) {
        self.opening_run = None;
        if let Some(waiting) = self.waiting_run.take() {
            self.show_run(&waiting.project, Some(waiting.finished), false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::wait_desktop_idle;

    struct Runs {
        folder: PathBuf,
    }

    impl Runs {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("isogaze-runs-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&folder).unwrap();
            Self { folder }
        }

        fn project(&self) -> PathBuf {
            self.folder.join("project.json")
        }

        fn finish(&self, speed: f64) -> Option<FinishedSolution> {
            let path = self.folder.join("solution.json");
            let case = include_str!("../../../../fixtures/phase06/pipe.json");
            std::fs::write(
                &path,
                format!(
                    r#"{{"schema_version": 1, "provenance": {{"solver": "open_foam", "case": {case}}},
                    "dataset": {{"schema_version": 1, "source_generation": 7,
                    "points": [[0,0,0],[4,0,0],[4,2,0],[0,2,0],[0,0,1],[4,0,1],[4,2,1],[0,2,1]],
                    "cells": {{"types": [13, 13], "offsets": [6, 12],
                    "connectivity": [0,1,2,4,5,6,0,2,3,4,6,7]}},
                    "fields": [
                    {{"name": "p", "association": "cell", "components": 1, "values": [1, 2]}},
                    {{"name": "U", "association": "cell", "components": 3,
                    "values": [{speed},0,0,{speed},0,0]}}
                    ]}}}}"#
                ),
            )
            .unwrap();
            Some(FinishedSolution {
                path,
                signature: speed.to_string(),
            })
        }
    }

    impl Drop for Runs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.folder);
        }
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

    fn shown_speed(app: &DesktopApp) -> Option<f64> {
        app.active_dataset
            .as_ref()?
            .field(Association::Point, "speed_m_s")?
            .values
            .value_f64(0)
    }

    #[test]
    fn a_new_run_replaces_the_result_and_keeps_the_view_and_the_filters() {
        let runs = Runs::new("replace");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));
        app.add_default_filter("slice");
        app.camera.distance = 3.25;
        app.active_field = Some((Association::Cell, "pressure_pa".into()));

        app.show_run(&runs.project(), None, false);
        assert_eq!(shown_speed(&app), Some(1.0));
        assert!(
            app.status_banner
                .as_ref()
                .unwrap()
                .0
                .contains("earlier run")
        );

        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));
        assert_eq!(app.camera.distance, 3.25);
        assert_eq!(
            app.active_field,
            Some((Association::Cell, "pressure_pa".into()))
        );
        assert!(
            app.committed_outputs
                .as_ref()
                .unwrap()
                .output
                .values()
                .any(|output| matches!(output, ExecutionOutput::Slice(slice) if !slice.is_empty()))
        );
    }

    #[test]
    fn the_same_run_is_not_read_again() {
        let runs = Runs::new("same");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        let jobs = app.jobs.records().len();
        app.show_run(&runs.project(), runs.finish(1.0), false);
        assert_eq!(app.jobs.records().len(), jobs);
    }

    #[test]
    fn a_first_run_fills_an_empty_view_and_leaves_another_file_open() {
        let runs = Runs::new("first");
        let mut app = started();
        app.show_run(&runs.project(), None, true);
        app.show_run(&runs.project(), runs.finish(1.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));

        let cube =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        app.open_path(cube.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(app.source_path, Some(cube));
    }

    #[test]
    fn a_result_that_cannot_be_read_is_tried_again_after_the_next_change() {
        let runs = Runs::new("retry");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        let broken = runs.finish(2.0);
        std::fs::write(
            &broken.as_ref().unwrap().path,
            r#"{"provenance": {"solver": 1"#,
        )
        .unwrap();
        app.show_run(&runs.project(), broken, false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));
        assert!(app.status_banner.as_ref().unwrap().1);
        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));
    }

    #[test]
    fn a_new_run_shows_even_when_a_kept_filter_fails_on_it() {
        let runs = Runs::new("failing-filter");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        app.outline
            .add_filter(Operation::Contour {
                field: "missing".into(),
                value: 1.0,
            })
            .unwrap();
        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert!(app.status_banner.as_ref().unwrap().1);
        assert_eq!(app.outline.nodes().len(), 2);
        let picture = app.render_snapshot.as_ref().unwrap();
        assert!(Arc::ptr_eq(
            &picture.dataset,
            app.active_dataset.as_ref().unwrap()
        ));
        assert_eq!(shown_speed(&app), Some(2.0));
    }

    #[test]
    fn a_new_run_follows_after_another_file_could_not_be_opened() {
        let runs = Runs::new("failed-open");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        let broken = runs.folder.join("broken.vtu");
        std::fs::write(&broken, "broken").unwrap();
        app.open_path(broken.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));

        app.open_path(broken, Duration::ZERO);
        app.show_run(&runs.project(), runs.finish(3.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(3.0));
    }

    #[test]
    fn a_waiting_run_that_became_outdated_is_not_shown() {
        let runs = Runs::new("outdated-waiting");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        let broken = runs.folder.join("broken.vtu");
        std::fs::write(&broken, "broken").unwrap();
        app.open_path(broken, Duration::ZERO);
        app.show_run(&runs.project(), runs.finish(2.0), false);
        app.show_run(&runs.project(), None, false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));
    }

    #[test]
    fn a_new_run_leaves_the_path_that_the_user_types() {
        let runs = Runs::new("typed-path");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true);
        wait_desktop_idle(&mut app, 15);
        app.open_path_input = "/half/a/pa".into();
        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));
        assert_eq!(app.open_path_input, "/half/a/pa");
    }

    #[test]
    fn a_first_picture_is_fitted_when_two_runs_arrive_together() {
        let runs = Runs::new("two-runs");
        let mut app = started();
        let cube =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        app.open_path(cube, Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        app.camera.distance = 900.0;
        app.show_run(&runs.project(), runs.finish(1.0), true);
        let start = Instant::now();
        while app.shown_run.is_none() {
            assert!(start.elapsed() < Duration::from_secs(15));
            app.poll_job_events();
        }
        app.show_run(&runs.project(), runs.finish(2.0), false);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));
        assert!(app.camera.distance < 20.0);
    }
}
