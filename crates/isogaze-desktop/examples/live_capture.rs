use std::{
    env,
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use eframe::egui::{self, ColorImage, Event, Key, Modifiers, ViewportBuilder, ViewportCommand};
use isogaze_desktop::{CoreWorkflowHooks, DesktopApp, DesktopConfig, workspace::DockPane};

struct Capture {
    app: DesktopApp,
    output: PathBuf,
    keys: Vec<(Key, Modifiers)>,
    frame: usize,
    warmup: usize,
    last_capture_frame: usize,
    measurements: Vec<f64>,
    completion: Option<mpsc::Receiver<io::Result<()>>>,
}

impl eframe::App for Capture {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.frame += 1;
        if self.frame == self.warmup {
            ctx.input_mut(|input| {
                for (key, modifiers) in &self.keys {
                    input.modifiers = *modifiers;
                    input.events.push(Event::Key {
                        key: *key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: *modifiers,
                    });
                }
            });
        }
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
            let (tx, rx) = mpsc::channel();
            let path = self.output.clone();
            ctx.request_screenshot(move |image| {
                let _ = tx.send(write_ppm(&path, &image));
            });
            self.completion = Some(rx);
        }
        if let Some(result) = self.completion.as_ref().and_then(|rx| rx.try_recv().ok()) {
            if let Err(error) = result {
                eprintln!("capture error: {error}");
                std::process::exit(1);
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

fn main() -> eframe::Result {
    let args: Vec<_> = env::args().skip(1).collect();
    let get = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
    };
    let flag = |name: &str| args.iter().any(|arg| arg == name);
    let output = get("--output").expect("--output FILE");
    let size = if flag("--compact") {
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
        "workspace" => (DockPane::Viewport, None),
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
    let mut keys = Vec::new();
    if flag("--toggle-theme") {
        keys.push((Key::T, Modifiers::NONE));
    }
    keys.extend(action);
    let output = PathBuf::from(output);
    eframe::run_native(
        "Isogaze Live Proof",
        options,
        Box::new(move |cc| {
            Ok(Box::new(Capture {
                app: DesktopApp::with_hooks(cc, config, Box::new(CoreWorkflowHooks::default())),
                output,
                keys,
                frame: 0,
                warmup: 40,
                last_capture_frame: if flag("--measure") { 280 } else { 52 },
                measurements: Vec::new(),
                completion: None,
            }))
        }),
    )
}
