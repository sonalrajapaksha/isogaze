use super::{chrome::ui_control, scene::SceneLook, *};
use crate::design::{ControlKind, Palette};
use crate::jobs::JobEvent;
use crate::render::{
    DEFAULT_MOVIE_FPS, DEFAULT_MOVIE_SECONDS, Lighting, Movie, MovieFormat, OutlineCache, Painter,
    Particles, PictureRequest, RangeMode, TimeStep, default_field_choice, find_ffmpeg,
    opacity_around_particles, orbit, step_at, write_picture,
};
use isogaze_core::{admission::ProductBudgets, graph::CancellationToken, resources::Resources};
use std::sync::atomic::{AtomicUsize, Ordering};

const SIZES: [(&str, [usize; 2]); 4] = [
    ("HD", [1280, 720]),
    ("Full HD", [1920, 1080]),
    ("4K", [3840, 2160]),
    ("8K", [7680, 4320]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Subject {
    Picture,
    Orbit,
    TimeSteps,
    Particles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileKind {
    Mp4,
    Gif,
    Folder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Background {
    AsShown,
    White,
    Black,
    Clear,
}

struct Running {
    job_id: u64,
    done: Arc<AtomicUsize>,
    frames: usize,
    cancellation: CancellationToken,
}

pub(super) struct PictureExport {
    pub(super) is_open: bool,
    pub(super) subject: Subject,
    pub(super) kind: FileKind,
    pub(super) size: [usize; 2],
    use_view_size: bool,
    pub(super) background: Background,
    pub(super) shows_legend: bool,
    pub(super) shows_axes: bool,
    pub(super) is_traced: bool,
    pub(super) samples: u32,
    pub(super) seconds: f64,
    pub(super) frames_per_second: u32,
    pub(super) path: String,
    pub(super) replaces: bool,
    running: Option<Running>,
    message: Option<(String, bool)>,
}

impl Default for PictureExport {
    fn default() -> Self {
        Self {
            is_open: false,
            subject: Subject::Picture,
            kind: FileKind::Mp4,
            size: [1920, 1080],
            use_view_size: true,
            background: Background::AsShown,
            shows_legend: true,
            shows_axes: true,
            is_traced: false,
            samples: 16,
            seconds: f64::from(DEFAULT_MOVIE_SECONDS),
            frames_per_second: DEFAULT_MOVIE_FPS,
            path: String::new(),
            replaces: false,
            running: None,
            message: None,
        }
    }
}

impl PictureExport {
    fn ending(&self) -> &'static str {
        match (self.subject, self.kind) {
            (Subject::Picture, _) => "png",
            (_, FileKind::Mp4) => "mp4",
            (_, FileKind::Gif) => "gif",
            (_, FileKind::Folder) => "",
        }
    }

    fn follow_ending(&mut self) {
        let path = PathBuf::from(&self.path).with_extension(self.ending());
        self.path = path.display().to_string();
    }

    fn frames(&self, steps: usize) -> usize {
        match self.subject {
            Subject::Picture => 1,
            Subject::TimeSteps => steps,
            Subject::Orbit | Subject::Particles => {
                (self.seconds * f64::from(self.frames_per_second)).round() as usize
            }
        }
    }
}

struct MovieJob {
    subject: Subject,
    look: SceneLook,
    snapshot: Arc<RenderSnapshot>,
    is_smooth: bool,
    camera: Camera,
    steps: Vec<TimeStep>,
    velocity: Option<(Association, String)>,
    request: PictureRequest,
    kind: FileKind,
    frames: usize,
    frames_per_second: u32,
    destination: PathBuf,
    overwrite: OverwritePolicy,
    budgets: Arc<ProductBudgets>,
}

impl MovieJob {
    fn finish(&self, snapshot: Arc<RenderSnapshot>) -> Arc<RenderSnapshot> {
        if self.is_smooth {
            snapshot.with_smooth_normals()
        } else {
            snapshot
        }
    }

    fn run(mut self, done: &AtomicUsize, cancellation: &CancellationToken) -> Result<(), String> {
        let mut painter = Painter::new();
        if self.subject == Subject::Picture {
            let picture = painter
                .draw(&self.snapshot, &self.camera, &self.request, cancellation)
                .map_err(|error| error.to_string())?;
            return write_picture(&picture, &self.destination, self.overwrite, cancellation)
                .map_err(|error| error.to_string());
        }
        let flow = match (self.subject, &self.velocity) {
            (Subject::Particles, Some((association, name))) => {
                let cancelled = || cancellation.is_cancelled();
                Some(Particles::trace(
                    &self.steps,
                    *association,
                    name,
                    cancelled,
                )?)
            }
            (Subject::Particles, None) => return Err("There is no velocity field".into()),
            _ => None,
        };
        if self.look.colors.range_mode != RangeMode::Custom
            && self.steps.len() > 1
            && let Some((association, name)) = self
                .look
                .field
                .clone()
                .or_else(|| default_field_choice(&self.steps[0].1))
        {
            self.look.colors.range_mode = RangeMode::AllTime;
            self.look.colors.all_time_range = self.look.whole_range(
                &self.steps,
                association,
                &name,
                &self.budgets,
                cancellation,
            )?;
        }
        let movie = Movie {
            frames: self.frames,
            frames_per_second: self.frames_per_second,
            picture: self.request.clone(),
            format: match self.kind {
                FileKind::Mp4 => MovieFormat::Mp4,
                FileKind::Gif => MovieFormat::Gif,
                FileKind::Folder => MovieFormat::Folder,
            },
            destination: &self.destination,
            overwrite: self.overwrite,
            ffmpeg: find_ffmpeg(),
        };
        if self.subject == Subject::Particles {
            let opacity = &mut self.look.opacities.source;
            *opacity = opacity_around_particles(*opacity, &self.steps[0].1);
            if self
                .look
                .field
                .as_ref()
                .is_none_or(|(_, name)| name != crate::render::PARTICLE_FIELD)
            {
                self.look.colors.range_mode = RangeMode::Data;
            }
        }
        let mut known: Option<(usize, Arc<RenderSnapshot>)> = None;
        let mut outlines = OutlineCache::default();
        let mut at_step = |step: usize| -> Result<Arc<RenderSnapshot>, String> {
            if let Some((shown, snapshot)) = &known
                && *shown == step
            {
                return Ok(Arc::clone(snapshot));
            }
            let snapshot =
                self.look
                    .build_step(&self.steps[step].1, &self.budgets, cancellation)?;
            let snapshot = if flow.is_some() {
                snapshot.particle_shell(&mut outlines)
            } else {
                snapshot
            };
            known = Some((step, Arc::clone(&snapshot)));
            Ok(snapshot)
        };
        movie
            .write(
                &mut painter,
                cancellation,
                |frame| match &flow {
                    Some(flow) => {
                        let time = flow.time(frame, self.frames);
                        let snapshot =
                            at_step(step_at(&self.steps, time))?.with_particles(flow, time)?;
                        Ok((self.finish(snapshot), self.camera))
                    }
                    None if self.subject == Subject::TimeSteps => {
                        Ok((self.finish(at_step(frame)?), self.camera))
                    }
                    None => {
                        let mut camera = orbit(&self.camera, frame, self.frames);
                        camera.center_picture(&self.snapshot, self.request.size);
                        Ok((Arc::clone(&self.snapshot), camera))
                    }
                },
                |frames| done.store(frames, Ordering::Relaxed),
            )
            .map_err(|error| error.to_string())
    }
}

impl DesktopApp {
    pub(super) fn time_steps(&self) -> Vec<TimeStep> {
        match self.time.series() {
            Some(series) => series
                .frames
                .iter()
                .map(|frame| (frame.time, Arc::clone(&frame.dataset)))
                .collect(),
            None => self
                .active_dataset
                .iter()
                .map(|dataset| (0.0, Arc::clone(dataset)))
                .collect(),
        }
    }

    pub(super) fn save_picture(&mut self, theme: egui::Theme) -> Result<(), String> {
        use super::picture_work::PictureState;
        let state = self.picture_work.state();
        match &state {
            Some(PictureState::Preparing { .. }) => {
                return Err(
                    "The full picture is still being prepared. Wait for it before saving".into(),
                );
            }
            Some(PictureState::Stopped | PictureState::Failed(_)) => {
                let button = super::viewport::picture_retry_label(state.as_ref());
                return Err(format!(
                    "The full picture was not prepared. Press {} in the 3D view before saving",
                    button.unwrap_or_default()
                ));
            }
            _ => {}
        }
        let snapshot = self
            .render_snapshot
            .clone()
            .ok_or("Open a result before you save a picture")?;
        if snapshot.is_simpler() {
            return Err(
                "The view shows a simpler model because there is too little free memory, and a saved picture must show the full one. Close other programs, open the model again and save the picture then"
                    .into(),
            );
        }
        let export = &self.picture_export;
        let destination = PathBuf::from(export.path.trim());
        if destination.file_name().is_none() {
            return Err("Enter the file to write".into());
        }
        let mut style = self.view_style(theme, false);
        match export.background {
            Background::AsShown => {}
            Background::White => style.background = [u8::MAX; 4],
            Background::Black => style.background = [0, 0, 0, 255],
            Background::Clear => style.background = [0; 4],
        }
        if export.subject == Subject::Particles {
            style.representation = crate::render::RepresentationMode::Surface;
        }
        if export.is_traced {
            style.lighting = Lighting {
                occlusion: true,
                shadows: true,
            };
        }
        let view = self.viewport_raster.physical_size;
        let mut size = export.size;
        if export.use_view_size && view.iter().all(|&side| side >= 16) {
            size = view;
            if export.subject != Subject::Picture && export.kind == FileKind::Mp4 {
                size = size.map(|side| side.next_multiple_of(2));
            }
        }
        let request = PictureRequest {
            size,
            style,
            samples: export.samples,
            is_traced: export.is_traced,
            shows_legend: export.shows_legend,
            shows_axes: export.shows_axes,
        };
        request.check().map_err(|error| error.to_string())?;
        let steps = self.time_steps();
        let mut camera = self.camera;
        camera.frame_picture(&snapshot, size, export.subject == Subject::Orbit);
        let frames = export.frames(steps.len());
        let budgets = self.jobs.budgets_result()?;
        let job = MovieJob {
            budgets: Arc::clone(&budgets),
            subject: export.subject,
            look: self.scene_look(),
            is_smooth: self.picture_view.is_smooth,
            camera,
            velocity: self
                .active_dataset
                .as_deref()
                .and_then(streamlines::velocity_field),
            steps,
            kind: export.kind,
            frames,
            frames_per_second: export.frames_per_second,
            overwrite: if export.replaces {
                OverwritePolicy::Overwrite
            } else {
                OverwritePolicy::FailIfExists
            },
            destination: destination.clone(),
            snapshot,
            request,
        };
        let memory = job.request.most_bytes(&job.snapshot) + job.look.volume_bytes();
        let lease = budgets
            .reserve(
                Resources {
                    memory,
                    ..Resources::default()
                },
                "the picture",
            )
            .map_err(|error| error.to_string())?;
        let done = Arc::new(AtomicUsize::new(0));
        let cancellation = CancellationToken::default();
        let (counter, token) = (Arc::clone(&done), cancellation.clone());
        let label = format!("Save {}", file_label(&destination));
        let job_id = self.jobs.submit_project_task(label, move |job_id| {
            let result = job.run(&counter, &token).map(|()| destination);
            drop(lease);
            JobEvent::PictureSaved { job_id, result }
        })?;
        self.jobs.let_user_cancel(job_id, cancellation.clone());
        self.picture_export.message = None;
        self.picture_export.running = Some(Running {
            job_id,
            done,
            frames,
            cancellation,
        });
        Ok(())
    }

    pub(super) fn picture_saved(&mut self, job_id: u64, result: Result<PathBuf, String>) {
        let was_running = self
            .picture_export
            .running
            .take_if(|running| running.job_id == job_id);
        if was_running.is_none() {
            return;
        }
        let message = match result {
            Ok(path) => (format!("Saved {}", file_label(&path)), false),
            Err(reason) => (reason, true),
        };
        self.status_banner = Some(message.clone());
        self.picture_export.message = Some(message);
    }

    pub(super) fn settle_picture(&mut self) {
        let stopped = self
            .picture_export
            .running
            .take_if(|running| !self.jobs.is_active(running.job_id));
        if stopped.is_some() {
            self.picture_export.message = Some(("The picture was not saved".into(), true));
        }
    }

    pub(super) fn ui_picture_export(&mut self, ctx: &egui::Context) {
        if !self.picture_export.is_open {
            return;
        }
        if self.picture_export.path.is_empty() {
            let folder = self
                .source_path
                .as_deref()
                .and_then(Path::parent)
                .unwrap_or(Path::new("."));
            self.picture_export.path = folder.join("isogaze-view.png").display().to_string();
        }
        if self.picture_export.use_view_size {
            let view = self.viewport_raster.physical_size;
            if view.iter().all(|&side| side >= 16) {
                self.picture_export.size = view;
            }
        }
        let steps = self.time.series().map_or(1, |series| series.frames.len());
        let can_flow = self
            .active_dataset
            .as_deref()
            .is_some_and(|mesh| streamlines::velocity_field(mesh).is_some());
        let mut is_open = true;
        let mut saves = false;
        egui::Window::new("Save picture or video")
            .open(&mut is_open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                saves = self.picture_export.form(ui, steps, can_flow);
            });
        self.picture_export.is_open = is_open;
        if self.picture_export.running.is_some() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if saves && let Err(reason) = self.save_picture(ctx.theme()) {
            self.picture_export.message = Some((reason, true));
        }
    }
}

fn row(ui: &mut egui::Ui, name: &str, contents: impl FnOnce(&mut egui::Ui)) {
    ui.label(name);
    ui.horizontal(contents);
    ui.end_row();
}

fn number<T: egui::emath::Numeric>(
    ui: &mut egui::Ui,
    name: &str,
    value: &mut T,
    range: std::ops::RangeInclusive<T>,
    suffix: &str,
) {
    let response = ui.add(
        egui::DragValue::new(value)
            .range(range)
            .suffix(suffix)
            .update_while_editing(false),
    );
    label_accesskit_node(ui.ctx(), response.id, name);
}

impl PictureExport {
    fn form(&mut self, ui: &mut egui::Ui, steps: usize, can_flow: bool) -> bool {
        let is_running = self.running.is_some();
        let before = (self.subject, self.kind);
        ui.add_enabled_ui(!is_running, |ui| {
            egui::Grid::new("isogaze_picture_form")
                .num_columns(2)
                .spacing([16.0, 8.0])
                .show(ui, |ui| self.fields(ui, steps, can_flow));
        });
        if before != (self.subject, self.kind) {
            self.follow_ending();
        }
        ui.separator();
        let palette = Palette::for_ui(ui);
        let mut saves = false;
        if let Some(running) = &self.running {
            let done = running.done.load(Ordering::Relaxed);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if running.frames > 1 {
                    format!("{done} of {} frames", running.frames)
                } else {
                    "Drawing the picture".into()
                });
                if ui_control(ui, "Cancel", ControlKind::Quiet, true).clicked() {
                    running.cancellation.cancel();
                }
            });
        } else {
            saves = ui_control(ui, "Save", ControlKind::Primary, true).clicked();
        }
        if let Some((message, is_error)) = &self.message {
            let color = if *is_error {
                palette.fault
            } else {
                palette.secondary
            };
            ui.add(egui::Label::new(egui::RichText::new(message).color(color)).wrap());
        }
        saves
    }

    fn fields(&mut self, ui: &mut egui::Ui, steps: usize, can_flow: bool) {
        row(ui, "Show", |ui| {
            for (subject, name, is_possible, reason) in [
                (Subject::Picture, "This view", true, ""),
                (Subject::Orbit, "Turn around", true, ""),
                (
                    Subject::TimeSteps,
                    "Time steps",
                    steps > 1,
                    "This result has only one time step",
                ),
                (
                    Subject::Particles,
                    "Moving particles",
                    can_flow,
                    "This result has no velocity field",
                ),
            ] {
                ui.add_enabled_ui(is_possible, |ui| {
                    ui.selectable_value(&mut self.subject, subject, name)
                        .on_disabled_hover_text(reason);
                });
            }
        });
        if self.subject != Subject::Picture {
            row(ui, "Format", |ui| {
                for (kind, name, hint) in [
                    (FileKind::Mp4, "MP4 video", "Needs ffmpeg on this computer"),
                    (
                        FileKind::Gif,
                        "Animated GIF",
                        "At most 256 colors for each frame",
                    ),
                    (FileKind::Folder, "PNG files", "One file for each frame"),
                ] {
                    ui.selectable_value(&mut self.kind, kind, name)
                        .on_hover_text(hint);
                }
            });
            row(ui, "Length", |ui| {
                if self.subject == Subject::TimeSteps {
                    ui.label(format!("{steps} time steps, one frame each"));
                } else {
                    number(ui, "Length", &mut self.seconds, 0.5..=60.0, " s");
                }
                number(
                    ui,
                    "Frames for each second",
                    &mut self.frames_per_second,
                    1..=60,
                    " frames/s",
                );
            });
        }
        row(ui, "Size", |ui| {
            let most = crate::render::MOST_PICTURE_SIDE;
            ui.selectable_value(&mut self.use_view_size, true, "Size of the view");
            ui.add_enabled_ui(!self.use_view_size, |ui| {
                number(ui, "Width", &mut self.size[0], 16..=most, " px");
                ui.label("×");
                number(ui, "Height", &mut self.size[1], 16..=most, " px");
            });
            for (name, size) in SIZES {
                if ui
                    .selectable_label(!self.use_view_size && self.size == size, name)
                    .clicked()
                {
                    self.size = size;
                    self.use_view_size = false;
                }
            }
            if ui
                .selectable_label(
                    !self.use_view_size && !SIZES.iter().any(|(_, size)| *size == self.size),
                    "Custom",
                )
                .clicked()
            {
                self.use_view_size = false;
            }
        });
        let can_be_clear = self.subject == Subject::Picture || self.kind == FileKind::Folder;
        if !can_be_clear && self.background == Background::Clear {
            self.background = Background::AsShown;
        }
        row(ui, "Background", |ui| {
            for (background, name) in [
                (Background::AsShown, "As shown"),
                (Background::White, "White"),
                (Background::Black, "Black"),
            ] {
                ui.selectable_value(&mut self.background, background, name);
            }
            ui.add_enabled_ui(can_be_clear, |ui| {
                ui.selectable_value(&mut self.background, Background::Clear, "Transparent")
                    .on_disabled_hover_text("Only PNG files keep a transparent background");
            });
        });
        row(ui, "Include", |ui| {
            ui.checkbox(&mut self.shows_legend, "Legend");
            ui.checkbox(&mut self.shows_axes, "Axes");
        });
        row(ui, "Quality", |ui| {
            if ui
                .checkbox(&mut self.is_traced, "Ray traced")
                .on_hover_text("Exact shadows and dark corners. Slower.")
                .changed()
            {
                self.samples = if self.is_traced { 64 } else { 16 };
            }
            number(
                ui,
                "Samples for each pixel",
                &mut self.samples,
                4..=1024,
                " samples",
            );
        });
        row(ui, "File", |ui| {
            let response = ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(340.0));
            label_accesskit_node(ui.ctx(), response.id, "File to write");
        });
        row(ui, "", |ui| {
            ui.checkbox(&mut self.replaces, "Replace it if it exists");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{inside::tests::opened, tests::wait_desktop_idle};
    use crate::render::whole_range;

    fn asked(app: &mut DesktopApp, subject: Subject, kind: FileKind, path: &Path) {
        app.picture_export = PictureExport {
            subject,
            kind,
            size: [96, 64],
            samples: 1,
            seconds: 0.5,
            frames_per_second: 8,
            path: path.display().to_string(),
            ..PictureExport::default()
        };
    }

    #[test]
    fn pictures_and_movies_are_saved_by_the_worker_and_never_replaced_without_leave() {
        let folder = tempfile::tempdir().unwrap();
        let mut app = opened("time-series/f-time.pvd");
        app.viewport_raster.physical_size = [132, 84];
        for (subject, kind, name) in [
            (Subject::Picture, FileKind::Mp4, "view.png"),
            (Subject::Orbit, FileKind::Gif, "turn.gif"),
            (Subject::TimeSteps, FileKind::Folder, "steps"),
        ] {
            let path = folder.path().join(name);
            asked(&mut app, subject, kind, &path);
            app.save_picture(egui::Theme::Light).unwrap();
            wait_desktop_idle(&mut app, 30);
            let (message, is_error) = app.picture_export.message.clone().unwrap();
            assert!(!is_error && path.exists(), "{message}");
        }
        assert_eq!(folder.path().join("steps").read_dir().unwrap().count(), 3);
        let path = folder.path().join("view.png");
        let before = std::fs::read(&path).unwrap();
        assert_eq!(&before[16..24], &[0, 0, 0, 132, 0, 0, 0, 84]);
        asked(&mut app, Subject::Picture, FileKind::Mp4, &path);
        app.picture_export.background = Background::White;
        app.save_picture(egui::Theme::Light).unwrap();
        wait_desktop_idle(&mut app, 30);
        assert!(app.picture_export.message.as_ref().unwrap().1);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn a_picture_waits_for_the_current_model_instead_of_saving_the_previous_view() {
        let folder = tempfile::tempdir().unwrap();
        let mut app = opened("f-cube.vtu");
        let path = folder.path().join("view.png");
        asked(&mut app, Subject::Picture, FileKind::Mp4, &path);
        app.rebuild_render_snapshot();

        assert_eq!(
            app.save_picture(egui::Theme::Light),
            Err("The full picture is still being prepared. Wait for it before saving".into())
        );
        assert!(!path.exists());

        assert!(app.picture_work.cancel());
        app.wait_for_the_picture();
        assert_eq!(
            app.save_picture(egui::Theme::Light),
            Err("The full picture was not prepared. Press Prepare picture in the 3D view before saving".into())
        );
        assert!(!path.exists());

        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        app.save_picture(egui::Theme::Light).unwrap();
        wait_desktop_idle(&mut app, 30);
        assert!(path.exists());
    }

    #[test]
    fn a_cancelled_movie_leaves_no_file() {
        let folder = tempfile::tempdir().unwrap();
        let mut app = opened("f-mesh.vtu");
        let path = folder.path().join("turn.gif");
        asked(&mut app, Subject::Orbit, FileKind::Gif, &path);
        app.picture_export.seconds = 60.0;
        app.picture_export.frames_per_second = 60;
        app.save_picture(egui::Theme::Light).unwrap();
        assert!(app.jobs.request_cancel());
        wait_desktop_idle(&mut app, 30);
        assert!(app.picture_export.message.as_ref().unwrap().1);
        assert_eq!(folder.path().read_dir().unwrap().count(), 0);
    }

    #[test]
    fn the_file_name_follows_the_format() {
        let mut export = PictureExport {
            path: "/results/view.png".into(),
            subject: Subject::Orbit,
            ..PictureExport::default()
        };
        for (kind, name) in [
            (FileKind::Gif, "view.gif"),
            (FileKind::Folder, "view"),
            (FileKind::Mp4, "view.mp4"),
        ] {
            export.kind = kind;
            export.follow_ending();
            assert!(export.path.ends_with(name), "{}", export.path);
        }
    }

    fn series_app() -> DesktopApp {
        opened("time-series/f-time.pvd")
    }

    #[test]
    fn a_filter_field_has_one_range_for_all_time_steps() {
        use isogaze_core::operators::Calculator;
        let mut app = series_app();
        app.outline
            .add_filter(Operation::Calculator(Calculator {
                name: "twice".into(),
                association: Association::Point,
                formula: "pressure * 2".into(),
            }))
            .unwrap();
        app.run_pipeline_with_options(RenderQuality::Exact, None, Duration::ZERO, "run".into());
        wait_desktop_idle(&mut app, 20);
        app.active_field = Some((Association::Point, "twice".into()));
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let source = whole_range(
            &app.time_steps(),
            Association::Point,
            "pressure",
            VectorDisplay::Magnitude,
        )
        .unwrap();
        let expected = Some(source.map(|bound| 2.0 * bound));
        app.colormap.range_mode = RangeMode::AllTime;
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        let end = std::time::Instant::now() + Duration::from_secs(10);
        let context = egui::Context::default();
        let shown = |app: &DesktopApp| {
            app.render_snapshot
                .as_ref()
                .unwrap()
                .color_transfer
                .all_time_range
        };
        while shown(&app).is_none() && std::time::Instant::now() < end {
            app.poll_color_range(&context);
            app.receive_picture();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(shown(&app), expected);
    }

    #[test]
    fn a_step_shows_the_last_run_and_keeps_what_works() {
        let mut app = series_app();
        app.outline.clear_filters();
        let slice = app
            .outline
            .add_filter(Operation::Slice {
                field: "pressure".into(),
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            })
            .unwrap();
        app.outline.select_node(NodeId(1));
        let broken = app
            .outline
            .add_filter(Operation::Contour {
                field: "missing".into(),
                value: 1.0,
            })
            .unwrap();
        app.run_pipeline_with_options(RenderQuality::Exact, None, Duration::ZERO, "run".into());
        wait_desktop_idle(&mut app, 20);
        let outputs = &app.committed_outputs.as_ref().unwrap().output;
        assert!(outputs[&slice].dataset().is_some());
        assert!(outputs[&broken].failure().is_some());
        let steps = app.time_steps();
        let running = CancellationToken::default();
        let build = |app: &DesktopApp| {
            app.scene_look()
                .build_step(&steps[1].1, &app.jobs.budgets_result().unwrap(), &running)
                .unwrap()
                .triangles
                .iter()
                .map(|triangle| triangle.color)
                .collect::<Vec<_>>()
        };
        let before = build(&app);
        let mut edited = app
            .outline
            .nodes()
            .iter()
            .find(|node| node.id == slice)
            .unwrap()
            .clone();
        edited.operation = Operation::Slice {
            field: "pressure".into(),
            normal: [0.0, 0.0, 1.0],
            offset: 0.1,
        };
        app.outline.update_node(edited).unwrap();
        assert_eq!(build(&app), before);
    }
}
