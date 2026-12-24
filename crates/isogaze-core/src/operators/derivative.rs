use super::{
    OperatorError, add,
    cell_probe::shape_functions,
    cross,
    curved::{curved_element, refuse_turned},
    derived::cell_corners,
    dot,
    filter::{
        FilterOutput, component, find_field, keep_going, measure, needs_components, with_field,
    },
    flat_section::{Dimension, cell_dimension, dimension},
    neighbours::CellsOfPoints,
    norm,
    quadrature::cell_centre,
    scale, sub,
};
use crate::{
    Association, Dataset, Field, execution::FilterResult, graph::CancellationToken, shape::Element,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const FLAT: f64 = 1e-12;
const NEAR_THE_TIP: f64 = 1.0 - 1.0 / 1_048_576.0;
const UNSEEN_DIRECTION: f64 = 1e-9;
const EIGEN_SWEEPS: usize = 12;

type Tensor = [[f64; 3]; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, JsonSchema, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivativeKind {
    Gradient,
    Divergence,
    Vorticity,
    QCriterion,
}

impl DerivativeKind {
    pub const ALL: [Self; 4] = [
        Self::Gradient,
        Self::Divergence,
        Self::Vorticity,
        Self::QCriterion,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Gradient => "gradient",
            Self::Divergence => "divergence",
            Self::Vorticity => "vorticity",
            Self::QCriterion => "q_criterion",
        }
    }

    pub(crate) fn components(self, field_components: usize) -> usize {
        match self {
            Self::Gradient => 3 * field_components,
            Self::Vorticity => 3,
            Self::Divergence | Self::QCriterion => 1,
        }
    }

    fn write(self, gradient: &Tensor, field_components: usize, output: &mut [f64]) {
        let [u, v, w] = gradient;
        match self {
            Self::Gradient => {
                for (part, value) in output.iter_mut().enumerate().take(3 * field_components) {
                    *value = gradient[part / 3][part % 3];
                }
            }
            Self::Divergence => output[0] = u[0] + v[1] + w[2],
            Self::Vorticity => {
                output.copy_from_slice(&[w[1] - v[2], u[2] - w[0], v[0] - u[1]]);
            }
            Self::QCriterion => {
                output[0] = -0.5
                    * (0..9)
                        .map(|part| gradient[part / 3][part % 3] * gradient[part % 3][part / 3])
                        .sum::<f64>();
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, JsonSchema, Serialize, Deserialize)]
pub struct Derivative {
    pub field: String,
    pub association: Association,
    pub quantity: DerivativeKind,
}

impl Derivative {
    pub fn output_name(&self) -> String {
        format!("{}_{}", self.field, self.quantity.name())
    }

    pub fn apply(&self, dataset: &Dataset, stop: &CancellationToken) -> FilterOutput {
        let field = find_field(dataset, self.association, &self.field)?;
        needs_components(
            field,
            match self.quantity {
                DerivativeKind::Gradient => &[1, 3],
                _ => &[3],
            },
        )?;
        let of = match dimension(dataset) {
            Some(Dimension::Points) => return Err(OperatorError::OnlyPoints),
            of => of.unwrap_or(Dimension::Solids),
        };
        refuse_turned(dataset, 0..dataset.cells.types.len(), stop)?;
        let found = match self.association {
            Association::Point => at_points(dataset, field, of, stop)?,
            Association::Cell => in_cells(dataset, field, of, stop)?,
        };
        let components = self.quantity.components(field.components);
        let mut values = vec![f64::NAN; found.tensors.len() * components];
        for (tensor, output) in found.tensors.iter().zip(values.chunks_mut(components)) {
            if let Some(tensor) = tensor {
                self.quantity.write(tensor, field.components, output);
            }
        }
        let missing = found
            .tensors
            .iter()
            .filter(|tensor| tensor.is_none())
            .count();
        let mut measures = vec![measure("values without a derivative", [missing as f64])];
        if found.partial > 0 {
            measures.push(measure(
                "cells without neighbours in every direction",
                [found.partial as f64],
            ));
        }
        let output = with_field(
            dataset,
            &self.output_name(),
            self.association,
            components,
            values,
        )?;
        let result = FilterResult {
            filter: self.quantity.name(),
            measures,
        };
        Ok((result, output))
    }
}

struct Found {
    tensors: Vec<Option<Tensor>>,
    partial: usize,
}

fn corner_place(count: usize, corner: usize) -> [f64; 3] {
    let square = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    match (count, corner) {
        (4, 0) => [0.0; 3],
        (4, _) => std::array::from_fn(|axis| f64::from(u8::from(axis + 1 == corner))),
        (5, 4) => [0.5; 3],
        (6, _) => {
            let [r, s] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]][corner % 3];
            [r, s, (corner / 3) as f64]
        }
        _ => {
            let [r, s] = square[corner % 4];
            [r, s, (corner / 4) as f64]
        }
    }
}

fn from_slopes(directions: &[[f64; 3]], rises: &[f64]) -> Option<[f64; 3]> {
    match (directions, rises) {
        (&[a], &[rise]) => {
            let square = dot(a, a);
            (square > 0.0).then(|| scale(a, rise / square))
        }
        (&[a, b], &[rise_a, rise_b]) => {
            let normal = cross(a, b);
            from_slopes(&[a, b, normal], &[rise_a, rise_b, 0.0])
        }
        (&[a, b, c], &[rise_a, rise_b, rise_c]) => {
            let volume = dot(a, cross(b, c));
            if volume.abs() <= FLAT * norm(a) * norm(b) * norm(c) {
                return None;
            }
            let sum = add(
                add(scale(cross(b, c), rise_a), scale(cross(c, a), rise_b)),
                scale(cross(a, b), rise_c),
            );
            Some(scale(sum, 1.0 / volume))
        }
        _ => None,
    }
}

fn gradient_at_corner(
    dataset: &Dataset,
    field: &Field,
    of: Dimension,
    curved: Option<&Element>,
    ids: &[u64],
    corner: usize,
) -> Option<Tensor> {
    let origin = dataset.points[ids[0] as usize];
    let mut directions = [[0.0; 3]; 3];
    let mut rises = [[0.0; 3]; 3];
    let used = match of {
        Dimension::Solids => 3,
        Dimension::Surfaces => 2,
        _ => 1,
    };
    let mut collect = |slot: usize, id: u64, slope: f64| {
        let place = sub(dataset.points[id as usize], origin);
        directions[slot] = add(directions[slot], scale(place, slope));
        for (part, rise) in rises.iter_mut().enumerate().take(field.components) {
            rise[slot] += slope
                * (component(field, id as usize, part) - component(field, ids[0] as usize, part));
        }
    };
    if let Some(element) = curved {
        let mut place = element.node_place(corner);
        if element.corners == 5 {
            place[2] = place[2].min(NEAR_THE_TIP);
        }
        let slopes = element.functions(place).slopes;
        for (&id, slope) in ids.iter().zip(&slopes) {
            for (slot, part) in slope.iter().enumerate().take(used) {
                collect(slot, id, *part);
            }
        }
        return slopes_to_tensor(&directions, &rises, used, field.components);
    }
    match of {
        Dimension::Lines => {
            collect(0, ids[0], -1.0);
            collect(0, ids[1], 1.0);
        }
        Dimension::Surfaces if ids.len() == 3 => {
            collect(0, ids[1], 1.0);
            collect(1, ids[2], 1.0);
        }
        Dimension::Surfaces => {
            let (_, slopes) = shape_functions(8, corner_place(8, corner));
            for (&id, slope) in ids.iter().zip(&slopes) {
                collect(0, id, slope[0]);
                collect(1, id, slope[1]);
            }
        }
        _ => {
            let (_, slopes) = shape_functions(ids.len(), corner_place(ids.len(), corner));
            for (&id, slope) in ids.iter().zip(&slopes) {
                for (slot, part) in slope.iter().enumerate() {
                    collect(slot, id, *part);
                }
            }
        }
    }
    slopes_to_tensor(&directions, &rises, used, field.components)
}

fn slopes_to_tensor(
    directions: &[[f64; 3]; 3],
    rises: &[[f64; 3]; 3],
    used: usize,
    components: usize,
) -> Option<Tensor> {
    let mut tensor = [[0.0; 3]; 3];
    for (part, row) in tensor.iter_mut().enumerate().take(components) {
        *row = from_slopes(&directions[..used], &rises[part][..used])?;
    }
    Some(tensor)
}

fn at_points(
    dataset: &Dataset,
    field: &Field,
    of: Dimension,
    stop: &CancellationToken,
) -> Result<Found, OperatorError> {
    let mut sums = vec![([[0.0; 3]; 3], 0_u32); dataset.points.len()];
    let mut include = |curved, ids: &[u64], corner: usize, point: u64| {
        if let Some(tensor) = gradient_at_corner(dataset, field, of, curved, ids, corner) {
            let (sum, count) = &mut sums[point as usize];
            for (row, more) in sum.iter_mut().zip(tensor) {
                *row = add(*row, more);
            }
            *count += 1;
        }
    };
    for (cell, &kind) in dataset.cells.types.iter().enumerate() {
        keep_going(cell, stop)?;
        if cell_dimension(kind) != of {
            continue;
        }
        let ids = cell_corners(&dataset.cells, cell);
        let curved = curved_element(kind);
        if of == Dimension::Lines && curved.is_none() {
            for ends in ids.windows(2) {
                include(None, ends, 0, ends[0]);
                include(None, ends, 1, ends[1]);
            }
        } else {
            for (corner, &point) in ids.iter().enumerate() {
                include(curved, ids, corner, point);
            }
        }
    }
    Ok(Found {
        tensors: sums
            .into_iter()
            .map(|(sum, count)| {
                (count > 0).then(|| sum.map(|row| scale(row, 1.0 / f64::from(count))))
            })
            .collect(),
        partial: 0,
    })
}

fn in_cells(
    dataset: &Dataset,
    field: &Field,
    of: Dimension,
    stop: &CancellationToken,
) -> Result<Found, OperatorError> {
    let count = dataset.cells.types.len();
    let neighbours = CellsOfPoints::new(dataset, |kind| cell_dimension(kind) == of);
    let mut centres = Vec::with_capacity(count);
    for cell in 0..count {
        keep_going(cell, stop)?;
        centres.push(cell_centre(dataset, cell));
    }
    let needed = match of {
        Dimension::Solids => 3,
        Dimension::Surfaces => 2,
        _ => 1,
    };
    let mut seen_by = vec![usize::MAX; count];
    let mut partial = 0;
    let mut tensors = Vec::with_capacity(count);
    for cell in 0..count {
        keep_going(cell, stop)?;
        if cell_dimension(dataset.cells.types[cell]) != of {
            tensors.push(None);
            continue;
        }
        seen_by[cell] = cell;
        let mut spread = [[0.0; 3]; 3];
        let mut rises = [[0.0; 3]; 3];
        for &point in cell_corners(&dataset.cells, cell) {
            for &other in neighbours.of(point) {
                let other = other as usize;
                if seen_by[other] == cell {
                    continue;
                }
                seen_by[other] = cell;
                let arm = sub(centres[other], centres[cell]);
                let square = dot(arm, arm);
                if square == 0.0 {
                    continue;
                }
                for (row, part) in spread.iter_mut().zip(arm) {
                    *row = add(*row, scale(arm, part / square));
                }
                for (part, rise) in rises.iter_mut().enumerate().take(field.components) {
                    let change = component(field, other, part) - component(field, cell, part);
                    *rise = add(*rise, scale(arm, change / square));
                }
            }
        }
        let (inverse, rank) = inverse_where_seen(spread);
        if rank == 0 {
            tensors.push(None);
            continue;
        }
        partial += usize::from(rank < needed);
        tensors.push(Some(
            rises.map(|rise| std::array::from_fn(|axis| dot(inverse[axis], rise))),
        ));
    }
    Ok(Found { tensors, partial })
}

fn inverse_where_seen(mut matrix: Tensor) -> (Tensor, usize) {
    let mut vectors = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..EIGEN_SWEEPS {
        for (p, q) in [(0, 1), (0, 2), (1, 2)] {
            if matrix[p][q] == 0.0 {
                continue;
            }
            let theta = (matrix[q][q] - matrix[p][p]) / (2.0 * matrix[p][q]);
            let tangent = theta.signum() / (theta.abs() + theta.hypot(1.0));
            let cosine = 1.0 / tangent.hypot(1.0);
            let sine = tangent * cosine;
            for row in &mut matrix {
                let (a, b) = (row[p], row[q]);
                row[p] = cosine * a - sine * b;
                row[q] = sine * a + cosine * b;
            }
            let (row_p, row_q) = (matrix[p], matrix[q]);
            for axis in 0..3 {
                matrix[p][axis] = cosine * row_p[axis] - sine * row_q[axis];
                matrix[q][axis] = sine * row_p[axis] + cosine * row_q[axis];
            }
            for row in &mut vectors {
                let (a, b) = (row[p], row[q]);
                row[p] = cosine * a - sine * b;
                row[q] = sine * a + cosine * b;
            }
        }
    }
    let largest = (0..3).map(|axis| matrix[axis][axis]).fold(0.0, f64::max);
    let mut inverse = [[0.0; 3]; 3];
    let mut rank = 0;
    for axis in 0..3 {
        let value = matrix[axis][axis];
        if value > UNSEEN_DIRECTION * largest {
            rank += 1;
            let direction: [f64; 3] = std::array::from_fn(|row| vectors[row][axis]);
            for (row, part) in inverse.iter_mut().zip(direction) {
                *row = add(*row, scale(direction, part / value));
            }
        }
    }
    (inverse, rank)
}
