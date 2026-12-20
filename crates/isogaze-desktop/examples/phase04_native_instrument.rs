//! Native browser probe. Screenshot callback is GPU readback, not display presentation.
use eframe::egui;
use isogaze_desktop::multiblock_browser::MultiblockBrowser;
use std::{path::PathBuf, time::Instant};

struct Probe {
    browser: MultiblockBrowser,
    sequence: u64,
}
impl eframe::App for Probe {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let pointer_released = ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::PointerButton { pressed: false, .. }))
        });
        if pointer_released {
            let start = Instant::now();
            self.sequence += 1;
            let sequence = self.sequence;
            ctx.request_screenshot(move |image| {
                eprintln!(
                    "pointer_release_to_gpu_readback_us,{}, {},{},{}",
                    sequence,
                    start.elapsed().as_micros(),
                    image.resolution()[0],
                    image.resolution()[1]
                );
            });
        }
        egui::CentralPanel::default().show(ui, |ui| self.browser.ui(ui));
    }
}
fn main() -> eframe::Result {
    let path = std::env::args_os().nth(1).map(PathBuf::from);
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: egui::ViewportBuilder::default().with_inner_size([1000.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Phase 04 Native Browser Probe",
        options,
        Box::new(move |_| {
            let mut browser = MultiblockBrowser::default();
            if let Some(path) = path {
                browser.open_path(path);
            }
            Ok(Box::new(Probe {
                browser,
                sequence: 0,
            }))
        }),
    )
}
