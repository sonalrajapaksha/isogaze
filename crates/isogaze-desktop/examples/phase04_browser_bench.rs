//! Headless egui indexed multiblock browser frame, page expansion, search, selection, and cancel probe.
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
    let manifest = PathBuf::from(&args[1]);
    let count: usize = args[2].parse()?;
    let trials: usize = args[3].parse()?;
    let mut browser = MultiblockBrowser::default();
    for phase in ["first_open", "reopen", "reopen"] {
        let start = Instant::now();
        browser.open_path(manifest.clone());
        let call_us = start.elapsed().as_micros();
        wait(&mut browser)?;
        let complete_us = start.elapsed().as_micros();
        if browser.leaf_count() != count {
            return Err("wrong catalog".into());
        }
        let used = u8::from(browser.last_open_used_index());
        println!("{phase},{count},0,{call_us},{complete_us},{used},0,0");
    }
    let ctx = egui::Context::default();
    frame(&ctx, &mut browser);
    let last = count - 1;
    let last_group = last / 1000;
    let last_leaf = last % 1000;
    let search_str = format!("{last_group}/{last_leaf}");

    for trial in 0..trials {
        // 1. Page expansion latency: expand parent group + render first frame.
        browser.collapse_block(&[last_group]);
        let start = Instant::now();
        browser.expand_block(vec![last_group]);
        frame(&ctx, &mut browser);
        let expand_us = start.elapsed().as_micros();
        let visible_after_expand = browser.visible_row_count();

        // 2. Indexed search feedback latency: filter to exact leaf + render first frame.
        let start = Instant::now();
        browser.set_search_query(search_str.clone());
        frame(&ctx, &mut browser);
        let search_us = start.elapsed().as_micros();
        if browser.visible_row_count() != 1 {
            return Err("indexed search did not isolate target leaf".into());
        }
        browser.set_search_query(String::new());

        // 3. Selection feedback + asynchronous leaf publish latency.
        let start = Instant::now();
        browser.select(vec![last_group, last_leaf]);
        frame(&ctx, &mut browser);
        let feedback_us = start.elapsed().as_micros();
        wait(&mut browser)?;
        let complete_us = start.elapsed().as_micros();
        let snapshot = browser.snapshot().ok_or("selection did not publish")?;
        if snapshot.revision != (trial + 1) as u64 || snapshot.output.points.len() != 8 {
            return Err("wrong selected leaf".into());
        }
        println!(
            "select,{count},{trial},{expand_us},{search_us},{feedback_us},{complete_us},{visible_after_expand}"
        );
    }

    // 4. B09 UI cancel acknowledgement latency + prior snapshot preservation at 160k.
    if count >= 160_000 {
        let prior_rev = browser.snapshot().ok_or("missing prior snapshot")?.revision;
        for trial in 0..trials {
            browser.open_path(manifest.clone());
            thread::sleep(Duration::from_millis(1));
            let start = Instant::now();
            browser.cancel();
            frame(&ctx, &mut browser);
            let ack_us = start.elapsed().as_micros();
            wait(&mut browser)?;
            let stop_us = start.elapsed().as_micros();
            let after_rev = browser.snapshot().ok_or("prior snapshot lost")?.revision;
            if after_rev != prior_rev {
                return Err("cancel altered prior snapshot".into());
            }
            println!("cancel,{count},{trial},0,0,{ack_us},{stop_us},{after_rev}");
        }
    }

    Ok(())
}
