use super::SolidModel;
use crate::{
    SolveError,
    calculix::{read_field, result_cells},
    geometry::Vector,
};
use isogaze_core::{Association, Dataset, Field, NumericBuffer};
use std::{fs, path::Path};

pub(crate) fn frd(work: &Path) -> Result<String, SolveError> {
    Ok(fs::read_to_string(work.join("beam.frd"))?)
}

pub(crate) fn finished(log: &str) -> bool {
    log.contains("Job finished") && !log.contains("*ERROR")
}

pub(crate) fn require_finished(log: &str, what: &str) -> Result<(), SolveError> {
    if finished(log) {
        return Ok(());
    }
    let cause = log
        .lines()
        .find(|line| line.contains("*ERROR"))
        .map(|line| format!(": {}", line.trim()))
        .unwrap_or_default();
    Err(SolveError::Failed(format!(
        "CalculiX did not finish the {what}{cause}"
    )))
}

pub(crate) fn foreign_evidence() -> SolveError {
    SolveError::InvalidCase("the stored evidence belongs to another kind of analysis".into())
}

pub(crate) fn vectors(frd: &str, label: &str, points: usize) -> Result<Vec<Vector>, SolveError> {
    Ok(read_field(frd, label, 3, points)?
        .chunks_exact(3)
        .map(|row| [row[0], row[1], row[2]])
        .collect())
}

pub(crate) fn tensors(frd: &str, points: usize) -> Result<Vec<[f64; 6]>, SolveError> {
    Ok(read_field(frd, "STRESS", 6, points)?
        .chunks_exact(6)
        .map(|row| std::array::from_fn(|component| row[component]))
        .collect())
}

pub(crate) fn point_field<const N: usize>(name: impl Into<String>, values: &[[f64; N]]) -> Field {
    Field {
        name: name.into(),
        association: Association::Point,
        components: N,
        values: NumericBuffer::F64(values.iter().flatten().copied().collect()),
    }
}

pub(crate) fn dataset(
    model: &SolidModel,
    generation: u64,
    fields: Vec<Field>,
) -> Result<Dataset, SolveError> {
    Dataset::new(
        generation,
        model.mesh.points.clone(),
        result_cells(&model.mesh.elements),
        fields,
    )
    .map_err(|error| SolveError::Failed(error.to_string()))
}

pub(crate) fn von_mises([xx, yy, zz, xy, yz, zx]: [f64; 6]) -> f64 {
    (0.5 * ((xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2))
        + 3. * (xy * xy + yz * yz + zx * zx))
        .sqrt()
}

pub(crate) fn signed_von_mises(stress: [f64; 6]) -> f64 {
    let vm = von_mises(stress);
    let trace = stress[0] + stress[1] + stress[2];
    if trace > 1e-12 * vm {
        vm
    } else if trace < -1e-12 * vm {
        -vm
    } else {
        0.0
    }
}
