use crate::{CliError, EXIT_REFUSED, EXIT_RUNTIME_IO, USAGE, pipeline::runtime};
use isogaze_agent::{ErrorCode, PartReadArgs, ToolError, modelling};
use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{SolveLimits, Submitter, draft::create_project};
use serde_json::{Value, json};
use std::{fs, path::Path};

const TOOLS: [&str; 11] = [
    "part_start",
    "part_edit",
    "part_look",
    "part_read",
    "part_finish",
    "product_read",
    "product_propose",
    "proposal_status",
    "capability_list",
    "job_status",
    "job_cancel",
];

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let token = CancellationToken::default();
    let shown = match args[..] {
        [
            "mesh-check",
            project,
            decision @ ("waive" | "require"),
            "--engineer",
            engineer,
            "--reason",
            reason,
        ] => {
            if !crate::pipeline::at_terminal() {
                return Err(CliError::invalid(
                    "A project mesh decision needs an engineer at an interactive terminal.",
                ));
            }
            let path = found(project)?;
            let shown = format!(
                "Project: {}\nMesh check before proposing a part: {decision}\nEngineer: {engineer:?}\nReason: {reason:?}\nThis stops existing drafts when they next edit or finish.\n",
                path.display()
            );
            if !crate::pipeline::confirm(
                &shown,
                &isogaze_core::project::sha256_bytes(shown.as_bytes()),
            )? {
                return Err(CliError::invalid("The mesh decision was not confirmed."));
            }
            json!(
                isogaze_pipeline::draft::MeshDecision::record(
                    &path,
                    decision == "waive",
                    engineer,
                    reason
                )
                .map_err(CliError::from_case)?
            )
        }
        ["new", project, "--name", name] => {
            create_project(Path::new(project), name, &scope()).map_err(CliError::from_case)?;
            json!({"project": project})
        }
        ["start", project, request] => {
            modelling::start(&found(project)?, read(request)?).map_err(refused)?
        }
        ["edit", project, change] => modelling::edit(
            &found(project)?,
            &read(change)?,
            SolveLimits::DEFAULT,
            &token,
        )
        .map_err(refused)?,
        ["read", project, draft] => {
            let args = PartReadArgs {
                draft: draft.into(),
            };
            modelling::read(&found(project)?, &args).map_err(refused)?
        }
        ["look", project, request, "--out", picture] => {
            let (value, png) =
                modelling::look(&found(project)?, &read(request)?, &token).map_err(refused)?;
            fs::write(picture, png).map_err(runtime)?;
            value
        }
        ["finish", project, request] => {
            let submitter = Submitter::new("command line", 0);
            json!(modelling::finish(&found(project)?, &read(request)?, submitter).map_err(refused)?)
        }
        _ => return Err(CliError::invalid(USAGE)),
    };
    println!("{shown:#}");
    Ok(())
}

fn found(project: &str) -> Result<std::path::PathBuf, CliError> {
    Path::new(project)
        .canonicalize()
        .map_err(|error| CliError::invalid(format!("{project}: {error}")))
}

fn read<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, CliError> {
    serde_json::from_slice(&fs::read(path).map_err(runtime)?)
        .map_err(|error| CliError::invalid(format!("{path}: {error}")))
}

fn refused(error: ToolError) -> CliError {
    CliError {
        code: match error.code {
            ErrorCode::InvalidInput | ErrorCode::BudgetRefused | ErrorCode::SourceChanged => {
                EXIT_REFUSED
            }
            _ => EXIT_RUNTIME_IO,
        },
        message: error.message,
    }
}

fn scope() -> Value {
    json!({
        "readable_roots": ["."],
        "writable_roots": ["."],
        "allowed_tools": TOOLS,
        "budget": {
            "memory_bytes": 4_294_967_296_u64,
            "disk_bytes": 2_147_483_648_u64,
            "wall_time_ms": 600_000,
            "concurrent_processes": 1,
        },
        "approval": {"starts_process_requires_approval": false},
    })
}
