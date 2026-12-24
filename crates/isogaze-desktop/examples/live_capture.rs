use std::{
    env,
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use eframe::egui::{self, ColorImage, Event, Key, Modifiers, ViewportBuilder, ViewportCommand};
use isogaze_desktop::{
    CoreWorkflowHooks, DesktopApp, DesktopConfig,
    workspace::{DockPane, ThemePreference},
};

struct Capture {
    app: DesktopApp,
    output: PathBuf,
    steps: Vec<(usize, Event)>,
    frame: usize,
    warmup: usize,
    last_capture_frame: usize,
    measurements: Vec<f64>,
    completion: Option<mpsc::Receiver<io::Result<()>>>,
    moving: bool,
    guarded_capture: bool,
    check_painted_window: bool,
}

impl eframe::App for Capture {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        ctx.input_mut(|input| {
            if self.moving
                && self.frame > self.warmup
                && self.frame < self.last_capture_frame.saturating_sub(12)
            {
                input.events.push(key(
                    if self.frame.is_multiple_of(2) {
                        Key::ArrowLeft
                    } else {
                        Key::ArrowRight
                    },
                    Modifiers::NONE,
                ));
            }
            for (_, event) in self.steps.iter().filter(|(frame, _)| *frame == self.frame) {
                if let Event::Key { modifiers, .. } = event {
                    input.modifiers = *modifiers;
                }
                input.events.push(event.clone());
            }
        });
        let started = Instant::now();
        self.app.ui(ui, frame);
        if self.frame > self.warmup && self.frame <= self.last_capture_frame {
            self.measurements
                .push(started.elapsed().as_secs_f64() * 1000.0);
        }
        if self.frame == self.last_capture_frame {
            self.measurements.sort_by(f64::total_cmp);
            let n = self.measurements.len();
            println!(
                "frame_ms p50={:.4} p95={:.4} n={n}",
                self.measurements[n / 2],
                self.measurements[n * 95 / 100]
            );
            let (view, raster) = self.app.viewport_dimensions();
            println!(
                "viewport_px={}x{} raster_px={}x{}",
                view[0], view[1], raster[0], raster[1]
            );
            let (tx, rx) = mpsc::channel();
            let path = self.output.clone();
            let check_painted = self.check_painted_window;
            ctx.request_screenshot(move |image| {
                let result = write_ppm(&path, &image).and_then(|()| {
                    if check_painted {
                        let uncovered = image
                            .pixels()
                            .iter()
                            .filter(|pixel| pixel.r() <= 12 && pixel.g() <= 12 && pixel.b() <= 12)
                            .count();
                        if uncovered != 0 {
                            return Err(io::Error::other(format!(
                                "{uncovered} pixels use the unpainted workbench background"
                            )));
                        }
                    }
                    Ok(())
                });
                let _ = tx.send(result);
            });
            self.completion = Some(rx);
        }
        if let Some(result) = self.completion.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if let Err(error) = result {
                eprintln!("capture error: {error}");
                std::process::exit(1);
            }
            if self.guarded_capture {
                std::process::exit(0);
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.frame > self.last_capture_frame + 120 {
            eprintln!("capture timed out");
            std::process::exit(1);
        }
        ctx.request_repaint_after(Duration::from_millis(4));
    }
}

fn write_ppm(path: &Path, image: &ColorImage) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    writeln!(file, "P6\n{} {}\n255", image.width(), image.height())?;
    let pixels: Vec<_> = image
        .pixels()
        .iter()
        .flat_map(|pixel| [pixel.r(), pixel.g(), pixel.b()])
        .collect();
    file.write_all(&pixels)?;
    file.flush()
}

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn main() -> eframe::Result {
    let args: Vec<_> = env::args().skip(1).collect();
    let get = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
    };
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    if let Some(project) = get("--hold-fixture-lock") {
        let _lock = isogaze_core::project_lock::ProjectLock::try_acquire(Path::new(project))
            .expect("lock the capture fixture");
        println!("fixture lock acquired");
        std::thread::sleep(Duration::from_secs(45));
        return Ok(());
    }
    if let Some(project) = get("--prepare-review-fixture") {
        use isogaze_pipeline::{
            ChangeRequest, DesignDocument, ParameterValue, ProposalDraft, ProposalStore, Submitter,
        };
        let store = ProposalStore::new(Path::new(project)).expect("open review fixture store");
        if !store
            .list()
            .expect("read review fixture proposals")
            .proposals
            .is_empty()
        {
            return Ok(());
        }
        store.submit(ProposalDraft {
            changes: vec![ChangeRequest {
                document: DesignDocument::Mesh,
                parameter: "/maximum_size_m".into(),
                old: ParameterValue::Number(serde_json::Number::from_f64(0.02).unwrap()),
                new: ParameterValue::Number(serde_json::Number::from_f64(0.015).unwrap()),
            }],
            rationale: "Refine the mesh near the fixed end to check convergence of the displacement and the reaction load.".into(),
        }, Submitter::new("Isogaze fixture", 1)).expect("submit review fixture");
        return Ok(());
    }
    let output = get("--output").expect("--output FILE");
    let size = if let Some(w) = get("--width") {
        let width: f32 = w.parse().expect("--width PIXELS");
        let height: f32 = get("--height")
            .map(|h| h.parse().expect("--height PIXELS"))
            .unwrap_or(800.0);
        [width, height]
    } else if flag("--compact") {
        [720.0, 640.0]
    } else {
        [1280.0, 800.0]
    };
    let screen = get("--screen").unwrap_or("workspace");
    let (pane, action) = match screen {
        "catalog" => (DockPane::Catalog, None),
        "pipeline" => (DockPane::Pipeline, None),
        "inspector" => (DockPane::Inspector, None),
        "plot" => (DockPane::Plot, None),
        "analysis" => (DockPane::Analysis, None),
        "pipeline-status" => (DockPane::PipelineStatus, None),
        "verification-report" => (DockPane::VerificationReport, None),
        "iteration-comparison" => (DockPane::IterationComparison, None),
        "agent-review" => (DockPane::AgentReview, None),
        "tasks" => (DockPane::Viewport, Some((Key::J, Modifiers::NONE))),
        "commands" => (DockPane::Viewport, Some((Key::K, Modifiers::COMMAND))),
        "open" => (DockPane::Viewport, Some((Key::O, Modifiers::COMMAND))),
        "workspace" | "unsaved-changes" => (DockPane::Viewport, None),
        other => panic!("unknown screen {other}"),
    };
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: ViewportBuilder::default()
            .with_decorations(false)
            .with_inner_size(size),
        ..Default::default()
    };
    let config = DesktopConfig {
        viewport_size: size,
        initial_source: get("--open").map(PathBuf::from),
        compare_a: get("--compare-a").map(PathBuf::from),
        compare_b: get("--compare-b").map(PathBuf::from),
        focus_pane: Some(pane),
        ..Default::default()
    };
    let mut steps = Vec::new();
    if flag("--toggle-theme") {
        steps.push((37, key(Key::T, Modifiers::NONE)));
    }
    if flag("--pick") {
        steps.push((32, key(Key::P, Modifiers::NONE)));
    }
    if flag("--workflow") {
        steps.extend([
            (20, key(Key::K, Modifiers::COMMAND)),
            (24, Event::Text("Run Workflow (Exact)".into())),
            (28, key(Key::Enter, Modifiers::NONE)),
        ]);
    }
    if let Some((button, modifiers)) = action {
        steps.push((40, key(button, modifiers)));
    }
    if screen == "commands" {
        steps.push((44, Event::Text("run".into())));
    }
    if screen == "unsaved-changes" {
        steps.extend([
            (45, key(Key::CloseBracket, Modifiers::NONE)),
            (64, key(Key::Escape, Modifiers::NONE)),
        ]);
    }
    let warmup = if matches!(screen, "iteration-comparison" | "unsaved-changes") || flag("--settle")
    {
        140
    } else {
        40
    };
    let output = PathBuf::from(output);
    eframe::run_native(
        "Isogaze Live Proof",
        options,
        Box::new(move |cc| {
            let mut app =
                DesktopApp::with_hooks(cc, config, Box::new(CoreWorkflowHooks::default()));
            app.set_theme_preference(if flag("--dark") {
                ThemePreference::Dark
            } else {
                ThemePreference::Light
            });
            Ok(Box::new(Capture {
                app,
                output,
                steps,
                frame: 0,
                warmup,
                last_capture_frame: warmup + if flag("--measure") { 240 } else { 12 },
                measurements: Vec::new(),
                completion: None,
                moving: flag("--measure-camera"),
                guarded_capture: screen == "unsaved-changes",
                check_painted_window: flag("--check-painted-window"),
            }))
        }),
    )
}
