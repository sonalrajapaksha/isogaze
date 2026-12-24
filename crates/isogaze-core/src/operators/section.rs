use super::{
    ContourResult, HexSlice, OperatorError, Plane, SliceResult,
    cell_contour::contour_cells_into,
    cell_slice::{plane_distances, slice_cells_into},
    contour_hex_into, contour_scalar_field,
    curved::{contour_curved, first_curved, slice_curved},
    derived::{DerivedMesh, empty_like},
    finite_value,
    flat_section::{Dimension, dimension, flat_section},
    slice_hex_into, slice_scalar_field, validate_plane,
};
use crate::{Association, Dataset, graph::CancellationToken};

pub fn slice(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
) -> Result<(SliceResult, Dataset), OperatorError> {
    slice_until(
        dataset,
        plane,
        scalar_point_field,
        &CancellationToken::default(),
    )
}

pub(crate) fn slice_until(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
    stop: &CancellationToken,
) -> Result<(SliceResult, Dataset), OperatorError> {
    if first_curved(dataset).is_some() {
        return slice_curved(dataset, plane, scalar_point_field, stop);
    }
    let (unit_normal, _) = validate_plane(plane)?;
    let field = slice_scalar_field(dataset, scalar_point_field)?;
    let mut result = SliceResult::new(plane, unit_normal, field);
    let Some(cut) = dimension(dataset) else {
        return Ok((result, empty_like(dataset)?));
    };
    if cut == Dimension::Solids {
        let mut mesh = DerivedMesh::default();
        let result = match slice_hex_into(dataset, plane, field, &mut mesh)? {
            HexSlice::Sliced(result) => result,
            HexSlice::NeedsGeneralCells => {
                mesh = DerivedMesh::default();
                slice_cells_into(dataset, plane, field, &mut mesh)?
            }
        };
        return Ok((result, mesh.into_dataset(dataset)?));
    }
    if cut == Dimension::Points {
        return Err(OperatorError::OnlyPoints);
    }
    let (distances, tolerance) = plane_distances(dataset, plane)?;
    let section = flat_section(dataset, cut, &distances, tolerance.length, false);
    let lines = section.mesh.into_dataset(dataset)?;
    if lines.cells.types.is_empty() && section.lies_in_level {
        return Err(OperatorError::LiesInPlane);
    }
    (result.points, result.values) = points_and_values(&lines, scalar_point_field);
    Ok((result, lines))
}

pub fn contour_with_dataset(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
) -> Result<(ContourResult, Dataset), OperatorError> {
    contour_until(
        dataset,
        scalar_point_field,
        isovalue,
        &CancellationToken::default(),
    )
}

pub(crate) fn contour_until(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
    stop: &CancellationToken,
) -> Result<(ContourResult, Dataset), OperatorError> {
    if !isovalue.is_finite() {
        return Err(OperatorError::NonFiniteParameter {
            parameter: "isovalue",
        });
    }
    let field = contour_scalar_field(dataset, scalar_point_field)?;
    if first_curved(dataset).is_some() {
        return contour_curved(dataset, scalar_point_field, isovalue, stop);
    }
    let mut result = ContourResult::empty(field, isovalue);
    let Some(cut) = dimension(dataset) else {
        return Ok((result, empty_like(dataset)?));
    };
    if cut == Dimension::Solids {
        let mut mesh = DerivedMesh::default();
        let result = match contour_hex_into(dataset, scalar_point_field, isovalue, &mut mesh) {
            Err(
                OperatorError::UnsupportedCellType { .. }
                | OperatorError::UnsupportedHexahedronShape { .. }
                | OperatorError::UnsupportedNonLinearField { .. }
                | OperatorError::DegenerateConstantField { .. },
            ) => {
                mesh = DerivedMesh::default();
                contour_cells_into(dataset, scalar_point_field, isovalue, &mut mesh)?
            }
            result => result?,
        };
        return Ok((result, mesh.into_dataset(dataset)?));
    }
    if cut == Dimension::Points {
        return Err(OperatorError::OnlyPoints);
    }
    let mut levels = vec![0.0; dataset.points.len()];
    let mut range: Option<(f64, f64)> = None;
    for &corner in dataset.cells.connectivity.iter() {
        let value = finite_value(field, corner)?;
        levels[corner as usize] = value - isovalue;
        let (low, high) = range.unwrap_or((value, value));
        range = Some((low.min(value), high.max(value)));
    }
    if range.is_some_and(|(low, high)| low == high) {
        return Err(OperatorError::DegenerateConstantField {
            name: field.name.clone(),
        });
    }
    let lines = flat_section(dataset, cut, &levels, 0.0, true)
        .mesh
        .into_dataset(dataset)?;
    result.points = lines.points.to_vec();
    Ok((result, lines))
}

fn points_and_values(lines: &Dataset, field: &str) -> (Vec<[f64; 3]>, Vec<f64>) {
    let values = lines
        .field(Association::Point, field)
        .map_or_else(Vec::new, |field| {
            (0..lines.points.len())
                .filter_map(|index| field.values.value_f64(index))
                .collect()
        });
    (lines.points.to_vec(), values)
}
