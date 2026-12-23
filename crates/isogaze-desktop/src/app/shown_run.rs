use super::*;
use isogaze_pipeline::FinishedSolution;

pub(super) struct ShownRun {
    project: PathBuf,
    solution: PathBuf,
    signature: Option<String>,
}

impl DesktopApp {
    pub(super) fn show_run(
        &mut self,
        project: &Path,
        finished: Option<FinishedSolution>,
        open_in_viewer: bool,
    ) {
        let shown = self
            .shown_run
            .as_ref()
            .filter(|shown| shown.project == project);
        let Some(finished) = finished else {
            if shown.is_some() && !open_in_viewer {
                self.status_banner = Some((
                    "The project changed. The 3D view shows the result of the earlier run until a new run finishes"
                        .into(),
                    false,
                ));
            }
            return;
        };
        let is_newer = shown
            .is_some_and(|shown| shown.signature.as_deref() != Some(finished.signature.as_str()));
        let fills_empty_view = self.shown_run.is_none()
            && self.active_dataset.is_none()
            && !self.another_open_is_pending();
        if !(open_in_viewer || is_newer || fills_empty_view) {
            return;
        }
        if self.load_source(finished.path.clone(), Duration::ZERO, None) {
            self.keep_view = !open_in_viewer && self.source_path.as_ref() == Some(&finished.path);
            self.shown_run = Some(ShownRun {
                project: project.to_path_buf(),
                solution: finished.path,
                signature: Some(finished.signature),
            });
        }
    }

    pub(super) fn forget_opening_run(&mut self) {
        self.keep_view = false;
        let source = self.source_path.as_ref();
        self.shown_run = self
            .shown_run
            .take()
            .filter(|shown| source == Some(&shown.solution))
            .map(|shown| ShownRun {
                signature: None,
                ..shown
            });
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
}
