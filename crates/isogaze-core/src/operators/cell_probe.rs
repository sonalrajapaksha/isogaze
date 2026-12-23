use super::{
    OperatorError, ProbeResult, ProbedField, add, cell_shape::solid_cells, cross, dot,
    lookup_scalar_point_field, norm, probe_hex, scale, sub,
};
use crate::{Association, Dataset, Field};

const INSIDE_TOLERANCE: f64 = 1e-9;
const RESIDUAL_TOLERANCE: f64 = 1e-10;
const NEWTON_STEPS: usize = 40;
const MAX_CORNERS: usize = 8;

type Weights = [f64; MAX_CORNERS];
type Slopes = [[f64; 3]; MAX_CORNERS];

pub(super) struct Location {
    pub(super) cell: usize,
    pub(super) corners: Vec<u64>,
    pub(super) weights: Weights,
    pub(super) parametric: [f64; 3],
}

pub fn probe(dataset: &Dataset, point: [f64; 3]) -> Result<ProbeResult, OperatorError> {
    match probe_hex(dataset, point) {
        Err(
            OperatorError::UnsupportedCellCount { .. }
            | OperatorError::UnsupportedCellType { .. }
            | OperatorError::UnsupportedHexahedronShape { .. },
        ) => probe_cells(dataset, point),
        result => result,
    }
}

fn probe_cells(dataset: &Dataset, point: [f64; 3]) -> Result<ProbeResult, OperatorError> {
    let location = locate(dataset, point)?;
    let fields = dataset
        .fields
        .iter()
        .filter_map(|field| {
            let values = match field.association {
                Association::Point => interpolate(field, &location),
                Association::Cell => tuple(field, location.cell),
            }?;
            Some(ProbedField {
                name: field.name.clone(),
                source_association: field.association,
                source_dtype: field.values.dtype(),
                components: field.components,
                interpolated_from_points: field.association == Association::Point,
                values,
            })
        })
        .collect();
    Ok(ProbeResult {
        point,
        parametric_coords: location.parametric,
        cell_index: location.cell,
        fields,
    })
}

pub(super) fn interpolate_scalar(
    dataset: &Dataset,
    scalar_point_field: &str,
    point: [f64; 3],
) -> Result<([f64; 3], f64), OperatorError> {
    let field = lookup_scalar_point_field(dataset, scalar_point_field)?;
    let location = locate(dataset, point)?;
    let mut value = 0.0;
    for (&corner, weight) in location.corners.iter().zip(location.weights) {
        value += weight * super::finite_value(field, corner)?;
    }
    Ok((location.parametric, value))
}

fn interpolate(field: &Field, location: &Location) -> Option<Vec<f64>> {
    let mut values = vec![0.0; field.components];
    for (&corner, weight) in location.corners.iter().zip(location.weights) {
        for (sum, value) in values.iter_mut().zip(tuple(field, corner as usize)?) {
            *sum += weight * value;
        }
    }
    Some(values)
}

fn tuple(field: &Field, index: usize) -> Option<Vec<f64>> {
    (0..field.components)
        .map(|component| {
            field
                .values
                .value_f64(index * field.components + component)
                .filter(|value| value.is_finite())
        })
        .collect()
}

pub(super) fn locate(dataset: &Dataset, point: [f64; 3]) -> Result<Location, OperatorError> {
    if point.iter().any(|part| !part.is_finite()) {
        return Err(OperatorError::NonFiniteParameter { parameter: "point" });
    }
    let mut found_solid = false;
    for (cell, _, corners) in solid_cells(&dataset.cells) {
        found_solid = true;
        if let Some((parametric, weights)) = locate_in_cell(dataset, corners, point) {
            return Ok(Location {
                cell,
                corners: corners.to_vec(),
                weights,
                parametric,
            });
        }
    }
    if !found_solid {
        return Err(OperatorError::NoSolidCells);
    }
    Err(OperatorError::PointOutsideDomain {
        point,
        bounds: dataset.bounds().ok_or(OperatorError::NoSolidCells)?,
    })
}

fn locate_in_cell(
    dataset: &Dataset,
    corners: &[u64],
    point: [f64; 3],
) -> Option<([f64; 3], Weights)> {
    let first = dataset.points[corners[0] as usize];
    let (mut low, mut high) = (first, first);
    for &corner in corners {
        for (axis, part) in dataset.points[corner as usize].into_iter().enumerate() {
            low[axis] = low[axis].min(part);
            high[axis] = high[axis].max(part);
        }
    }
    let size = norm(sub(high, low));
    let margin = INSIDE_TOLERANCE * size;
    if size == 0.0
        || (0..3).any(|axis| point[axis] < low[axis] - margin || point[axis] > high[axis] + margin)
    {
        return None;
    }
    let mut shape = [[0.0; 3]; MAX_CORNERS];
    for (scaled, &corner) in shape.iter_mut().zip(corners) {
        *scaled = scale(sub(dataset.points[corner as usize], low), 1.0 / size);
    }
    let target = scale(sub(point, low), 1.0 / size);
    let mut at = start(&shape, corners.len(), target);
    for _ in 0..NEWTON_STEPS {
        let (weights, slopes) = shape_functions(corners.len(), at);
        let residual = sub(target, position(&shape, &weights));
        let jacobian: [[f64; 3]; 3] = std::array::from_fn(|direction| {
            shape
                .iter()
                .zip(&slopes)
                .fold([0.0; 3], |sum, (corner, slope)| {
                    add(sum, scale(*corner, slope[direction]))
                })
        });
        let Some(step) = solve(jacobian, residual) else {
            break;
        };
        at = add(at, step);
        if at.iter().any(|part| !part.is_finite() || part.abs() > 1e6) {
            return None;
        }
        if norm(step) < 1e-15 {
            break;
        }
    }
    let (weights, _) = shape_functions(corners.len(), at);
    let is_inside = match corners.len() {
        4 => weights[..4]
            .iter()
            .all(|&weight| weight >= -INSIDE_TOLERANCE),
        6 => {
            let [r, s, t] = at;
            [r, s, 1.0 - r - s, t, 1.0 - t]
                .iter()
                .all(|&part| part >= -INSIDE_TOLERANCE)
        }
        5 => weights[..5]
            .iter()
            .all(|&weight| weight >= -INSIDE_TOLERANCE),
        _ => at
            .iter()
            .all(|part| (-INSIDE_TOLERANCE..=1.0 + INSIDE_TOLERANCE).contains(part)),
    };
    let miss = norm(sub(target, position(&shape, &weights)));
    (is_inside && miss <= RESIDUAL_TOLERANCE).then_some((at, weights))
}

fn start(shape: &Slopes, corner_count: usize, target: [f64; 3]) -> [f64; 3] {
    if corner_count != 5 {
        return [if corner_count == 8 { 0.5 } else { 0.25 }; 3];
    }
    let apex = shape[4];
    let base = sub(shape[0], apex);
    let across = sub(shape[1], shape[0]);
    let along = sub(shape[3], shape[0]);
    match solve([across, along, base], sub(target, apex)) {
        Some([r, s, height]) if height > INSIDE_TOLERANCE => [r / height, s / height, 1.0 - height],
        _ => [0.5, 0.5, 1.0],
    }
}

fn position(shape: &Slopes, weights: &Weights) -> [f64; 3] {
    shape
        .iter()
        .zip(weights)
        .fold([0.0; 3], |sum, (corner, &weight)| {
            add(sum, scale(*corner, weight))
        })
}

fn solve([a, b, c]: [[f64; 3]; 3], target: [f64; 3]) -> Option<[f64; 3]> {
    let volume = dot(a, cross(b, c));
    if volume.abs() <= 1e-30 {
        return None;
    }
    Some([
        dot(target, cross(b, c)) / volume,
        dot(a, cross(target, c)) / volume,
        dot(a, cross(b, target)) / volume,
    ])
}

pub(super) fn shape_functions(corner_count: usize, [r, s, t]: [f64; 3]) -> (Weights, Slopes) {
    let mut weights = [0.0; MAX_CORNERS];
    let mut slopes = [[0.0; 3]; MAX_CORNERS];
    let (r0, s0, t0) = (1.0 - r, 1.0 - s, 1.0 - t);
    let base = [
        (r0 * s0, [-s0, -r0]),
        (r * s0, [s0, -r]),
        (r * s, [s, r]),
        (r0 * s, [-s, r0]),
    ];
    match corner_count {
        4 => {
            weights[..4].copy_from_slice(&[1.0 - r - s - t, r, s, t]);
            slopes[..4].copy_from_slice(&[
                [-1.0, -1.0, -1.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ]);
        }
        5 => {
            for (index, (weight, [dr, ds])) in base.into_iter().enumerate() {
                weights[index] = weight * t0;
                slopes[index] = [dr * t0, ds * t0, -weight];
            }
            weights[4] = t;
            slopes[4] = [0.0, 0.0, 1.0];
        }
        6 => {
            let triangle = [
                (1.0 - r - s, [-1.0, -1.0]),
                (r, [1.0, 0.0]),
                (s, [0.0, 1.0]),
            ];
            for (index, (weight, [dr, ds])) in triangle.into_iter().enumerate() {
                weights[index] = weight * t0;
                slopes[index] = [dr * t0, ds * t0, -weight];
                weights[index + 3] = weight * t;
                slopes[index + 3] = [dr * t, ds * t, weight];
            }
        }
        _ => {
            for (index, (weight, [dr, ds])) in base.into_iter().enumerate() {
                weights[index] = weight * t0;
                slopes[index] = [dr * t0, ds * t0, -weight];
                weights[index + 4] = weight * t;
                slopes[index + 4] = [dr * t, ds * t, weight];
            }
        }
    }
    (weights, slopes)
}
