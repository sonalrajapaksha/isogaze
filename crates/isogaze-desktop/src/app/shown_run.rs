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
    project_file: Option<OpeningProject>,
}

impl DesktopApp {
    pub(super) fn show_run(
        &mut self,
        project: &Path,
        finished: Option<FinishedSolution>,
        open_in_viewer: bool,
        project_file: Option<OpeningProject>,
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
                project_file,
            });
            return;
        }
        if open_in_viewer {
            self.open_path_input = project.display().to_string();
        }
        let keeps_view = !open_in_viewer
            && self
                .shown_run
                .as_ref()
                .is_some_and(|run| run.project == project);
        if self.load_source(finished.path, Duration::ZERO, project_file) {
            self.opening_run = Some(OpeningRun {
                run: ShownRun {
                    project: project.to_path_buf(),
                    signature: finished.signature,
                },
                keeps_view,
            });
        }
    }

    pub(super) fn refreshes_shown_run(&self) -> bool {
        self.opening_run
            .as_ref()
            .is_some_and(|opening| opening.keeps_view)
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
            self.show_run(
                &waiting.project,
                Some(waiting.finished),
                false,
                waiting.project_file,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{persistence::Leaving, tests::wait_desktop_idle};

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

    fn fixture_project(runs: &Runs) -> PathBuf {
        let source = runs.folder.join("placeholder.vtu");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu"),
            &source,
        )
        .unwrap();
        let manifest = runs
            .project()
            .parent()
            .unwrap()
            .canonicalize()
            .unwrap()
            .join("project.json");
        let opened = isogaze_core::workflow::open_source(&source).unwrap();
        let mut project = default_project_for_source(&opened, &manifest).unwrap();
        project.source_path = "./placeholder.vtu".into();
        project.display_field = "speed_m_s".into();
        project
            .extensions
            .insert(
                "pipeline",
                r#"{"version":1,"mesh":"mesh.json","case":"case.json"}"#,
            )
            .unwrap();
        project
            .extensions
            .insert("agent_scope", r#"{"arbitrary":["retain"]}"#)
            .unwrap();
        project
            .extensions
            .insert("latest_solve_verification", "null")
            .unwrap();
        project
            .extensions
            .insert("solver_metadata", r#"{"values":[1,"untouched"]}"#)
            .unwrap();
        project.save_atomic(&manifest).unwrap();
        manifest
    }

    fn show_fixture(
        app: &mut DesktopApp,
        manifest: &Path,
        result: Option<FinishedSolution>,
        opens: bool,
    ) {
        let reviewed = crate::project_review::review_project(manifest).unwrap();
        let opening = OpeningProject {
            project: reviewed.loaded.project,
            file: Some(ProjectFile {
                path: reviewed.path,
                digest: reviewed.digest,
            }),
            autosave: None,
        };
        app.show_run(manifest, result, opens, Some(opening));
        wait_desktop_idle(app, 15);
    }

    fn send_save_key(app: &mut DesktopApp, mac: bool) {
        let modifiers = egui::Modifiers {
            command: true,
            mac_cmd: mac,
            ctrl: !mac,
            ..Default::default()
        };
        let input = egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(modifiers),
                egui::Event::Key {
                    key: egui::Key::S,
                    physical_key: Some(egui::Key::S),
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
                egui::Event::ModifiersChanged(egui::Modifiers::NONE),
            ],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        ctx.run_ui(input, |ui| app.handle_keyboard(ui.ctx()))
            .textures_delta
            .clear();
        wait_desktop_idle(app, 15);
    }

    #[test]
    fn solved_view_round_trips_with_its_filters_and_manifest_intact() {
        use isogaze_core::journal::{prior_snapshot_path_for, require_settled};

        let runs = Runs::new("save-solved");
        let manifest = fixture_project(&runs);
        let before = std::fs::read(&manifest).unwrap();
        let inspection = crate::project_review::review_project(&manifest)
            .unwrap()
            .inspection;
        let mut app = started();
        show_fixture(&mut app, &manifest, runs.finish(1.0), true);
        assert_eq!(app.save_target(), Some(manifest.clone()));
        assert!(!app.has_unsaved_work());
        app.add_default_filter("streamlines");
        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 15);
        app.outline.set_visible(NodeId(1), false);
        app.active_field = Some((Association::Point, "velocity_m_s".into()));
        app.colormap.preset = crate::render::ColorMap::Coolwarm;
        app.colormap.reversed = true;
        app.colormap.log = true;
        app.colormap.range_mode = crate::render::RangeMode::Custom;
        app.colormap.custom_range = [1.0, 4.0];
        app.camera.orbit(0.2, 0.1);
        app.representation = RepresentationMode::Wireframe;
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let field = app.active_field.clone();
        let camera = app.camera;
        let filters = app.outline.saved_filters();
        assert_eq!(filters.nodes.len(), 2);
        assert!(app.has_unsaved_work());
        app.request(Leaving::Close);
        assert_eq!(app.session.question, Some(Leaving::Close));
        app.answer(UnsavedChoice::Cancel);
        let another = manifest.with_file_name("another.vtu");
        app.request_open(another.clone());
        assert_eq!(app.session.question, Some(Leaving::Open(another)));
        app.answer(UnsavedChoice::Cancel);
        send_save_key(&mut app, true);
        assert!(!app.has_unsaved_work(), "{:?}", app.status_banner);
        assert_eq!(
            std::fs::read(prior_snapshot_path_for(&manifest)).unwrap(),
            before
        );
        require_settled(&manifest).unwrap();
        assert_eq!(
            crate::project_review::review_project(&manifest)
                .unwrap()
                .inspection,
            inspection
        );

        let before: serde_json::Value = serde_json::from_slice(&before).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        for key in [
            "source_path",
            "source_kind",
            "source_sha256",
            "pipeline",
            "agent_scope",
            "latest_solve_verification",
            "solver_metadata",
        ] {
            assert_eq!(saved[key], before[key], "{key}");
        }
        drop(app);

        let mut reopened = started();
        show_fixture(&mut reopened, &manifest, runs.finish(1.0), true);
        assert_eq!(reopened.outline.saved_filters(), filters);
        assert_eq!(reopened.active_field, field);
        assert_eq!(reopened.colormap.preset, crate::render::ColorMap::Coolwarm);
        assert!(reopened.colormap.reversed && reopened.colormap.log);
        assert_eq!(reopened.colormap.custom_range, [1.0, 4.0]);
        assert_eq!(
            reopened.colormap.range_mode,
            crate::render::RangeMode::Custom
        );
        assert_eq!(reopened.camera, camera);
        assert_eq!(reopened.representation, RepresentationMode::Wireframe);
        assert!(!reopened.has_unsaved_work());
        reopened.colormap.steps = 4;
        send_save_key(&mut reopened, false);
        assert!(!reopened.has_unsaved_work());
    }

    #[test]
    fn a_result_refresh_accepts_solver_updates_but_preserves_the_disk_edit_check() {
        let runs = Runs::new("solved-digest");
        let manifest = fixture_project(&runs);
        let mut app = started();
        show_fixture(&mut app, &manifest, runs.finish(1.0), true);
        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 15);

        let mut on_disk = PreviewProject::load_safe(&manifest).unwrap().project;
        on_disk
            .extensions
            .insert("solver_metadata", r#"{"run":2}"#)
            .unwrap();
        on_disk.save_atomic(&manifest).unwrap();
        show_fixture(&mut app, &manifest, runs.finish(2.0), false);
        app.trigger_save_project();
        wait_desktop_idle(&mut app, 15);
        assert!(!app.has_unsaved_work());
        let mut on_disk = PreviewProject::load_safe(&manifest).unwrap().project;
        assert!(
            on_disk
                .extensions
                .get("solver_metadata")
                .unwrap()
                .contains('2')
        );

        app.add_default_filter("slice");
        wait_desktop_idle(&mut app, 15);
        on_disk.name = "Changes from another program".into();
        on_disk.save_atomic(&manifest).unwrap();
        let expected = std::fs::read(&manifest).unwrap();
        show_fixture(&mut app, &manifest, runs.finish(3.0), false);
        app.trigger_save_project();
        wait_desktop_idle(&mut app, 15);
        assert!(app.has_unsaved_work());
        assert!(matches!(
            app.session.save_problem,
            Some((
                _,
                crate::project_persistence::SaveError::ChangedOnDisk { .. }
            ))
        ));
        assert_eq!(std::fs::read(&manifest).unwrap(), expected);
    }

    #[test]
    fn an_unrecordable_result_warns_before_discarding_filters() {
        let runs = Runs::new("unrecordable");
        let result = runs.finish(1.0).unwrap();
        let mut app = started();
        app.request_open(result.path.clone());
        wait_desktop_idle(&mut app, 15);
        assert!(!app.has_unsaved_work());
        assert!(app.save_target().is_none());
        assert!(
            app.save_unavailable_reason()
                .unwrap()
                .contains("cannot reopen")
        );
        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 15);
        assert!(app.has_unsaved_work());
        app.request(Leaving::Close);
        assert_eq!(app.session.question, Some(Leaving::Close));
        app.answer(UnsavedChoice::Cancel);
        let missing = result.path.with_file_name("missing.vtu");
        app.request_open(missing.clone());
        assert_eq!(app.session.question, Some(Leaving::Open(missing)));
        app.answer(UnsavedChoice::Discard);
        wait_desktop_idle(&mut app, 15);
        assert!(app.outline.saved_filters().nodes.is_empty());
        assert!(!app.has_unsaved_work());
    }

    #[test]
    fn a_new_solver_result_keeps_a_filter_that_loses_its_input_field() {
        let runs = Runs::new("solved-lost-field");
        let manifest = fixture_project(&runs);
        let first = runs.finish(1.0).unwrap();
        let mut result: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&first.path).unwrap()).unwrap();
        result["dataset"]["fields"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({
                "name": "flow_inlet:other", "association": "point", "components": 1,
                "values": [0,0,1,1,0,0,1,1],
            }));
        std::fs::write(&first.path, serde_json::to_vec(&result).unwrap()).unwrap();
        let mut app = started();
        show_fixture(&mut app, &manifest, Some(first), true);
        app.outline
            .add_filter(Operation::Contour {
                field: "flow_inlet:other".into(),
                value: 0.5,
            })
            .unwrap();
        app.run_pipeline_with_options(
            RenderQuality::Exact,
            None,
            Duration::ZERO,
            "Run filter".into(),
        );
        wait_desktop_idle(&mut app, 15);
        assert!(
            app.committed_outputs.as_ref().unwrap().output[&NodeId(7)]
                .failure()
                .is_none()
        );
        let filters = app.outline.saved_filters();

        show_fixture(&mut app, &manifest, runs.finish(2.0), false);
        assert_eq!(shown_speed(&app), Some(2.0));
        assert_eq!(app.outline.saved_filters(), filters);
        assert!(
            app.committed_outputs.as_ref().unwrap().output[&NodeId(7)]
                .failure()
                .is_some()
        );
        assert!(app.has_unsaved_work());
        assert!(app.session.question.is_none());
        app.trigger_save_project();
        wait_desktop_idle(&mut app, 15);
        assert!(!app.has_unsaved_work());

        let mut reopened = started();
        show_fixture(&mut reopened, &manifest, runs.finish(2.0), true);
        assert_eq!(reopened.outline.saved_filters(), filters);
        assert!(
            reopened.committed_outputs.as_ref().unwrap().output[&NodeId(7)]
                .failure()
                .is_some()
        );
    }

    #[test]
    fn a_new_run_replaces_the_result_and_keeps_the_view_and_the_filters() {
        let runs = Runs::new("replace");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));
        app.add_default_filter("slice");
        app.camera.distance = 3.25;
        app.active_field = Some((Association::Cell, "pressure_pa".into()));

        app.show_run(&runs.project(), None, false, None);
        assert_eq!(shown_speed(&app), Some(1.0));
        assert!(
            app.status_banner
                .as_ref()
                .unwrap()
                .0
                .contains("earlier run")
        );

        app.show_run(&runs.project(), runs.finish(2.0), false, None);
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
    fn the_status_strip_names_the_project_of_a_run_and_not_its_result_file() {
        let runs = Runs::new("strip");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        app.status_banner = None;
        let text = crate::app::tests::drawn_text(|ui| app.show_time_and_tasks_bars(ui, false));
        assert!(text.contains("project.json"), "{text}");
        assert!(!text.contains("solution.json"), "{text}");
    }

    #[test]
    fn the_same_run_is_not_read_again() {
        let runs = Runs::new("same");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        let jobs = app.jobs.records().len();
        app.show_run(&runs.project(), runs.finish(1.0), false, None);
        assert_eq!(app.jobs.records().len(), jobs);
    }

    #[test]
    fn a_first_run_fills_an_empty_view_and_leaves_another_file_open() {
        let runs = Runs::new("first");
        let mut app = started();
        app.show_run(&runs.project(), None, true, None);
        app.show_run(&runs.project(), runs.finish(1.0), false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));

        let cube =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        app.open_path(cube.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(app.source_path, Some(cube));
    }

    #[test]
    fn a_result_that_cannot_be_read_is_tried_again_after_the_next_change() {
        let runs = Runs::new("retry");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        let broken = runs.finish(2.0);
        std::fs::write(
            &broken.as_ref().unwrap().path,
            r#"{"provenance": {"solver": 1"#,
        )
        .unwrap();
        app.show_run(&runs.project(), broken, false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));
        assert!(app.status_banner.as_ref().unwrap().1);
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));
    }

    #[test]
    fn a_new_run_shows_even_when_a_kept_filter_fails_on_it() {
        let runs = Runs::new("failing-filter");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        app.outline
            .add_filter(Operation::Contour {
                field: "missing".into(),
                value: 1.0,
            })
            .unwrap();
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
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
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        let broken = runs.folder.join("broken.vtu");
        std::fs::write(&broken, "broken").unwrap();
        app.open_path(broken.clone(), Duration::ZERO);
        wait_desktop_idle(&mut app, 15);
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));

        app.open_path(broken, Duration::ZERO);
        app.show_run(&runs.project(), runs.finish(3.0), false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(3.0));
    }

    #[test]
    fn a_waiting_run_that_became_outdated_is_not_shown() {
        let runs = Runs::new("outdated-waiting");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        let broken = runs.folder.join("broken.vtu");
        std::fs::write(&broken, "broken").unwrap();
        app.open_path(broken, Duration::ZERO);
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
        app.show_run(&runs.project(), None, false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(1.0));
    }

    #[test]
    fn a_new_run_leaves_the_path_that_the_user_types() {
        let runs = Runs::new("typed-path");
        let mut app = started();
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        wait_desktop_idle(&mut app, 15);
        app.open_path_input = "/half/a/pa".into();
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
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
        app.show_run(&runs.project(), runs.finish(1.0), true, None);
        let start = Instant::now();
        while app.shown_run.is_none() {
            assert!(start.elapsed() < Duration::from_secs(15));
            app.poll_job_events();
        }
        app.show_run(&runs.project(), runs.finish(2.0), false, None);
        wait_desktop_idle(&mut app, 15);
        assert_eq!(shown_speed(&app), Some(2.0));
        assert!(app.camera.distance < 20.0);
    }
}
