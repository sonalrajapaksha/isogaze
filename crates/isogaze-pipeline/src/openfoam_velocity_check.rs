use crate::{Progress, Solution, SolveError};
use isogaze_verify::{
    ReportCheck,
    analysis::flow::{VelocityChange, convergence_with_velocity},
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn function(iterations: u32) -> String {
    if iterations < 2 {
        return String::new();
    }
    format!(
        "convergenceVelocity {{ type writeObjects; libs (utilityFunctionObjects); objects (U); writeOption anyWrite; timeStart {}; writeControl timeStep; writeInterval 1; }}",
        iterations - 1
    )
}

pub(crate) fn sample(
    work: &Path,
    iterations: u32,
    cells: usize,
) -> Result<Option<VelocityChange>, SolveError> {
    if iterations < 2 {
        return Ok(None);
    }
    let previous = work.join((iterations - 1).to_string()).join("U");
    let final_field = work.join(iterations.to_string()).join("U");
    let final_field = if final_field.is_file() {
        final_field
    } else {
        work.join("cell_fields/U")
    };
    let (Some(previous), Some(final_field)) =
        (velocity(previous, cells)?, velocity(final_field, cells)?)
    else {
        return Ok(None);
    };
    let mut peak_m_s = [0_f64; 3];
    let mut change_m_s = [0_f64; 3];
    for (index, (new, old)) in final_field.into_iter().zip(previous).enumerate() {
        let axis = index % 3;
        peak_m_s[axis] = peak_m_s[axis].max(new.abs());
        change_m_s[axis] = change_m_s[axis].max((new - old).abs());
    }
    Ok(Some(VelocityChange {
        peak_m_s,
        change_m_s,
    }))
}

fn velocity(path: PathBuf, cells: usize) -> Result<Option<Vec<f64>>, SolveError> {
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let invalid = || SolveError::Failed(format!("invalid velocity snapshot {}", path.display()));
    let (_, field) = text.split_once("internalField").ok_or_else(invalid)?;
    let (values, _) = field.trim_start().split_once(';').ok_or_else(invalid)?;
    let (_, tuple) = values.split_once('(').ok_or_else(invalid)?;
    let data = tuple
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
        .filter(|value| !value.is_empty())
        .map(str::parse::<f64>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| invalid())?;
    if data.iter().any(|value| !value.is_finite()) {
        return Err(invalid());
    }
    if values.starts_with("uniform") && data.len() == 3 {
        return Ok(Some(data.repeat(cells)));
    }
    if values.starts_with("nonuniform") && data.len() == cells * 3 {
        return Ok(Some(data));
    }
    Err(invalid())
}

pub(crate) fn check(
    id: &'static str,
    solution: &Solution,
    iterations: u32,
    equations: &[&'static str],
    velocity: Option<VelocityChange>,
    scale_m_s: f64,
) -> Result<ReportCheck, SolveError> {
    let residual = |equation: &str, is_time: fn(u32, u32) -> bool| {
        solution
            .progress
            .iter()
            .rev()
            .find_map(|event| match event {
                Progress::Residual {
                    iteration,
                    equation: name,
                    initial,
                    ..
                } if name == equation && is_time(*iteration, iterations) => Some(*initial),
                _ => None,
            })
    };
    let final_residual =
        |equation| residual(equation, |iteration, final_time| iteration == final_time);
    let earlier_residual =
        |equation| residual(equation, |iteration, final_time| iteration < final_time);
    let completed = solution.progress.iter().any(
        |event| matches!(event, Progress::Iteration { iteration } if *iteration == iterations),
    ) && solution.log.lines().any(|line| line.trim() == "End");
    Ok(convergence_with_velocity(
        id,
        equations
            .iter()
            .map(|&equation| (equation, final_residual(equation))),
        ["Ux", "Uy", "Uz"].map(final_residual),
        ["Ux", "Uy", "Uz"].map(earlier_residual),
        velocity,
        scale_m_s,
        completed,
    )?)
}
