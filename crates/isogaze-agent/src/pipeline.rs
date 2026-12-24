use crate::{CaseArgs, ErrorCode, MeshArgs, SolveArgs, ToolError};
use isogaze_core::{
    admission::ProductBudgets,
    graph::CancellationToken,
    resources::{Lease, Resources},
};
use isogaze_pipeline::{
    CaseDocument, DISK_BYTES, Docker, MEMORY_BYTES, MeshJob, MeshProgress, PreparedCase, Progress,
    SolveError, SolveLimits, SolveResult, Solver,
};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

pub(crate) fn mesh(
    args: MeshArgs,
    wall_time: Duration,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
    report: impl FnMut(MeshProgress) + Send,
) -> Result<Value, ToolError> {
    let job = MeshJob::read(&args.path).map_err(ToolError::solve)?;
    if !args.walls.is_empty() && (args.export.is_none() || job.request().solver != Solver::OpenFoam)
    {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            "walls names wall patches of an open_foam mesh and needs export",
        ));
    }
    let _lease = reserve(budget, "mesher and Docker client")?;
    let result = Docker::local()
        .and_then(|docker| {
            docker.mesh_with_progress(
                &job.stage()?,
                &job,
                parent(&args.destination),
                SolveLimits {
                    wall_time,
                    ..SolveLimits::DEFAULT
                },
                token,
                report,
            )
        })
        .map_err(ToolError::solve)?;
    if let Some(export) = &args.export {
        require_active(token)?;
        result
            .export(export, &args.walls)
            .map_err(ToolError::solve)?;
    }
    if let Err(error) = result.publish(&args.destination, token) {
        if let Some(export) = &args.export {
            std::fs::remove_dir_all(export).map_err(ToolError::io)?;
        }
        return Err(ToolError::solve(error));
    }
    let failures = result.quality.failures(result.mesh.element());
    if !failures.is_empty() {
        let failures: Vec<_> = failures.iter().map(ToString::to_string).collect();
        warnings.push(format!(
            "The mesh fails its quality limits and solve_run refuses it: {}",
            failures.join("; ")
        ));
    }
    Ok(json!(result.summary(Some(args.destination), args.export)))
}

pub(crate) fn write_case(
    args: CaseArgs,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    let _lease = reserve(budget, "case mesh and generated input")?;
    let case = prepare(&args.path, args.mesh.as_deref(), token)?;
    require_active(token)?;
    case.write_input(&args.destination)
        .map_err(ToolError::solve)?;
    Ok(json!(case.summary(args.destination)))
}

pub(crate) fn solve(
    args: SolveArgs,
    limits: SolveLimits,
    budget: &ProductBudgets,
    token: &CancellationToken,
    report: impl FnMut(Progress) + Send,
) -> Result<SolveResult, ToolError> {
    limits
        .validate_host(parent(&args.destination))
        .map_err(ToolError::solve)?;
    let _lease = budget
        .reserve(limits.resources(1), "solver and Docker client")
        .map_err(ToolError::admission)?;
    let case = prepare(&args.path, args.mesh.as_deref(), token)?;
    let result = case
        .stage()
        .and_then(|stage| {
            let case = case.admit()?;
            Docker::local()?
                .solve(
                    &stage,
                    &case,
                    parent(&args.destination),
                    limits,
                    token,
                    report,
                )?
                .verify(&case)
        })
        .map_err(ToolError::solve)?;
    result
        .publish(&args.destination, token)
        .map_err(ToolError::solve)?;
    Ok(result)
}

fn prepare(
    case: &Path,
    mesh: Option<&Path>,
    token: &CancellationToken,
) -> Result<PreparedCase, ToolError> {
    CaseDocument::read(case)
        .and_then(|document| PreparedCase::new(document, mesh, token))
        .map_err(ToolError::solve)
}

fn reserve(budget: &ProductBudgets, purpose: &'static str) -> Result<Lease, ToolError> {
    budget
        .reserve(
            Resources {
                memory: MEMORY_BYTES * 2,
                disk: DISK_BYTES,
                shared: 0,
            },
            purpose,
        )
        .map_err(ToolError::admission)
}

fn require_active(token: &CancellationToken) -> Result<(), ToolError> {
    if token.is_cancelled() {
        Err(ToolError::solve(SolveError::Cancelled))
    } else {
        Ok(())
    }
}

fn parent(destination: &Path) -> &Path {
    destination
        .parent()
        .expect("scoped destination has a parent")
}
