use crate::{
    CliError, USAGE,
    pipeline::{at_terminal, confirm, runtime},
    regions::{Arguments, docker, print, write_new},
};
use isogaze_core::{graph::CancellationToken, project::sha256_bytes};
use isogaze_pipeline::{
    ChangeId, ChangeState, GEOMETRY_GRANT, GeometryDocument, GeometryJob, GeometryLimits,
    GeometryResult, LengthUnit, WallTime,
};
use serde_json::json;
use std::{collections::BTreeMap, env, fs, path::Path};

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let [action, args @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    match action.as_str() {
        "read" => read(&Arguments::parse(args, &["--unit", "--engineer", "--out"])?),
        "faults" => faults(&Arguments::parse(args, &["--unit", "--engineer", "--out"])?),
        "repair" => repair(&Arguments::parse(
            args,
            &[
                "--reviewed",
                "--accept",
                "--engineer",
                "--impossible",
                "--out",
            ],
        )?),
        _ => Err(CliError::invalid(USAGE)),
    }
}

fn read(arguments: &Arguments) -> Result<(), CliError> {
    let result = examine(arguments)?;
    let document = &result.document;
    print(&json!({
        "source": document.source,
        "parts": document.parts,
        "bodies": document.bodies,
        "faces": document.faces.len(),
        "edges": document.edges.len(),
        "tolerances": document.tolerances,
        "findings": document.findings.len(),
        "not_read": document.not_read,
    }));
    Ok(())
}

fn faults(arguments: &Arguments) -> Result<(), CliError> {
    let result = examine(arguments)?;
    print(&json!({
        "source": result.document.source,
        "findings": result.document.findings,
        "changes": result.document.changes,
    }));
    Ok(())
}

fn examine(arguments: &Arguments) -> Result<GeometryResult, CliError> {
    let [step] = arguments.files()?;
    let mut job =
        GeometryJob::read(step, GeometryLimits::default()).map_err(CliError::from_case)?;
    if let Some(name) = arguments.option("--unit") {
        let unit: LengthUnit = serde_json::from_value(json!(name)).map_err(|_| {
            CliError::invalid("--unit is micrometre, millimetre, centimetre, metre, inch or foot")
        })?;
        job = job.with_stated_unit(unit).map_err(CliError::from_case)?;
        let engineer = arguments.required("--engineer")?;
        decide(
            &format!(
                "{} does not name its unit. Read every length in it as {name}, as stated by {engineer:?}.\n",
                step.display()
            ),
            "no unit was stated",
        )?;
    }
    finish(&job, arguments.option("--out"))
}

fn repair(arguments: &Arguments) -> Result<(), CliError> {
    let [step] = arguments.files()?;
    let engineer = arguments.required("--engineer")?;
    let out = arguments.required("--out")?;
    let reviewed = GeometryDocument::read(Path::new(arguments.required("--reviewed")?))
        .map_err(CliError::from_case)?;
    let decisions = arguments
        .required("--accept")?
        .split(',')
        .map(|id| (ChangeId(id.into()), ChangeState::Accepted))
        .collect::<BTreeMap<_, _>>();
    let mut job = GeometryJob::apply(step, &reviewed, &decisions, GeometryLimits::default())
        .map_err(CliError::from_case)?;
    match arguments.option("--impossible") {
        None | Some("skip") => job = job.skipping_impossible_changes(),
        Some("refuse") => {}
        Some(_) => return Err(CliError::invalid("--impossible is skip or refuse")),
    }
    let accepted = reviewed
        .changes
        .iter()
        .filter(|change| decisions.contains_key(&change.id))
        .collect::<Vec<_>>();
    decide(
        &format!(
            "{:#}\nMake these changes to {}, accepted by {engineer:?}.\n",
            json!(accepted),
            step.display()
        ),
        "nothing was changed",
    )?;
    let result = finish(&job, Some(out))?;
    print(&json!({
        "source": result.document.source,
        "changes": result.document.changes,
        "bodies": result.document.bodies,
    }));
    Ok(())
}

fn decide(shown: &str, declined: &str) -> Result<(), CliError> {
    if !at_terminal() {
        return Err(CliError::invalid(
            "this decision needs an engineer at an interactive terminal",
        ));
    }
    if confirm(shown, &sha256_bytes(shown.as_bytes()))? {
        Ok(())
    } else {
        Err(CliError::cancelled(declined))
    }
}

fn finish(job: &GeometryJob, out: Option<&str>) -> Result<GeometryResult, CliError> {
    let folder = out.map(Path::new);
    if let Some(folder) = folder {
        fs::create_dir(folder).map_err(runtime)?;
    }
    let result = docker()?.geometry(
        job,
        &env::temp_dir(),
        GEOMETRY_GRANT.limits(WallTime::DEFAULT),
        &CancellationToken::default(),
    );
    let Some(folder) = folder else {
        return result.map_err(CliError::from_case);
    };
    let result = match result {
        Ok(result) => result,
        Err(error) => {
            fs::remove_dir(folder).map_err(runtime)?;
            return Err(CliError::from_case(error));
        }
    };
    write_new(folder.join("geometry.json"), &result.document)?;
    write_new(folder.join("view.json"), &result.view)?;
    fs::write(folder.join("shape.step"), &result.shape).map_err(runtime)?;
    Ok(result)
}
