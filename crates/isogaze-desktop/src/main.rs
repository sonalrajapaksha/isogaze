use std::env;
use std::path::PathBuf;

use isogaze_desktop::{CoreWorkflowHooks, DesktopConfig, run_desktop, workspace::DockPane};

fn parse_initial_source(args: &[String]) -> Option<PathBuf> {
    if let Some(pair) = args.windows(2).find(|w| w[0] == "--open") {
        return Some(PathBuf::from(&pair[1]));
    }
    let mut skip_next = false;
    for arg in args.iter().skip(1) {
        if skip_next {
            skip_next = false;
            continue;
        }
        if matches!(
            arg.as_str(),
            "--open" | "--compare-a" | "--compare-b" | "--panel" | "--size" | "--theme"
        ) {
            skip_next = true;
            continue;
        }
        if !arg.starts_with("--") {
            return Some(PathBuf::from(arg));
        }
    }
    None
}

fn main() -> eframe::Result {
    let args: Vec<String> = env::args().collect();
    let smoke_mode = args.iter().any(|a| a == "--smoke");
    let audit_events = args.iter().any(|a| a == "--audit-events");
    let initial_source = parse_initial_source(&args);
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
                "requirements" => Some(DockPane::Requirements),
                "capabilities" => Some(DockPane::Capabilities),
                "pipeline" => Some(DockPane::Pipeline),
                "catalog" => Some(DockPane::Catalog),
                "viewport" => Some(DockPane::Viewport),
                "inspector" => Some(DockPane::Inspector),
                _ => None,
            });

    let viewport_size = args
        .windows(2)
        .find(|w| w[0] == "--size")
        .and_then(|w| {
            let (w_str, h_str) = w[1].split_once('x')?;
            Some([w_str.parse::<f32>().ok()?, h_str.parse::<f32>().ok()?])
        })
        .unwrap_or_else(|| DesktopConfig::default().viewport_size);
    let initial_theme =
        args.windows(2)
            .find(|w| w[0] == "--theme")
            .and_then(|w| match w[1].as_str() {
                "dark" => Some(isogaze_desktop::workspace::ThemePreference::Dark),
                "light" => Some(isogaze_desktop::workspace::ThemePreference::Light),
                "system" => Some(isogaze_desktop::workspace::ThemePreference::System),
                _ => None,
            });

    let config = DesktopConfig {
        initial_source,
        compare_a,
        compare_b,
        focus_pane,
        smoke_mode,
        audit_events,
        viewport_size,
        initial_theme,
        ..DesktopConfig::default()
    };

    run_desktop(config, Box::new(CoreWorkflowHooks::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flag_values_are_not_treated_as_initial_source() {
        let to_vec = |items: &[&str]| items.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            parse_initial_source(&to_vec(&[
                "isogaze-desktop",
                "--theme",
                "dark",
                "--size",
                "1280x800"
            ])),
            None
        );
        assert_eq!(
            parse_initial_source(&to_vec(&[
                "isogaze-desktop",
                "--theme",
                "dark",
                "model.vtu"
            ])),
            Some(PathBuf::from("model.vtu"))
        );
        assert_eq!(
            parse_initial_source(&to_vec(&[
                "isogaze-desktop",
                "--theme",
                "dark",
                "--open",
                "case.json"
            ])),
            Some(PathBuf::from("case.json"))
        );
    }
}
