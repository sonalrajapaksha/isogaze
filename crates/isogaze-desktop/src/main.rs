use std::env;
use std::path::PathBuf;

use isogaze_desktop::{CoreWorkflowHooks, DesktopConfig, run_desktop};

fn main() -> eframe::Result {
    let args: Vec<String> = env::args().collect();
    let smoke_mode = args.iter().any(|a| a == "--smoke");
    let audit_events = args.iter().any(|a| a == "--audit-events");
    let initial_source = args
        .windows(2)
        .find(|w| w[0] == "--open")
        .map(|w| PathBuf::from(&w[1]))
        .or_else(|| {
            args.iter()
                .skip(1)
                .find(|a| !a.starts_with("--"))
                .map(PathBuf::from)
        });

    let config = DesktopConfig {
        initial_source,
        smoke_mode,
        audit_events,
        ..DesktopConfig::default()
    };

    run_desktop(config, Box::new(CoreWorkflowHooks::default()))
}
