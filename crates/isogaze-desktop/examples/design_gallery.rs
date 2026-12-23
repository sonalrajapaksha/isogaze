#[path = "design_preview/mod.rs"]
mod preview;

use eframe::egui::{self, ColorImage, ViewportBuilder, ViewportCommand, vec2};
use isogaze_desktop::design::{FontSet, Metrics, Theme};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

#[derive(Clone, Copy)]
struct Capture {
    screen: preview::Screen,
    theme: Theme,
    size: [f32; 2],
}

struct Gallery {
    theme: Theme,
    screen: preview::Screen,
    capture_dir: Option<PathBuf>,
    captures: Vec<Capture>,
    cursor: usize,
    settle: u8,
    pending: bool,
    done: mpsc::Receiver<io::Result<()>>,
    signal: mpsc::Sender<io::Result<()>>,
}

impl eframe::App for Gallery {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let capture = self.captures.get(self.cursor).copied();
        if let Some(capture) = capture {
            self.theme = capture.theme;
            self.screen = capture.screen;
            let size = vec2(capture.size[0], capture.size[1]);
            if self.settle == 0 {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
            }
            self.settle = self.settle.saturating_add(1);
            let actual = ctx.content_rect().size() * ctx.zoom_factor();
            let native_fit = (actual - size).abs().max_elem() <= 2.0;
            if !self.pending && self.settle >= 8 && !native_fit {
                eprintln!("Requested {size:?}, native content is {actual:?}");
                std::process::exit(1);
            }
            if !self.pending && self.settle >= 3 && native_fit {
                self.pending = true;
                let directory = self.capture_dir.as_ref().unwrap();
                let theme_name = if self.theme == Theme::Dark {
                    "dark"
                } else {
                    "light"
                };
                let size_name = if capture.size == Metrics::COMPACT_SIZE {
                    "compact"
                } else {
                    "default"
                };
                let file = directory.join(format!(
                    "{}-{theme_name}-{size_name}.ppm",
                    self.screen.slug()
                ));
                let sender = self.signal.clone();
                ctx.request_screenshot(move |image| {
                    let _ = sender.send(write_ppm(&file, &image));
                });
            }
            if let Ok(result) = self.done.try_recv() {
                if let Err(error) = result {
                    eprintln!("{error}");
                    std::process::exit(1);
                }
                self.cursor += 1;
                self.settle = 0;
                self.pending = false;
            }
            ctx.request_repaint_after(Duration::from_millis(100));
        } else if self.capture_dir.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        self.theme.install(&ctx, &FontSet::default());
        ui.set_style(self.theme.style(&FontSet::default()));
        if self.capture_dir.is_none() {
            egui::Panel::top("gallery_controls")
                .frame(
                    egui::Frame::new()
                        .fill(self.theme.palette().chassis)
                        .inner_margin(egui::Margin::symmetric(12, 6)),
                )
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        egui::ComboBox::from_id_salt("gallery_screen")
                            .selected_text(self.screen.title())
                            .show_ui(ui, |ui| {
                                for screen in preview::Screen::ALL
                                    .into_iter()
                                    .chain([preview::Screen::Grid])
                                {
                                    ui.selectable_value(&mut self.screen, screen, screen.title());
                                }
                            });
                        ui.selectable_value(&mut self.theme, Theme::Light, "Light");
                        ui.selectable_value(&mut self.theme, Theme::Dark, "Dark");
                    });
                });
        }
        if self.capture_dir.is_none()
            && let Some(screen) = ctx.data_mut(|data| {
                data.remove_temp::<Option<preview::Screen>>(egui::Id::unique("screen_request"))
                    .flatten()
            })
        {
            self.screen = screen;
        }
        preview::draw(ui, self.screen, self.theme);
    }
}

fn write_ppm(path: &Path, image: &ColorImage) -> io::Result<()> {
    let mut file = io::BufWriter::new(fs::File::create(path)?);
    writeln!(file, "P6\n{} {}\n255", image.width(), image.height())?;
    let pixels: Vec<_> = image
        .pixels()
        .iter()
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    file.write_all(&pixels)?;
    file.flush()
}

fn main() -> eframe::Result {
    let capture_dir = std::env::args_os().nth(1).map(PathBuf::from);
    let mut captures = Vec::new();
    if let Some(dir) = &capture_dir {
        fs::create_dir_all(dir).map_err(|error| eframe::Error::AppCreation(Box::new(error)))?;
        if std::env::args_os()
            .nth(2)
            .is_some_and(|mode| mode == "--studies")
        {
            for screen in preview::Screen::STUDIES {
                captures.push(Capture {
                    screen,
                    theme: Theme::Light,
                    size: Metrics::DEFAULT_SIZE,
                });
            }
        } else {
            for theme in [Theme::Light, Theme::Dark] {
                for size in [Metrics::DEFAULT_SIZE, Metrics::COMPACT_SIZE] {
                    for screen in preview::Screen::ALL
                        .into_iter()
                        .chain([preview::Screen::Grid])
                    {
                        if std::env::args_os()
                            .nth(2)
                            .is_some_and(|mode| mode == "--compact-scene")
                            && (size != Metrics::COMPACT_SIZE
                                || !matches!(
                                    screen,
                                    preview::Screen::Viewport
                                        | preview::Screen::Open
                                        | preview::Screen::Commands
                                        | preview::Screen::Tasks
                                ))
                        {
                            continue;
                        }
                        captures.push(Capture {
                            screen,
                            theme,
                            size,
                        });
                    }
                }
            }
        }
    }
    let (signal, done) = mpsc::channel();
    let options = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_decorations(capture_dir.is_none())
            .with_inner_size(Metrics::DEFAULT_SIZE)
            .with_min_inner_size(Metrics::COMPACT_SIZE),
        ..Default::default()
    };
    eframe::run_native(
        "Isogaze design preview",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.enable_accesskit();
            Ok(Box::new(Gallery {
                theme: Theme::Light,
                screen: preview::Screen::Gallery,
                capture_dir,
                captures,
                cursor: 0,
                settle: 0,
                pending: false,
                signal,
                done,
            }))
        }),
    )
}
