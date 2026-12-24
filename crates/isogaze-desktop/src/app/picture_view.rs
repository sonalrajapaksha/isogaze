use super::{inside::settings_menu, picture_work::PictureState, viewport_raster::ViewTexture, *};
use crate::design::Palette;
use crate::render::{Lighting, Picture, StillPicture, TracedModel, ViewStyle, draw_axis_lines};
use isogaze_core::{
    graph::CancellationToken,
    resources::{Lease, Resources},
};
use std::sync::{
    Weak,
    mpsc::{Receiver, Sender, channel},
};

const TRACED_SAMPLES: u32 = 256;
const WINDOW_THREADS: usize = 2;

type KeptModel = Arc<Mutex<Option<(Weak<RenderSnapshot>, TracedModel, Lease)>>>;

struct Subject {
    snapshot: Weak<RenderSnapshot>,
    camera: Camera,
    style: ViewStyle,
    size: [usize; 2],
}

impl Subject {
    fn is_shown(&self, other: &Self) -> bool {
        self.snapshot.ptr_eq(&other.snapshot)
            && self.camera == other.camera
            && self.style == other.style
            && self.size == other.size
    }
}

enum Progress {
    Drawn(u32, Vec<u8>),
    Failed(String),
}

struct Still {
    subject: Subject,
    cancellation: CancellationToken,
    progress: Receiver<Progress>,
    samples: u32,
    failure: Option<String>,
}

impl Drop for Still {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

#[derive(Default)]
pub(super) struct PictureView {
    pub(super) is_smooth: bool,
    pub(super) lighting: Lighting,
    pub(super) is_traced: bool,
    still: Option<Still>,
    texture: Option<egui::TextureHandle>,
    model: KeptModel,
}

impl PictureView {
    pub(super) fn shown(&self) -> Option<ViewTexture> {
        let still = self.still.as_ref()?;
        let texture = self.texture.as_ref()?;
        (still.samples > 0).then(|| ViewTexture {
            id: texture.id(),
            size: texture.resolution(),
        })
    }

    pub(super) fn status(&self) -> Option<(String, bool)> {
        if !self.is_traced {
            return None;
        }
        let Some(still) = &self.still else {
            return Some(("Ray tracing starts when the view rests".into(), false));
        };
        Some(match &still.failure {
            Some(reason) => (reason.clone(), true),
            None if still.samples < TRACED_SAMPLES => (
                format!("Ray tracing: {} of {TRACED_SAMPLES} samples", still.samples),
                false,
            ),
            None => (format!("Ray traced with {TRACED_SAMPLES} samples"), false),
        })
    }

    fn receive(&mut self, ctx: &egui::Context) {
        let Some(still) = &mut self.still else {
            return;
        };
        let mut newest = None;
        for progress in still.progress.try_iter() {
            match progress {
                Progress::Drawn(samples, pixels) => newest = Some((samples, pixels)),
                Progress::Failed(reason) => still.failure = Some(reason),
            }
        }
        if let Some((samples, pixels)) = newest {
            still.samples = samples;
            let image = egui::ColorImage::from_rgba_unmultiplied(still.subject.size, &pixels);
            match &mut self.texture {
                Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "isogaze_traced_view",
                        image,
                        egui::TextureOptions::LINEAR,
                    ));
                }
            }
        }
    }
}

fn keep_model(
    kept: &KeptModel,
    snapshot: &Arc<RenderSnapshot>,
    budgets: Result<Arc<isogaze_core::admission::ProductBudgets>, String>,
    cancellation: &CancellationToken,
) -> Result<(), String> {
    let mut kept = kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let is_known = kept
        .as_ref()
        .is_some_and(|(known, ..)| std::ptr::eq(known.as_ptr(), Arc::as_ptr(snapshot)));
    if is_known {
        return Ok(());
    }
    *kept = None;
    let lease = budgets?
        .reserve(
            Resources {
                memory: TracedModel::most_bytes(snapshot),
                ..Resources::default()
            },
            "the ray-traced view",
        )
        .map_err(|error| error.to_string())?;
    let model = TracedModel::build(snapshot, cancellation).ok_or("Ray tracing was stopped")?;
    lease.mark_allocated();
    *kept = Some((Arc::downgrade(snapshot), model, lease));
    Ok(())
}

fn trace(
    kept: &KeptModel,
    subject: &Subject,
    cancellation: &CancellationToken,
    progress: &Sender<Progress>,
    ctx: &egui::Context,
) {
    let kept = kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Some((_, model, _)) = kept.as_ref() else {
        return;
    };
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .saturating_sub(WINDOW_THREADS)
        .max(1);
    let mut still = StillPicture::new(subject.size, [0, 0]);
    for sample in 1..=TRACED_SAMPLES {
        let went_on = still.add_sample(
            model,
            &subject.camera,
            subject.size,
            &subject.style,
            threads,
            cancellation,
        );
        if !went_on {
            return;
        }
        if sample.is_power_of_two() || sample % 16 == 0 {
            let mut picture = Picture {
                size: subject.size,
                rgba: still.pixels(),
            };
            draw_axis_lines(&mut picture, &subject.camera, &subject.style);
            if progress
                .send(Progress::Drawn(sample, picture.rgba))
                .is_err()
            {
                return;
            }
            ctx.request_repaint();
        }
    }
}

impl DesktopApp {
    pub(super) fn trace_view(&mut self, ctx: &egui::Context) {
        let rests = self.viewport_raster.sharpening_due().is_none();
        let snapshot = self
            .render_snapshot
            .clone()
            .filter(|_| self.picture_view.is_traced && rests);
        let Some(snapshot) = snapshot else {
            self.picture_view.still = None;
            if !self.picture_view.is_traced {
                self.picture_view.texture = None;
                if let Ok(mut kept) = self.picture_view.model.try_lock() {
                    *kept = None;
                }
            }
            return;
        };
        let subject = Subject {
            snapshot: Arc::downgrade(&snapshot),
            camera: self.camera,
            style: ViewStyle {
                lighting: Lighting {
                    occlusion: true,
                    shadows: true,
                },
                ..self.view_style(ctx.theme(), false)
            },
            size: viewport_raster::cap_pixels(self.viewport_raster.physical_size),
        };
        let is_known = self
            .picture_view
            .still
            .as_ref()
            .is_some_and(|still| still.subject.is_shown(&subject));
        if !is_known {
            self.start_tracing(ctx, snapshot, subject);
        }
        self.picture_view.receive(ctx);
    }

    fn start_tracing(
        &mut self,
        ctx: &egui::Context,
        snapshot: Arc<RenderSnapshot>,
        subject: Subject,
    ) {
        self.picture_view.still = None;
        let cancellation = CancellationToken::default();
        let (sender, progress) = channel();
        let kept = Arc::clone(&self.picture_view.model);
        let budgets = self.jobs.budgets_result();
        let token = cancellation.clone();
        let ctx = ctx.clone();
        let drawn = Subject {
            snapshot: Weak::clone(&subject.snapshot),
            ..subject
        };
        std::thread::spawn(
            move || match keep_model(&kept, &snapshot, budgets, &token) {
                Ok(()) => trace(&kept, &drawn, &token, &sender, &ctx),
                Err(reason) if !token.is_cancelled() => {
                    let _ = sender.send(Progress::Failed(reason));
                    ctx.request_repaint();
                }
                Err(_) => {}
            },
        );
        self.picture_view.still = Some(Still {
            subject,
            cancellation,
            progress,
            samples: 0,
            failure: None,
        });
    }
}

#[allow(dead_code)]
impl DesktopApp {
    pub(super) fn ui_appearance(&mut self, ui: &mut egui::Ui) {
        settings_menu(ui, "Appearance", |ui| {
            ui.set_min_width(300.0);
            self.ui_inside(ui);
            ui.separator();
            ui.strong("Light");
            let mut rebuilds = false;
            if ui
                .checkbox(&mut self.picture_view.is_smooth, "Smooth shading")
                .on_hover_text("Rounds the light across faces that meet at less than 35°. The shape and the values do not change.")
                .changed()
            {
                rebuilds = true;
            }
            let lighting = &mut self.picture_view.lighting;
            let mut changed = ui
                .checkbox(&mut lighting.occlusion, "Darken corners")
                .on_hover_text("Ambient occlusion. It makes colors darker, so read values from the legend with this off.")
                .changed();
            changed |= ui
                .checkbox(&mut lighting.shadows, "Soft shadows")
                .on_hover_text("See-through surfaces neither cast nor receive shadows.")
                .changed();
            changed |= ui
                .checkbox(&mut self.picture_view.is_traced, "Ray trace when the view rests")
                .on_hover_text("Draws an exact still picture, with shadows and dark corners, that gets smoother with each sample.")
                .changed();
            self.render_dirty |= changed;
            if rebuilds {
                self.rebuild_render_snapshot();
            }
            ui.separator();
            if ui.button("Save picture or video…").clicked() {
                self.picture_export.is_open = true;
                ui.close();
            }
        });
    }
}

fn visible_picture_note(
    state: Option<&PictureState>,
    shows_previous_result: bool,
) -> Option<(String, bool)> {
    let note = state.and_then(PictureState::note);
    if !shows_previous_result {
        return note;
    }
    Some(match note {
        Some((message, is_error)) => (format!("Showing the previous result. {message}"), is_error),
        None => ("Showing the previous result".into(), false),
    })
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_view_notes(&mut self, ui: &mut egui::Ui, view: egui::Rect) {
        let palette = Palette::for_ui(ui);
        let notes = [
            (
                visible_picture_note(
                    self.picture_state.as_ref(),
                    self.active_dataset.is_some() && self.dataset_facts.is_none(),
                ),
                "The view shows the last picture until the new one is ready.",
                viewport::picture_retry_label(self.picture_state.as_ref()),
            ),
            (
                self.inside.status(),
                "The volume is an approximation. It is drawn from values on a regular grid, not from the cells.",
                None,
            ),
            (
                self.picture_view.status(),
                "The picture gets smoother with each sample. It starts again when you move the view.",
                None,
            ),
        ];
        let mut top = view.min + egui::vec2(8.0, 8.0);
        for (note, hint, retry) in notes {
            let Some((message, is_error)) = note else {
                continue;
            };
            let color = if is_error { palette.fault } else { palette.ink };
            let room = egui::Rect::from_min_max(top, view.max - egui::vec2(8.0, 8.0));
            let shown = ui
                .scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                    egui::Frame::new()
                        .fill(palette.panel)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.colored_label(color, message).on_hover_text(hint);
                                if let Some(label) = retry
                                    && ui.button(label).clicked()
                                {
                                    self.actions.rebuild_snapshot = true;
                                }
                            });
                        })
                })
                .inner
                .response;
            top.y = shown.rect.bottom() + 4.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::inside::tests::opened;

    #[test]
    fn a_retained_picture_is_identified_as_soon_as_the_outline_switches_results() {
        let preparing = PictureState::Preparing {
            cells: 1_000_000,
            since: Instant::now(),
        };
        assert_eq!(
            visible_picture_note(Some(&preparing), true),
            Some(("Showing the previous result".into(), false))
        );
        assert_eq!(visible_picture_note(Some(&preparing), false), None);
        assert_eq!(
            visible_picture_note(Some(&PictureState::Stopped), true),
            Some((
                "Showing the previous result. The picture was not updated".into(),
                false
            ))
        );
        assert_eq!(visible_picture_note(None, false), None);
    }

    fn traced(app: &mut DesktopApp, ctx: &egui::Context) -> u32 {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(20) {
            app.trace_view(ctx);
            if let Some(still) = &app.picture_view.still
                && still.samples > 1
            {
                return still.samples;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        0
    }

    #[test]
    fn a_resting_view_is_traced_and_a_moved_camera_starts_again() {
        let ctx = egui::Context::default();
        let mut app = opened("f-mesh.vtu");
        app.viewport_raster.physical_size = [80, 60];
        app.picture_view.is_traced = true;
        assert!(traced(&mut app, &ctx) > 1);
        assert_eq!(app.picture_view.shown().unwrap().size, [80, 60]);
        let first = app
            .picture_view
            .still
            .as_ref()
            .unwrap()
            .cancellation
            .clone();
        app.camera.yaw += 0.5;
        app.trace_view(&ctx);
        assert!(first.is_cancelled());
        assert!(traced(&mut app, &ctx) > 1);
        app.picture_view.is_traced = false;
        app.trace_view(&ctx);
        assert!(app.picture_view.shown().is_none());
        assert_eq!(app.picture_view.status(), None);
    }
}
