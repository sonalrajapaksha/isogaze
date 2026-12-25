use crate::{
    CliError, USAGE, from_journal, from_lock, parse_wall_time, pipeline, require_verified,
    unless_stored,
};
use isogaze_core::{journal::ManifestUpdate, project::PreviewProject, project_lock::ProjectLock};
use isogaze_pipeline::{
    CaseDocument, Continuation, Docker, EngineDigest, PipelineDocument, PreparedCase, Progress,
    SolveGrant,
};
use std::{
    env,
    num::{NonZeroU32, NonZeroU64},
    path::{Path, PathBuf},
    str::FromStr,
};

pub(crate) fn solve(args: &[String]) -> Result<(), CliError> {
    let [case, options @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    let mut output = None;
    let mut project = None;
    let mut mesh = None;
    let mut wall_time = None;
    let mut cores = None;
    let mut memory_bytes = None;
    let mut disk_bytes = None;
    let mut estimate_from = None;
    let mut engine = None;
    let mut continuation = Continuation::default();
    for option in options.chunks(2) {
        match option {
            [flag, path] if flag == "--out" && output.is_none() => output = Some(path),
            [flag, path] if flag == "--project" && project.is_none() => project = Some(path),
            [flag, path] if flag == "--mesh" && mesh.is_none() => mesh = Some(Path::new(path)),
            [flag, digest] if flag == "--engine-sha256" && engine.is_none() => {
                engine = Some(EngineDigest::new(digest.clone()).map_err(CliError::from_case)?);
            }
            [flag, path] if flag == "--checkpoint" && continuation.save.is_none() => {
                continuation.save = Some(Path::new(path));
            }
            [flag, path] if flag == "--resume" && continuation.resume.is_none() => {
                continuation.resume = Some(Path::new(path));
            }
            [flag, path] if flag == "--estimate-from" && estimate_from.is_none() => {
                estimate_from = Some(Path::new(path));
            }
            [flag, value] if flag == "--cores" && cores.is_none() => {
                cores = Some(parse_limit::<NonZeroU32>(flag, value)?);
            }
            [flag, value] if flag == "--memory-bytes" && memory_bytes.is_none() => {
                memory_bytes = Some(parse_limit::<NonZeroU64>(flag, value)?);
            }
            [flag, value] if flag == "--disk-bytes" && disk_bytes.is_none() => {
                disk_bytes = Some(parse_limit::<NonZeroU64>(flag, value)?);
            }
            [flag, seconds] if flag == "--wall-time" && wall_time.is_none() => {
                wall_time = Some(parse_wall_time(seconds)?);
            }
            _ => return Err(CliError::invalid(USAGE)),
        }
    }
    let project = project
        .map(|path| Path::new(path).canonicalize())
        .transpose()
        .map_err(pipeline::runtime)?;
    let lock = project
        .as_deref()
        .map(ProjectLock::try_acquire)
        .transpose()
        .map_err(from_lock)?;
    let update = lock
        .as_ref()
        .map(ManifestUpdate::begin)
        .transpose()
        .map_err(from_journal)?;
    let load_project = || {
        project
            .as_deref()
            .map(PreviewProject::load_safe)
            .transpose()
            .map_err(CliError::from_project)
    };
    let configured = load_project()?
        .map(|loaded| PipelineDocument::of_project(&loaded.project))
        .transpose()
        .map_err(CliError::from_case)?
        .flatten();
    let defaults = configured
        .as_ref()
        .map_or_else(SolveGrant::default, |entry| entry.solve_resources);
    let limits = SolveGrant {
        cores: cores.unwrap_or(defaults.cores),
        memory_bytes: memory_bytes.unwrap_or(defaults.memory_bytes),
        disk_bytes: disk_bytes.unwrap_or(defaults.disk_bytes),
    }
    .limits(
        wall_time
            .or(configured.as_ref().map(|entry| entry.wall_time_s))
            .unwrap_or_default(),
    );
    let engine = engine.or_else(|| configured.and_then(|entry| entry.engine_sha256));
    if engine.is_some() && continuation.active() {
        return Err(CliError::invalid(
            "checkpoint and resume require a Docker solver route",
        ));
    }
    let staging_root = match continuation.save {
        Some(path) => path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .canonicalize()
            .map_err(pipeline::runtime)?,
        None => env::temp_dir(),
    };
    limits
        .validate_host(&staging_root)
        .map_err(CliError::from_case)?;
    let budgets = isogaze_core::admission::ProductBudgets::detect_live(&staging_root)
        .map_err(CliError::from_admission)?;
    let _lease = budgets
        .reserve(
            limits.resources(1 + u64::from(continuation.save.is_some())),
            "solver and Docker client",
        )
        .map_err(CliError::from_admission)?;
    let token = isogaze_core::graph::CancellationToken::default();
    let prepared = CaseDocument::read(Path::new(case))
        .and_then(|document| PreparedCase::new(document, mesh, &token))
        .map_err(CliError::from_case)?;
    let stage = prepared.stage().map_err(CliError::from_case)?;
    let admitted = prepared.admit().map_err(CliError::from_case)?;
    show_progress(isogaze_pipeline::solve_estimate(
        admitted.case(),
        limits,
        estimate_from.filter(|_| !continuation.active()),
        engine.as_ref(),
    ));
    let run = || {
        if let Some(engine) = &engine {
            return Docker::solve_from_store(
                engine,
                &stage,
                &admitted,
                &staging_root,
                limits,
                &token,
                |_| {},
            );
        }
        Docker::local()?.solve_continuing(
            &stage,
            &admitted,
            &staging_root,
            limits,
            &token,
            continuation,
            |_| {},
        )
    };
    let solution = if continuation.active() {
        crate::solve_interrupt::with_interrupt(&token, run)
    } else {
        run()
    };
    let result = solution
        .and_then(|solution| solution.verify(&admitted))
        .map_err(CliError::from_case)?;
    let destination = output.map(PathBuf::from);
    if let Some(path) = &destination {
        result.publish(path, &token).map_err(CliError::from_case)?;
    }
    let unsynced = match load_project()? {
        Some(loaded) => unless_stored(
            result
                .verification_report
                .store_solver_project(loaded.project, &loaded.project_path),
        )?,
        None => None,
    };
    let journaled = update.map(ManifestUpdate::commit).transpose();
    println!("{}", serde_json::json!(result.summary(destination)));
    unsynced.map_or(Ok(()), Err)?;
    journaled.map_err(from_journal)?;
    require_verified(&result.verification_report)
}

pub(super) fn parse_limit<T: FromStr>(flag: &str, value: &str) -> Result<T, CliError> {
    value
        .parse()
        .map_err(|_| CliError::invalid(format!("{flag} needs a positive whole number")))
}

pub(crate) fn show_progress(progress: Progress) {
    if let Progress::Estimate {
        expected_memory_bytes,
        expected_wall_ms,
        reason,
    } = progress
    {
        eprintln!(
            "{}",
            serde_json::json!({
                "event": "solve_estimate",
                "expected_memory_bytes": expected_memory_bytes,
                "expected_wall_ms": expected_wall_ms,
                "reason": reason,
            })
        );
    }
}
