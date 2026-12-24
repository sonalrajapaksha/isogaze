use super::OperatorError;
use crate::{
    Association, Dataset, Field, NumericBuffer,
    execution::{FilterResult, Measure},
    graph::CancellationToken,
};

const CELLS_BETWEEN_CHECKS: usize = 4096;

pub(super) type FilterOutput = Result<(FilterResult, Dataset), OperatorError>;

pub(super) fn keep_going(cell: usize, stop: &CancellationToken) -> Result<(), OperatorError> {
    if cell.is_multiple_of(CELLS_BETWEEN_CHECKS) && stop.is_cancelled() {
        Err(OperatorError::Cancelled)
    } else {
        Ok(())
    }
}

pub(super) fn measure(name: impl Into<String>, values: impl Into<Vec<f64>>) -> Measure {
    Measure {
        name: name.into(),
        values: values.into(),
    }
}

pub(super) fn find_field<'a>(
    dataset: &'a Dataset,
    association: Association,
    name: &str,
) -> Result<&'a Field, OperatorError> {
    if name.trim().is_empty() {
        return Err(OperatorError::EmptyFieldName);
    }
    dataset
        .field(association, name)
        .ok_or_else(|| OperatorError::MissingField {
            association,
            name: name.to_owned(),
        })
}

pub(super) fn needs_components(field: &Field, allowed: &[usize]) -> Result<(), OperatorError> {
    if allowed.contains(&field.components) {
        return Ok(());
    }
    Err(OperatorError::WrongComponents {
        association: field.association,
        name: field.name.clone(),
        components: field.components,
        needed: allowed
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(" or "),
    })
}

pub(super) fn component(field: &Field, tuple: usize, component: usize) -> f64 {
    field
        .values
        .value_f64(tuple * field.components + component)
        .unwrap_or(f64::NAN)
}

pub(super) fn vector(field: &Field, tuple: usize) -> [f64; 3] {
    std::array::from_fn(|axis| component(field, tuple, axis))
}

pub(super) fn with_field(
    dataset: &Dataset,
    name: &str,
    association: Association,
    components: usize,
    values: Vec<f64>,
) -> Result<Dataset, OperatorError> {
    let mut fields: Vec<Field> = dataset
        .fields
        .iter()
        .filter(|field| field.association != association || field.name != name)
        .cloned()
        .collect();
    fields.push(Field {
        name: name.to_owned(),
        association,
        components,
        values: NumericBuffer::F64(values.into()),
    });
    Ok(Dataset::new(
        dataset.source_generation,
        dataset.points.to_vec(),
        dataset.cells.clone(),
        fields,
    )?
    .with_pieces_of(dataset.pieces_of.clone()))
}
