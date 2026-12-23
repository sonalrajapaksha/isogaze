use std::env;
use std::path::PathBuf;

use isogaze_desktop::{CoreWorkflowHooks, DesktopConfig, run_desktop, workspace::DockPane};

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
    let compare_a = args
        .windows(2)
        .find(|w| w[0] == "--compare-a")
        .map(|w| PathBuf::from(&w[1]));
    let compare_b = args
        .windows(2)
        .find(|w| w[0] == "--compare-b")
        .map(|w| PathBuf::from(&w[1]));
    let focus_pane =
        args.windows(2)
            .find(|w| w[0] == "--panel")
            .and_then(|w| match w[1].as_str() {
                "pipeline-status" => Some(DockPane::PipelineStatus),
                "verification-report" => Some(DockPane::VerificationReport),
                "iteration-comparison" => Some(DockPane::IterationComparison),
                "agent-review" => Some(DockPane::AgentReview),
                "pipeline" => Some(DockPane::Pipeline),
                "catalog" => Some(DockPane::Catalog),
                "viewport" => Some(DockPane::Viewport),
                "inspector" => Some(DockPane::Inspector),
                _ => None,
            });

    let config = DesktopConfig {
        initial_source,
        compare_a,
        compare_b,
        focus_pane,
        smoke_mode,
        audit_events,
        ..DesktopConfig::default()
    };

    run_desktop(config, Box::new(CoreWorkflowHooks::default()))
}
