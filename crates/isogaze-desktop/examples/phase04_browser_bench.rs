//! Headless egui frame and asynchronous selection probe.
use eframe::egui;
use isogaze_desktop::multiblock_browser::MultiblockBrowser;
use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
fn frame(ctx: &egui::Context, browser: &mut MultiblockBrowser) {
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        egui::CentralPanel::default().show(ui, |ui| browser.ui(ui));
    });
    out.textures_delta.clear();
}
fn wait(browser: &mut MultiblockBrowser) -> Result<(), &'static str> {
    let deadline = Instant::now() + Duration::from_secs(30);
    while browser.is_busy() {
        browser.poll();
        if Instant::now() >= deadline {
            return Err("timeout");
        }
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let count: usize = args[2].parse()?;
    let trials: usize = args[3].parse()?;
    let mut browser = MultiblockBrowser::default();
    browser.open_path(PathBuf::from(&args[1]));
    wait(&mut browser)?;
    if browser.leaf_count() != count {
        return Err("wrong catalog".into());
    }
    let ctx = egui::Context::default();
    frame(&ctx, &mut browser);
    let last = count - 1;
    for trial in 0..trials {
        let start = Instant::now();
        browser.select(vec![last / 1000, last % 1000]);
        frame(&ctx, &mut browser);
        let feedback = start.elapsed().as_micros();
        wait(&mut browser)?;
        let complete = start.elapsed().as_micros();
        let snapshot = browser.snapshot().ok_or("selection did not publish")?;
        if snapshot.revision != (trial + 1) as u64 || snapshot.output.points.len() != 8 {
            return Err("wrong selected leaf".into());
        }
        println!(
            "{count},{trial},{feedback},{complete},{}",
            snapshot.output.points.len()
        );
    }
    Ok(())
}
