use super::{
    OperatorError,
    derived::cell_corners,
    dot,
    filter::{FilterOutput, component, keep_going, measure},
    flat_section::{Dimension, cell_dimension, dimension},
    quadrature::sample_cell,
};
use crate::{Association, Dataset, execution::FilterResult, graph::CancellationToken};
use std::collections::HashSet;

pub fn integrate(dataset: &Dataset, stop: &CancellationToken) -> FilterOutput {
    let of = dimension(dataset);
    let (size_name, of) = match of {
        None => ("size", Dimension::Solids),
        Some(Dimension::Points) => return Err(OperatorError::OnlyPoints),
        Some(Dimension::Lines) => ("length", Dimension::Lines),
        Some(Dimension::Surfaces) => ("area", Dimension::Surfaces),
        Some(Dimension::Solids) => ("volume", Dimension::Solids),
    };
    let starts: Vec<usize> = dataset
        .fields
        .iter()
        .scan(0, |next, field| {
            let start = *next;
            *next += field.components;
            Some(start)
        })
        .collect();
    let mut sums = vec![0.0; dataset.fields.iter().map(|field| field.components).sum()];
    let mut flows = vec![0.0; dataset.fields.len()];
    let mut size = 0.0;
    for cell in 0..dataset.cells.types.len() {
        keep_going(cell, stop)?;
        if cell_dimension(dataset.cells.types[cell]) != of {
            continue;
        }
        sample_cell(dataset, cell, |sample| {
            size += sample.size;
            for (index, field) in dataset.fields.iter().enumerate() {
                let value = |part: usize| match field.association {
                    Association::Cell => component(field, cell, part),
                    Association::Point => sample
                        .nodes
                        .iter()
                        .map(|&(id, weight)| weight * component(field, id as usize, part))
                        .sum(),
                };
                for part in 0..field.components {
                    sums[starts[index] + part] += sample.size * value(part);
                }
                if of == Dimension::Surfaces && field.components == 3 {
                    flows[index] += dot(std::array::from_fn(value), sample.area_vector);
                }
            }
        });
    }
    let mut measures = vec![measure(size_name, [size])];
    let turned = if of == Dimension::Surfaces {
        opposite_neighbours(dataset)
    } else {
        0
    };
    if turned > 0 {
        measures.push(measure("edges where the faces turn over", [turned as f64]));
    }
    for (index, field) in dataset.fields.iter().enumerate() {
        let sum = &sums[starts[index]..starts[index] + field.components];
        let place = match field.association {
            Association::Point => "point",
            Association::Cell => "cell",
        };
        measures.push(measure(format!("integral of {place} {}", field.name), sum));
        if size > 0.0 {
            measures.push(measure(
                format!("average of {place} {}", field.name),
                sum.iter().map(|part| part / size).collect::<Vec<_>>(),
            ));
        }
        if of == Dimension::Surfaces && field.components == 3 && turned == 0 {
            measures.push(measure(
                format!("flow of {place} {}", field.name),
                [flows[index]],
            ));
        }
    }
    let result = FilterResult {
        filter: "integrate",
        measures,
    };
    Ok((result, dataset.clone()))
}

fn opposite_neighbours(dataset: &Dataset) -> usize {
    let mut directed = HashSet::new();
    let mut turned = 0;
    for (cell, &kind) in dataset.cells.types.iter().enumerate() {
        if cell_dimension(kind) != Dimension::Surfaces {
            continue;
        }
        let corners = cell_corners(&dataset.cells, cell);
        for (index, &from) in corners.iter().enumerate() {
            let to = corners[(index + 1) % corners.len()];
            if from != to && !directed.insert([from, to]) {
                turned += 1;
            }
        }
    }
    turned
}

pub(super) fn sizes(dataset: &Dataset) -> [f64; 3] {
    let mut sizes = [0.0; 3];
    for (cell, &kind) in dataset.cells.types.iter().enumerate() {
        let slot = match cell_dimension(kind) {
            Dimension::Points => continue,
            Dimension::Lines => 0,
            Dimension::Surfaces => 1,
            Dimension::Solids => 2,
        };
        sample_cell(dataset, cell, |sample| sizes[slot] += sample.size);
    }
    sizes
}
