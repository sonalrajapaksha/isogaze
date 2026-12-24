use eframe::egui;
use isogaze_desktop::multiblock_browser::MultiblockBrowser;
use std::{path::PathBuf, time::Instant};

#[derive(Clone, Copy)]
enum Trial {
    Catalog,
    PublishPrior,
    Arm {
        number: u32,
        prior: u64,
    },
    Read {
        number: u32,
        prior: u64,
    },
    Stop {
        number: u32,
        prior: u64,
        received: Instant,
    },
    Finished,
}

struct Probe {
    browser: MultiblockBrowser,
    trial: Trial,
    total_trials: u32,
    epoch: Instant,
}

impl Probe {
    fn stop(&mut self, ctx: &egui::Context, reason: &str) {
        eprintln!("failed,{reason}");
        self.trial = Trial::Finished;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn begin_read(&mut self, ctx: &egui::Context, number: u32, prior: u64) {
        self.browser.select(vec![0, 0]);
        self.trial = Trial::Arm { number, prior };
        ctx.request_repaint();
    }
}

impl eframe::App for Probe {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let received = ctx
            .input(|input| {
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::PointerButton { pressed: false, .. }))
            })
            .then(Instant::now);
        let was_reading = self.browser.is_busy() && !self.browser.is_cancelling();
        egui::CentralPanel::default().show(ui, |ui| self.browser.ui(ui));
        match self.trial {
            Trial::Catalog if !self.browser.is_busy() => {
                if self.browser.leaf_count() < 2 {
                    self.stop(&ctx, "the probe requires two leaves in the first block");
                    return;
                }
                self.browser.expand_block(vec![0]);
                self.browser.select(vec![0, 1]);
                self.trial = Trial::PublishPrior;
                ctx.request_repaint();
            }
            Trial::PublishPrior if !self.browser.is_busy() => match self.browser.snapshot() {
                Some(prior) if prior.output.points.len() == 8 => {
                    self.begin_read(&ctx, 1, prior.revision)
                }
                _ => self.stop(&ctx, "the prior eight-point reference did not publish"),
            },
            Trial::Arm { number, prior } if self.browser.is_busy() => {
                eprintln!("ready,{number}");
                self.trial = Trial::Read { number, prior };
            }
            Trial::Read { number, prior } if was_reading && self.browser.is_cancelling() => {
                let Some(received) = received else {
                    self.stop(&ctx, "no app pointer-release timestamp was available");
                    return;
                };
                let acknowledged = Instant::now();
                eprintln!(
                    "ack,{number},{},{},{}",
                    received.duration_since(self.epoch).as_micros(),
                    acknowledged.duration_since(self.epoch).as_micros(),
                    acknowledged.duration_since(received).as_micros()
                );
                self.trial = Trial::Stop {
                    number,
                    prior,
                    received,
                };
            }
            Trial::Arm { .. } | Trial::Read { .. } if !self.browser.is_busy() => {
                self.stop(&ctx, "the active read ended before cancellation");
            }
            Trial::Stop {
                number,
                prior,
                received,
            } if !self.browser.is_busy() => {
                let preserved = self
                    .browser
                    .snapshot()
                    .is_some_and(|snapshot| snapshot.revision == prior);
                let cancelled = self
                    .browser
                    .status()
                    .to_ascii_lowercase()
                    .contains("cancelled");
                eprintln!(
                    "stop,{number},{},{cancelled},{preserved}",
                    received.elapsed().as_micros()
                );
                if number == self.total_trials {
                    self.trial = Trial::Finished;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                } else {
                    self.begin_read(&ctx, number + 1, prior);
                }
            }
            _ => {}
        }
    }
}

fn main() -> eframe::Result {
    let mut arguments = std::env::args_os().skip(1);
    let manifest = PathBuf::from(arguments.next().expect("pass a VTM manifest"));
    let total_trials = arguments.next().map_or(10, |count| {
        count.to_string_lossy().parse().expect("pass a trial count")
    });
    assert!(total_trials > 0);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Phase 12 Cancel Acknowledgement",
        options,
        Box::new(move |_| {
            let mut browser = MultiblockBrowser::default();
            browser.open_path(manifest);
            Ok(Box::new(Probe {
                browser,
                trial: Trial::Catalog,
                total_trials,
                epoch: Instant::now(),
            }))
        }),
    )
}
