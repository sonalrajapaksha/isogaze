use crate::{CliError, EXIT_RUNTIME_IO, EXIT_VERIFICATION_FAILED, USAGE, product_budgets};
use isogaze_core::{graph::CancellationToken, resources::Resources};
use isogaze_pipeline::{B29Clock, B29Limits, B29Options, DISK_BYTES, Docker, MEMORY_BYTES};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const HELP: &str = "usage: isogaze b29 <folder> [options]

options:
  --out <report.json>           write the JSON report to this file
  --wall-time <seconds>         per-file wall-time limit (default: 30)
  --clock <wall|processor>      measure the time limit as elapsed or processor time (default: wall)
  --compare-wall-time <seconds>  retry primary timeouts once under a longer deadline
  --offset <n>                  skip the first n sorted STEP files
  --limit <n>                   run at most n STEP files
  --only <substring>            run only files whose relative path contains substring
  --volume-deviation <fraction> maximum relative volume deviation (default: 0.02)
  --area-deviation <fraction>   maximum relative surface area deviation (default: 0.05)
  --target-rate <fraction>      target pass rate (default: 0.95)";

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    if matches!(args, [flag] if flag == "--help" || flag == "-h") {
        println!("{HELP}");
        return Ok(());
    }
    let [folder, options @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    let mut out: Option<PathBuf> = None;
    let mut run_options = B29Options::default();
    let mut limits = B29Limits::default();

    for option in options.chunks(2) {
        match option {
            [flag, value] if flag == "--out" && out.is_none() => {
                out = Some(PathBuf::from(value));
            }
            [flag, value] if flag == "--wall-time" => {
                limits.wall_time_limit_secs =
                    value.parse().ok().filter(|&secs| secs > 0).ok_or_else(|| {
                        CliError::invalid("--wall-time needs a positive whole number")
                    })?;
            }
            [flag, value] if flag == "--clock" => {
                limits.clock = match value.as_str() {
                    "wall" => B29Clock::Wall,
                    "processor" => B29Clock::Processor,
                    _ => return Err(CliError::invalid("--clock needs wall or processor")),
                };
            }
            [flag, value] if flag == "--compare-wall-time" => {
                run_options.secondary_wall_time_secs = Some(value.parse().map_err(|_| {
                    CliError::invalid("--compare-wall-time needs a positive whole number")
                })?);
            }
            [flag, value] if flag == "--offset" => {
                run_options.offset = value
                    .parse()
                    .map_err(|_| CliError::invalid("--offset needs a non-negative integer"))?;
            }
            [flag, value] if flag == "--limit" => {
                let parsed: usize = value
                    .parse()
                    .map_err(|_| CliError::invalid("--limit needs a positive integer"))?;
                if parsed == 0 {
                    return Err(CliError::invalid("--limit must be at least 1"));
                }
                run_options.limit = Some(parsed);
            }
            [flag, value] if flag == "--only" => {
                run_options.only = Some(value.clone());
            }
            [flag, value] if flag == "--volume-deviation" => {
                limits.max_volume_relative_deviation = parse_fraction("--volume-deviation", value)?;
            }
            [flag, value] if flag == "--area-deviation" => {
                limits.max_area_relative_deviation = parse_fraction("--area-deviation", value)?;
            }
            [flag, value] if flag == "--target-rate" => {
                limits.target_pass_rate = parse_fraction("--target-rate", value)?;
            }
            _ => return Err(CliError::invalid(HELP)),
        }
    }
    run_options.limits = limits;

    let _lease = product_budgets()?
        .reserve(
            Resources {
                memory: MEMORY_BYTES * 2,
                disk: DISK_BYTES * 2,
                shared: 0,
            },
            "b29 geometry corpus check",
        )
        .map_err(CliError::from_admission)?;

    let token = CancellationToken::default();
    let docker = Docker::local().map_err(CliError::from_case)?;
    let report = docker
        .run_b29_folder(
            Path::new(folder),
            &env::temp_dir(),
            &run_options,
            &token,
            |file| {
                let status = if file.passed { "PASS" } else { "FAIL" };
                let detail = file.failure_reason.as_deref().unwrap_or("ok");
                eprintln!("[{status}] {} ({} ms): {detail}", file.path, file.wall_ms);
            },
        )
        .map_err(CliError::from_case)?;

    if let Some(comparison) = &report.comparison {
        eprintln!(
            "B29 primary {} s {:.2}% ({}/{}), secondary {} s {:.2}% ({}/{})",
            comparison.primary_secs,
            100. * comparison.primary_pass_rate,
            report.summary.passed,
            comparison.total,
            comparison.secondary_secs,
            100. * comparison.secondary_pass_rate,
            comparison.secondary_passed,
            comparison.total
        );
    }
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| CliError::invalid(error.to_string()))?;
    if let Some(destination) = &out {
        if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|error| CliError {
                code: EXIT_RUNTIME_IO,
                message: error.to_string(),
            })?;
        }
        fs::write(destination, format!("{json}\n")).map_err(|error| CliError {
            code: EXIT_RUNTIME_IO,
            message: error.to_string(),
        })?;
    }
    println!("{json}");

    if !report.summary.meets_target {
        return Err(CliError {
            code: EXIT_VERIFICATION_FAILED,
            message: format!(
                "B29 pass rate {:.1}% ({}/{}) is below target {:.1}%",
                report.summary.pass_rate * 100.0,
                report.summary.passed,
                report.summary.total,
                report.summary.target_pass_rate * 100.0
            ),
        });
    }
    Ok(())
}

fn parse_fraction(flag: &str, raw: &str) -> Result<f64, CliError> {
    let value: f64 = raw
        .parse()
        .map_err(|_| CliError::invalid(format!("{flag} needs a number between 0 and 1")))?;
    if !value.is_finite() || value <= 0.0 || value > 1.0 {
        return Err(CliError::invalid(format!(
            "{flag} must be greater than 0 and at most 1"
        )));
    }
    Ok(value)
}
