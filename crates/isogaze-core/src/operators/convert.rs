use super::{
    OperatorError,
    curved::refuse_turned,
    derived::cell_corners,
    filter::{FilterOutput, component, keep_going, measure},
    flat_section::{cell_dimension, dimension},
    neighbours::CellsOfPoints,
    quadrature::sample_cell,
};
use crate::{
    Association, Dataset, Field, NumericBuffer, execution::FilterResult, graph::CancellationToken,
};

pub fn convert(dataset: &Dataset, to: Association, stop: &CancellationToken) -> FilterOutput {
    let taken: Vec<&str> = dataset
        .fields
        .iter()
        .filter(|field| field.association == to)
        .map(|field| field.name.as_str())
        .collect();
    let chosen: Vec<&Field> = dataset
        .fields
        .iter()
        .filter(|field| field.association != to && !taken.contains(&field.name.as_str()))
        .collect();
    let mut fields = dataset.fields.to_vec();
    match to {
        Association::Cell => {
            for field in &chosen {
                fields.push(to_cells(dataset, field, stop)?);
            }
        }
        Association::Point => {
            let of = dimension(dataset);
            let neighbours = CellsOfPoints::new(dataset, |kind| Some(cell_dimension(kind)) == of);
            for field in &chosen {
                fields.push(to_points(dataset, field, &neighbours, stop)?);
            }
        }
    }
    let output = Dataset::new(
        dataset.source_generation,
        dataset.points.to_vec(),
        dataset.cells.clone(),
        fields,
    )?
    .with_pieces_of(dataset.pieces_of.clone());
    let result = FilterResult {
        filter: match to {
            Association::Cell => "point_to_cell",
            Association::Point => "cell_to_point",
        },
        measures: vec![measure("converted fields", [chosen.len() as f64])],
    };
    Ok((result, output))
}

fn to_cells(
    dataset: &Dataset,
    field: &Field,
    stop: &CancellationToken,
) -> Result<Field, OperatorError> {
    let parts = field.components;
    let mut values = Vec::with_capacity(dataset.cells.types.len() * parts);
    let mut sums = vec![0.0; parts];
    refuse_turned(dataset, 0..dataset.cells.types.len(), stop)?;
    for cell in 0..dataset.cells.types.len() {
        keep_going(cell, stop)?;
        sums.fill(0.0);
        let mut size = 0.0;
        sample_cell(dataset, cell, |sample| {
            size += sample.size;
            for &(id, weight) in sample.nodes {
                for (part, sum) in sums.iter_mut().enumerate() {
                    *sum += sample.size * weight * component(field, id as usize, part);
                }
            }
        });
        if size > 0.0 {
            values.extend(sums.iter().map(|sum| sum / size));
        } else {
            let ids = cell_corners(&dataset.cells, cell);
            values.extend((0..parts).map(|part| {
                ids.iter()
                    .map(|&id| component(field, id as usize, part))
                    .sum::<f64>()
                    / ids.len() as f64
            }));
        }
    }
    Ok(converted(field, Association::Cell, values))
}

fn to_points(
    dataset: &Dataset,
    field: &Field,
    neighbours: &CellsOfPoints,
    stop: &CancellationToken,
) -> Result<Field, OperatorError> {
    let mut values = Vec::with_capacity(dataset.points.len() * field.components);
    for point in 0..dataset.points.len() {
        keep_going(point, stop)?;
        let cells = neighbours.of(point as u64);
        values.extend((0..field.components).map(|part| {
            cells
                .iter()
                .map(|&cell| component(field, cell as usize, part))
                .sum::<f64>()
                / cells.len() as f64
        }));
    }
    Ok(converted(field, Association::Point, values))
}

fn converted(field: &Field, association: Association, values: Vec<f64>) -> Field {
    Field {
        association,
        values: NumericBuffer::F64(values.into()),
        ..field.clone()
    }
}
