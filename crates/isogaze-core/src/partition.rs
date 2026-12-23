use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::{
    Association, CellBlock, DataError, Dataset, Field, NumericBuffer, operators::sample_cell,
};

pub const GLOBAL_POINT_ID: &str = "global_point_id";

#[derive(Debug, Error)]
pub enum PartitionError {
    #[error("expected at least one partition")]
    Empty,
    #[error("partition must supply one UInt64 global_point_id per point")]
    MissingPointIds,
    #[error("partition repeats a global point identifier")]
    DuplicatePoint,
    #[error("shared point {0} has conflicting coordinates or point fields")]
    SharedPointConflict(u64),
    #[error("partitions must have matching point and cell field schemas")]
    FieldSchema,
    #[error("partitions must own distinct cells")]
    DuplicateCell,
    #[error("VTK ghost layers require a scalar UInt8 cell field named vtkGhostType")]
    GhostOwnership,
    #[error("VTK ghost cell flags other than DUPLICATECELL are unsupported")]
    GhostFlags,
    #[error("cannot retain owned VTK cells: {0}")]
    GhostExtraction(#[source] crate::operators::OperatorError),
    #[error("VTK global point IDs need a nonnegative scalar integer array")]
    InvalidGlobalIds,
    #[error(transparent)]
    Data(#[from] DataError),
}

pub fn owned_vtk_cells(
    mut dataset: Dataset,
    require_mask: bool,
) -> Result<Dataset, PartitionError> {
    const GHOSTS: &str = "vtkGhostType";
    let mask = dataset.field(Association::Cell, GHOSTS);
    match mask {
        Some(Field {
            components: 1,
            values: NumericBuffer::U8(flags),
            ..
        }) => {
            if flags.iter().any(|flag| flag & !1 != 0) {
                return Err(PartitionError::GhostFlags);
            }
            if flags.contains(&1) {
                let owned: Vec<_> = flags
                    .iter()
                    .enumerate()
                    .filter_map(|(index, &flag)| (flag == 0).then_some(index))
                    .collect();
                dataset = crate::operators::select_cells(&dataset, &owned)
                    .map_err(PartitionError::GhostExtraction)?;
            }
        }
        Some(_) => return Err(PartitionError::GhostOwnership),
        None if require_mask && !dataset.cells.types.is_empty() => {
            return Err(PartitionError::GhostOwnership);
        }
        None => {}
    }
    dataset.fields = dataset
        .fields
        .iter()
        .filter(|field| field.name != GHOSTS)
        .cloned()
        .collect();
    Ok(dataset)
}

pub fn vtk_global_ids(
    mut dataset: Dataset,
    declared: Option<&str>,
) -> Result<Dataset, PartitionError> {
    let source_name = declared.unwrap_or_else(|| {
        if dataset.field(Association::Point, GLOBAL_POINT_ID).is_some() {
            GLOBAL_POINT_ID
        } else {
            "vtkGlobalPointIds"
        }
    });
    let Some(field) = dataset.field(Association::Point, source_name) else {
        if declared.is_some() {
            return Err(PartitionError::InvalidGlobalIds);
        }
        return Ok(dataset);
    };
    if field.components != 1 {
        return Err(PartitionError::InvalidGlobalIds);
    }
    let values = match &field.values {
        NumericBuffer::U64(_) if source_name == GLOBAL_POINT_ID => return Ok(dataset),
        NumericBuffer::U64(values) => values.clone(),
        NumericBuffer::I64(values) => values
            .iter()
            .copied()
            .map(|id| u64::try_from(id).map_err(|_| PartitionError::InvalidGlobalIds))
            .collect::<Result<_, _>>()?,
        NumericBuffer::U32(values) => values.iter().map(|&id| u64::from(id)).collect(),
        NumericBuffer::I32(values) => values
            .iter()
            .copied()
            .map(|id| u64::try_from(id).map_err(|_| PartitionError::InvalidGlobalIds))
            .collect::<Result<_, _>>()?,
        _ => return Err(PartitionError::InvalidGlobalIds),
    };
    let canonical = Field {
        name: GLOBAL_POINT_ID.into(),
        association: Association::Point,
        components: 1,
        values: NumericBuffer::U64(values),
    };
    let mut fields = dataset.fields.to_vec();
    if let Some(index) = fields
        .iter()
        .position(|field| field.association == Association::Point && field.name == GLOBAL_POINT_ID)
    {
        if source_name != GLOBAL_POINT_ID && fields[index].values != canonical.values {
            return Err(PartitionError::InvalidGlobalIds);
        }
        fields[index] = canonical;
    } else {
        fields.push(canonical);
    }
    dataset.fields = fields.into();
    Ok(dataset)
}

pub fn join(parts: &[Dataset], generation: u64) -> Result<Dataset, PartitionError> {
    let first = parts.first().ok_or(PartitionError::Empty)?;
    let mut lookup: HashMap<u64, (usize, usize, usize)> = HashMap::new();
    let mut points = Vec::new();
    let mut point_sources = Vec::new();
    let mut repeated = Vec::new();
    let mut types = Vec::new();
    let mut offsets = Vec::new();
    let mut connectivity = Vec::new();
    let mut seen_cells = HashSet::new();
    for (part_index, part) in parts.iter().enumerate() {
        let Some(Field {
            components: 1,
            values: NumericBuffer::U64(ids),
            ..
        }) = part.field(Association::Point, GLOBAL_POINT_ID)
        else {
            return Err(PartitionError::MissingPointIds);
        };
        let mut local_ids = HashSet::new();
        let mut mapping = Vec::with_capacity(part.points.len());
        for (point_index, (&point, &id)) in part.points.iter().zip(ids.iter()).enumerate() {
            if !local_ids.insert(id) {
                return Err(PartitionError::DuplicatePoint);
            }
            if let Some(&(target, owner, original)) = lookup.get(&id) {
                if points[target] != point {
                    return Err(PartitionError::SharedPointConflict(id));
                }
                repeated.push((id, (owner, original), (part_index, point_index)));
                mapping.push(target as u64);
            } else {
                mapping.push(points.len() as u64);
                lookup.insert(id, (points.len(), part_index, point_index));
                points.push(point);
                point_sources.push((part_index, point_index));
            }
        }
        let mut start = 0;
        for (&kind, &end) in part.cells.types.iter().zip(part.cells.offsets.iter()) {
            let end = end as usize;
            let first = connectivity.len();
            connectivity.extend(
                part.cells.connectivity[start..end]
                    .iter()
                    .map(|&id| mapping[id as usize]),
            );
            let mut key = connectivity[first..].to_vec();
            key.sort_unstable();
            if !seen_cells.insert((kind, key)) {
                return Err(PartitionError::DuplicateCell);
            }
            types.push(kind);
            offsets.push(connectivity.len() as u64);
            start = end;
        }
    }

    let mut fields = Vec::new();
    for field in first.fields.iter() {
        let buffers: Vec<_> = parts
            .iter()
            .map(|part| {
                part.field(field.association, &field.name)
                    .filter(|other| {
                        field.components == other.components
                            && field.values.dtype() == other.values.dtype()
                    })
                    .map(|other| &other.values)
                    .ok_or(PartitionError::FieldSchema)
            })
            .collect::<Result<_, _>>()?;
        let components = field.components;
        macro_rules! gather {
            ($kind:ident, $equals:expr) => {{
                let typed = buffers
                    .iter()
                    .map(|buffer| {
                        let NumericBuffer::$kind(values) = buffer else {
                            return Err(PartitionError::FieldSchema);
                        };
                        Ok(values.as_ref())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let mut joined = Vec::new();
                if field.association == Association::Point {
                    let tuple = |(part, index): (usize, usize)| {
                        &typed[part][index * components..(index + 1) * components]
                    };
                    for &(id, a, b) in &repeated {
                        if !tuple(a).iter().zip(tuple(b)).all($equals) {
                            return Err(PartitionError::SharedPointConflict(id));
                        }
                    }
                    for &index in &point_sources {
                        joined.extend_from_slice(tuple(index));
                    }
                } else {
                    for values in typed {
                        joined.extend_from_slice(values);
                    }
                }
                NumericBuffer::$kind(joined.into())
            }};
        }
        fields.push(Field {
            name: field.name.clone(),
            association: field.association,
            components,
            values: match &field.values {
                NumericBuffer::I8(_) => gather!(I8, |(a, b)| a == b),
                NumericBuffer::U8(_) => gather!(U8, |(a, b)| a == b),
                NumericBuffer::I16(_) => gather!(I16, |(a, b)| a == b),
                NumericBuffer::U16(_) => gather!(U16, |(a, b)| a == b),
                NumericBuffer::I32(_) => gather!(I32, |(a, b)| a == b),
                NumericBuffer::U32(_) => gather!(U32, |(a, b)| a == b),
                NumericBuffer::I64(_) => gather!(I64, |(a, b)| a == b),
                NumericBuffer::U64(_) => gather!(U64, |(a, b)| a == b),
                NumericBuffer::F32(_) => gather!(F32, |(a, b)| a.to_bits() == b.to_bits()),
                NumericBuffer::F64(_) => gather!(F64, |(a, b)| a.to_bits() == b.to_bits()),
            },
        });
    }
    if parts.iter().any(|part| part.fields.len() != fields.len()) {
        return Err(PartitionError::FieldSchema);
    }
    Ok(Dataset::new(
        generation,
        points,
        CellBlock {
            types: types.into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        },
        fields,
    )?)
}

pub fn surface_integral(dataset: &Dataset, association: Association, name: &str) -> Option<f64> {
    let field = dataset
        .field(association, name)
        .filter(|field| field.components == 1)?;
    let mut triangles = Vec::new();
    let mut start = 0;
    for (cell, (&kind, &end)) in dataset
        .cells
        .types
        .iter()
        .zip(dataset.cells.offsets.iter())
        .enumerate()
    {
        if matches!(kind, 22 | 23 | 28) {
            sample_cell(dataset, cell, |sample| {
                let density = match association {
                    Association::Cell => field.values.value_f64(cell),
                    Association::Point => sample
                        .nodes
                        .iter()
                        .map(|&(id, weight)| Some(weight * field.values.value_f64(id as usize)?))
                        .sum(),
                };
                triangles.push((sample.size, density.unwrap_or(f64::NAN)));
            });
            start = end as usize;
            continue;
        }
        if !matches!(kind, 5 | 9) {
            return None;
        }
        let end = end as usize;
        let indices = &dataset.cells.connectivity[start..end];
        for pair in indices[1..].windows(2) {
            let triangle = [indices[0], pair[0], pair[1]].map(|index| index as usize);
            let points = triangle.map(|index| dataset.points[index]);
            let area = {
                let a = std::array::from_fn::<_, 3, _>(|i| points[1][i] - points[0][i]);
                let b = std::array::from_fn::<_, 3, _>(|i| points[2][i] - points[0][i]);
                let [x, y, z] = std::array::from_fn(|i| {
                    a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3]
                });
                0.5 * x.hypot(y).hypot(z)
            };
            let density = match association {
                Association::Cell => field.values.value_f64(cell)?,
                Association::Point => triangle
                    .iter()
                    .map(|&index| field.values.value_f64(index).unwrap() / 3.0)
                    .sum(),
            };
            triangles.push((area, density));
        }
        start = end;
    }
    crate::operators::balance::surface_integral(triangles)
}
