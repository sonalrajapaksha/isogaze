use crate::{CliError, EXIT_RUNTIME_IO, USAGE};
use isogaze_pipeline::CaseDocument;
use serde::Serialize;
use std::{fs::OpenOptions, io::Write, path::Path};

pub(crate) fn convert(document: &Path, options: &[String]) -> Result<(), CliError> {
    let mut output = None;
    let mut mesh_output = None;
    for option in options.chunks(2) {
        match option {
            [flag, path] if flag == "--out" && output.is_none() => output = Some(Path::new(path)),
            [flag, path] if flag == "--mesh-out" && mesh_output.is_none() => {
                mesh_output = Some(Path::new(path));
            }
            _ => return Err(CliError::invalid(USAGE)),
        }
    }
    let output = output.ok_or_else(|| CliError::invalid(USAGE))?;
    let converted = CaseDocument::read(document)
        .and_then(|document| document.to_general())
        .map_err(CliError::from_case)?;
    if converted.mesh.is_some() && mesh_output.is_none() {
        return Err(CliError::invalid(
            "a version 1 case builds its own mesh, so name a file for it with --mesh-out",
        ));
    }
    write_new(output, &converted.case)?;
    if let Some((mesh, path)) = converted.mesh.as_ref().zip(mesh_output) {
        write_new(path, mesh)?;
    }
    println!(
        "{}",
        serde_json::json!({
            "status": "converted",
            "destination": output,
            "mesh": converted.mesh.as_ref().and(mesh_output),
            "capability": converted.case.capability(),
        })
    );
    Ok(())
}

fn write_new(path: &Path, value: &impl Serialize) -> Result<(), CliError> {
    let failed = |error: String| CliError {
        code: EXIT_RUNTIME_IO,
        message: format!("{}: {error}", path.display()),
    };
    let mut text =
        serde_json::to_string_pretty(value).map_err(|error| failed(error.to_string()))?;
    text.push('\n');
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .map_err(|error| failed(error.to_string()))
}
