use super::{
    OperatorError,
    curved::refuse_turned,
    derived::cell_corners,
    dot,
    filter::{FilterOutput, component, keep_going, measure},
    flat_section::{Dimension, cell_dimension, dimension},
    quadrature::{Sample, sample_cell},
};
use crate::{
    Association, Dataset, Field, execution::FilterResult, graph::CancellationToken, shape::element,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Deserialize, Serialize)]
pub struct IntegralSamples {
    dimension: Option<Dimension>,
    terms: Vec<u64>,
}

struct Integral<'a> {
    dimension: Option<Dimension>,
    fields: Vec<&'a Field>,
    totals: Vec<f64>,
}

impl<'a> Integral<'a> {
    fn new(dataset: &'a Dataset) -> Self {
        let dimension = dimension(dataset);
        let mut fields: Vec<_> = dataset.fields.iter().collect();
        fields.sort_unstable_by_key(|field| {
            (field.association == Association::Cell, field.name.as_str())
        });
        let columns = 1 + fields
            .iter()
            .map(|field| Self::columns_of(dimension, field))
            .sum::<usize>();
        Self {
            dimension,
            fields,
            totals: vec![0.0; columns],
        }
    }

    fn columns_of(dimension: Option<Dimension>, field: &Field) -> usize {
        field.components
            + usize::from(dimension == Some(Dimension::Surfaces) && field.components == 3)
    }

    fn visit(
        &self,
        dataset: &Dataset,
        stop: &CancellationToken,
        mut row: impl FnMut(&[f64]) -> Result<(), OperatorError>,
    ) -> Result<(), OperatorError> {
        refuse_turned(dataset, 0..dataset.cells.types.len(), stop)?;
        let mut values = Vec::with_capacity(self.totals.len());
        for (cell, &kind) in dataset.cells.types.iter().enumerate() {
            keep_going(cell, stop)?;
            if Some(cell_dimension(kind)) != self.dimension {
                continue;
            }
            let mut outcome = Ok(());
            sample_cell(dataset, cell, |sample| {
                if outcome.is_ok() {
                    self.row(cell, sample, &mut values);
                    outcome = row(&values);
                }
            });
            outcome?;
        }
        Ok(())
    }

    fn row(&self, cell: usize, sample: Sample<'_>, values: &mut Vec<f64>) {
        values.clear();
        values.push(sample.size);
        for field in &self.fields {
            let value = |part: usize| match field.association {
                Association::Cell => component(field, cell, part),
                Association::Point => sample
                    .nodes
                    .iter()
                    .map(|&(id, weight)| weight * component(field, id as usize, part))
                    .sum(),
            };
            values.extend((0..field.components).map(|part| sample.size * value(part)));
            if Self::columns_of(self.dimension, field) > field.components {
                values.push(dot(std::array::from_fn(value), sample.area_vector));
            }
        }
    }

    fn finish(self, dataset: &Dataset) -> FilterOutput {
        let size_name = match self.dimension {
            None => "size",
            Some(Dimension::Points) => return Err(OperatorError::OnlyPoints),
            Some(Dimension::Lines) => "length",
            Some(Dimension::Surfaces) => "area",
            Some(Dimension::Solids) => "volume",
        };
        let size = self.totals[0];
        let mut measures = vec![measure(size_name, [size])];
        let turned = if self.dimension == Some(Dimension::Surfaces) {
            opposite_neighbours(dataset)
        } else {
            0
        };
        if turned > 0 {
            measures.push(measure("edges where the faces turn over", [turned as f64]));
        }

        let mut next = 1;
        let mut offsets = std::collections::HashMap::new();
        for field in self.fields {
            offsets.insert(
                (field.association == Association::Cell, field.name.as_str()),
                next,
            );
            next += Self::columns_of(self.dimension, field);
        }
        for field in dataset.fields.iter() {
            let start = offsets[&(field.association == Association::Cell, field.name.as_str())];
            let sum = &self.totals[start..start + field.components];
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
            if Self::columns_of(self.dimension, field) > field.components && turned == 0 {
                measures.push(measure(
                    format!("flow of {place} {}", field.name),
                    [self.totals[start + field.components]],
                ));
            }
        }
        Ok((
            FilterResult {
                filter: "integrate",
                measures,
            },
            dataset.clone(),
        ))
    }
}

pub fn integrate(dataset: &Dataset, stop: &CancellationToken) -> FilterOutput {
    let mut integral = Integral::new(dataset);
    let mut totals = vec![0.0; integral.totals.len()];
    integral.visit(dataset, stop, |row| {
        for (total, value) in totals.iter_mut().zip(row) {
            *total += value;
        }
        Ok(())
    })?;
    integral.totals = totals;
    integral.finish(dataset)
}

pub fn collect_integral_samples(
    dataset: &Dataset,
    stop: &CancellationToken,
    term_limit: usize,
) -> Result<IntegralSamples, OperatorError> {
    let integral = Integral::new(dataset);
    let mut terms = Vec::new();
    integral.visit(dataset, stop, |row| {
        if row.len() > term_limit.saturating_sub(terms.len()) {
            return Err(OperatorError::InvalidShape(
                "Partition quadrature exceeds the worker message limit",
            ));
        }
        terms.extend(row.iter().map(|value| value.to_bits()));
        Ok(())
    })?;
    Ok(IntegralSamples {
        dimension: integral.dimension,
        terms,
    })
}

pub fn combine_integral_samples<'a>(
    dataset: &Dataset,
    parts: impl IntoIterator<Item = &'a IntegralSamples>,
) -> FilterOutput {
    let mut integral = Integral::new(dataset);
    let columns = integral.totals.len();
    for part in parts {
        if part.dimension > integral.dimension {
            return Err(OperatorError::InvalidShape(
                "Partition quadrature has an inconsistent cell dimension",
            ));
        }
        if part.dimension != integral.dimension {
            continue;
        }
        if !part.terms.len().is_multiple_of(columns) {
            return Err(OperatorError::InvalidShape(
                "Partition quadrature has incomplete sample rows",
            ));
        }
        for row in part.terms.chunks_exact(columns) {
            for (total, bits) in integral.totals.iter_mut().zip(row) {
                *total += f64::from_bits(*bits);
            }
        }
    }
    integral.finish(dataset)
}

fn opposite_neighbours(dataset: &Dataset) -> usize {
    let mut directed = HashSet::new();
    let mut turned = 0;
    for (cell, &kind) in dataset.cells.types.iter().enumerate() {
        if cell_dimension(kind) != Dimension::Surfaces {
            continue;
        }
        let nodes = cell_corners(&dataset.cells, cell);
        let corners = &nodes[..element(kind).map_or(nodes.len(), |element| element.corners)];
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
