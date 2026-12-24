//! Canonical, validated scientific data primitives for Isogaze.

use std::sync::Arc;

use thiserror::Error;

pub mod adapter;
pub mod admission;
pub mod autosave;
mod bounded_xml;
pub mod catalog;
pub mod chart;
mod clip_memory;
pub mod confinement;
pub mod execution;
pub mod export;
pub mod filters;
pub mod flow;
pub mod footprint;
pub mod formats;
pub mod formula;
pub mod gpu;
pub mod graph;
mod graph_memory;
pub mod journal;
pub mod multiblock_cache;
mod multiblock_index;
pub mod operators;
pub mod partition;
pub mod project;
pub mod project_lock;
pub mod project_source;
pub mod publication;
pub mod recipe;
pub mod relink;
pub mod resources;
pub mod safe_open;
pub mod shape;
pub mod sidecar;
pub mod synthetic;
pub mod vtk_bounds;
pub mod vtk_multiblock;
pub mod vtk_series;
pub mod vtk_stream;
pub mod vtk_xml;
pub mod workflow;

pub const SCHEMA_VERSION: u32 = 1;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    schemars::JsonSchema,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Association {
    Point,
    Cell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VtkDtype {
    Int8,
    UInt8,
    Int16,
    UInt16,
    Int32,
    UInt32,
    Int64,
    UInt64,
    Float32,
    Float64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum NumericBuffer {
    I8(Arc<[i8]>),
    U8(Arc<[u8]>),
    I16(Arc<[i16]>),
    U16(Arc<[u16]>),
    I32(Arc<[i32]>),
    U32(Arc<[u32]>),
    I64(Arc<[i64]>),
    U64(Arc<[u64]>),
    F32(Arc<[f32]>),
    F64(Arc<[f64]>),
}

impl NumericBuffer {
    pub fn dtype(&self) -> VtkDtype {
        match self {
            Self::I8(_) => VtkDtype::Int8,
            Self::U8(_) => VtkDtype::UInt8,
            Self::I16(_) => VtkDtype::Int16,
            Self::U16(_) => VtkDtype::UInt16,
            Self::I32(_) => VtkDtype::Int32,
            Self::U32(_) => VtkDtype::UInt32,
            Self::I64(_) => VtkDtype::Int64,
            Self::U64(_) => VtkDtype::UInt64,
            Self::F32(_) => VtkDtype::Float32,
            Self::F64(_) => VtkDtype::Float64,
        }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::I8(v) => v.len(),
            Self::U8(v) => v.len(),
            Self::I16(v) => v.len(),
            Self::U16(v) => v.len(),
            Self::I32(v) => v.len(),
            Self::U32(v) => v.len(),
            Self::I64(v) => v.len(),
            Self::U64(v) => v.len(),
            Self::F32(v) => v.len(),
            Self::F64(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn value_f64(&self, index: usize) -> Option<f64> {
        Some(match self {
            Self::I8(v) => *v.get(index)? as f64,
            Self::U8(v) => *v.get(index)? as f64,
            Self::I16(v) => *v.get(index)? as f64,
            Self::U16(v) => *v.get(index)? as f64,
            Self::I32(v) => *v.get(index)? as f64,
            Self::U32(v) => *v.get(index)? as f64,
            Self::I64(v) => *v.get(index)? as f64,
            Self::U64(v) => *v.get(index)? as f64,
            Self::F32(v) => *v.get(index)? as f64,
            Self::F64(v) => *v.get(index)?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub name: String,
    pub association: Association,
    pub components: usize,
    pub values: NumericBuffer,
}

/// Finite value statistics for a field (scalar value or Euclidean vector magnitude in `f64`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub finite_count: usize,
    pub non_finite_count: usize,
}

impl Field {
    /// Number of tuples (points or cells) stored in this field.
    pub fn tuple_count(&self) -> usize {
        self.values.len().checked_div(self.components).unwrap_or(0)
    }

    /// Evaluates one scalar value per tuple in `f64`: the raw value for 1-component scalars,
    /// or the Euclidean norm `sqrt(sum c_k^2)` for multi-component vectors/tensors.
    /// Tuples containing any non-finite component yield `f64::NAN`.
    pub fn scalar_or_magnitude_values(&self) -> Vec<f64> {
        let tuples = self.tuple_count();
        let mut out = Vec::with_capacity(tuples);
        for t in 0..tuples {
            let base = t * self.components;
            if self.components == 1 {
                out.push(self.values.value_f64(base).unwrap_or(f64::NAN));
            } else {
                let mut sum_sq = 0.0_f64;
                let mut valid = true;
                for c in 0..self.components {
                    match self.values.value_f64(base + c) {
                        Some(v) if v.is_finite() => sum_sq += v * v,
                        _ => {
                            valid = false;
                            break;
                        }
                    }
                }
                out.push(if valid { sum_sq.sqrt() } else { f64::NAN });
            }
        }
        out
    }

    /// Computes exact min/max over finite scalar/magnitude tuples and counts non-finite tuples.
    pub fn finite_range(&self) -> FieldRange {
        let mut min: Option<f64> = None;
        let mut max: Option<f64> = None;
        let mut finite_count = 0_usize;
        let mut non_finite_count = 0_usize;
        for v in self.scalar_or_magnitude_values() {
            if v.is_finite() {
                finite_count += 1;
                min = Some(min.map_or(v, |cur| cur.min(v)));
                max = Some(max.map_or(v, |cur| cur.max(v)));
            } else {
                non_finite_count += 1;
            }
        }
        FieldRange {
            min,
            max,
            finite_count,
            non_finite_count,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellBlock {
    /// VTK cell type identifiers, one per cell.
    pub types: Arc<[u8]>,
    /// Flattened point indices with one end offset per cell.
    pub offsets: Arc<[u64]>,
    pub connectivity: Arc<[u64]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModeShape {
    pub number: u32,
    pub frequency: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dataset {
    pub schema_version: u32,
    pub source_generation: u64,
    pub mode_shape: Option<ModeShape>,
    pub points: Arc<[[f64; 3]]>,
    pub cells: CellBlock,
    pub fields: Arc<[Field]>,
    pub pieces_of: Option<Arc<[u32]>>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DataError {
    #[error("unsupported schema version {0}")]
    UnsupportedSchema(u32),
    #[error("source generation must be greater than zero")]
    InvalidGeneration,
    #[error("cell offsets must be monotonic and end at connectivity length")]
    InvalidOffsets,
    #[error("cell type count must match cell offset count")]
    CellCountMismatch,
    #[error("unsupported VTK cell type {0}")]
    UnsupportedCellType(u8),
    #[error("VTK cell type {cell_type} has {actual} points, expected {expected}")]
    InvalidCellArity {
        cell_type: u8,
        actual: u64,
        expected: u64,
    },
    #[error("connectivity index {index} is outside point count {point_count}")]
    ConnectivityOutOfBounds { index: u64, point_count: usize },
    #[error("field {name} has {actual} values, expected {expected} for {components} components")]
    InvalidFieldShape {
        name: String,
        actual: usize,
        expected: usize,
        components: usize,
    },
    #[error("field {0} has zero components")]
    ZeroComponents(String),
    #[error("field name is empty")]
    EmptyFieldName,
    #[error("field names must be unique within an association: {0}")]
    DuplicateField(String),
    #[error("point coordinate is not finite")]
    NonFinitePoint,
}

impl Dataset {
    pub fn new(
        source_generation: u64,
        points: Vec<[f64; 3]>,
        cells: CellBlock,
        fields: Vec<Field>,
    ) -> Result<Self, DataError> {
        Self::from_schema(SCHEMA_VERSION, source_generation, points, cells, fields)
    }

    pub fn from_schema(
        schema_version: u32,
        source_generation: u64,
        points: Vec<[f64; 3]>,
        cells: CellBlock,
        fields: Vec<Field>,
    ) -> Result<Self, DataError> {
        if schema_version != SCHEMA_VERSION {
            return Err(DataError::UnsupportedSchema(schema_version));
        }
        if source_generation == 0 {
            return Err(DataError::InvalidGeneration);
        }
        if points.iter().flatten().any(|v| !v.is_finite()) {
            return Err(DataError::NonFinitePoint);
        }
        if cells.types.len() != cells.offsets.len() {
            return Err(DataError::CellCountMismatch);
        }
        let mut previous = 0_u64;
        for (cell_index, &offset) in cells.offsets.iter().enumerate() {
            if offset <= previous || offset > cells.connectivity.len() as u64 {
                return Err(DataError::InvalidOffsets);
            }
            let arity = offset - previous;
            let expected = match cells.types[cell_index] {
                1 => Some(1),
                4 => None,
                kind => match shape::element(kind) {
                    Some(element) => Some(element.nodes as u64),
                    None => return Err(DataError::UnsupportedCellType(kind)),
                },
            };
            if expected.is_some_and(|n| arity != n) || (cells.types[cell_index] == 4 && arity < 2) {
                return Err(DataError::InvalidCellArity {
                    cell_type: cells.types[cell_index],
                    actual: arity,
                    expected: expected.unwrap_or(2),
                });
            }
            previous = offset;
        }
        if previous != cells.connectivity.len() as u64 {
            return Err(DataError::InvalidOffsets);
        }
        for &index in cells.connectivity.iter() {
            if index >= points.len() as u64 {
                return Err(DataError::ConnectivityOutOfBounds {
                    index,
                    point_count: points.len(),
                });
            }
        }
        let mut names = std::collections::HashSet::new();
        for field in &fields {
            if field.name.trim().is_empty() {
                return Err(DataError::EmptyFieldName);
            }
            if field.components == 0 {
                return Err(DataError::ZeroComponents(field.name.clone()));
            }
            let key = (field.association, field.name.as_str());
            if !names.insert(key) {
                return Err(DataError::DuplicateField(field.name.clone()));
            }
            let tuples = match field.association {
                Association::Point => points.len(),
                Association::Cell => cells.types.len(),
            };
            let expected = tuples.saturating_mul(field.components);
            if field.values.len() != expected {
                return Err(DataError::InvalidFieldShape {
                    name: field.name.clone(),
                    actual: field.values.len(),
                    expected,
                    components: field.components,
                });
            }
        }
        Ok(Self {
            schema_version,
            source_generation,
            mode_shape: None,
            points: points.into(),
            cells,
            fields: fields.into(),
            pieces_of: None,
        })
    }

    pub fn with_pieces_of(mut self, cells: Option<Arc<[u32]>>) -> Self {
        self.pieces_of = cells.filter(|cells| cells.len() == self.cells.types.len());
        self
    }

    pub(crate) fn pieces_among(&self, cells: &[usize]) -> Option<Arc<[u32]>> {
        let pieces_of = self.pieces_of.as_ref()?;
        Some(cells.iter().map(|&cell| pieces_of[cell]).collect())
    }

    pub fn field(&self, association: Association, name: &str) -> Option<&Field> {
        self.fields
            .iter()
            .find(|f| f.association == association && f.name == name)
    }

    /// Computes axis-aligned coordinate bounds `[[xmin, xmax], [ymin, ymax], [zmin, zmax]]`.
    pub fn bounds(&self) -> Option<[[f64; 2]; 3]> {
        let first = self.points.first()?;
        let mut result = [
            [first[0], first[0]],
            [first[1], first[1]],
            [first[2], first[2]],
        ];
        for point in &self.points[1..] {
            for axis in 0..3 {
                result[axis][0] = result[axis][0].min(point[axis]);
                result[axis][1] = result[axis][1].max(point[axis]);
            }
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(types: Vec<u8>, offsets: Vec<u64>, connectivity: Vec<u64>) -> CellBlock {
        CellBlock {
            types: types.into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        }
    }

    #[test]
    fn validates_topology_and_field_cardinality() {
        let err = Dataset::new(
            1,
            vec![[0.0, 0.0, 0.0]; 3],
            cells(vec![5], vec![3], vec![0, 1, 3]),
            vec![],
        )
        .unwrap_err();
        assert_eq!(
            err,
            DataError::ConnectivityOutOfBounds {
                index: 3,
                point_count: 3
            }
        );
        let err = Dataset::new(
            1,
            vec![[0.0, 0.0, 0.0]; 3],
            cells(vec![5], vec![3], vec![0, 1, 2]),
            vec![Field {
                name: "pressure".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F32(vec![1.0, 2.0].into()),
            }],
        )
        .unwrap_err();
        assert!(matches!(err, DataError::InvalidFieldShape { .. }));
    }

    #[test]
    fn preserves_field_dtype_and_shares_immutable_chunks() {
        let values = Arc::<[u16]>::from([2, 7, 11]);
        let data = Dataset::new(
            4,
            vec![[0.0, 0.0, 0.0]; 3],
            cells(vec![5], vec![3], vec![0, 1, 2]),
            vec![Field {
                name: "labels".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::U16(values.clone()),
            }],
        )
        .unwrap();
        let f = data.field(Association::Point, "labels").unwrap();
        assert_eq!(f.values.dtype(), VtkDtype::UInt16);
        assert_eq!(f.values.value_f64(2), Some(11.0));
        assert!(Arc::ptr_eq(
            &values,
            match &f.values {
                NumericBuffer::U16(v) => v,
                _ => unreachable!(),
            }
        ));
    }

    #[test]
    fn rejects_unknown_schema_and_bad_offsets() {
        let err =
            Dataset::from_schema(2, 1, vec![], cells(vec![], vec![], vec![]), vec![]).unwrap_err();
        assert_eq!(err, DataError::UnsupportedSchema(2));
        let err = Dataset::new(
            1,
            vec![[0.0, 0.0, 0.0]],
            cells(vec![1], vec![2], vec![0]),
            vec![],
        )
        .unwrap_err();
        assert_eq!(err, DataError::InvalidOffsets);
    }

    #[test]
    fn validates_supported_cell_arity_and_monotonic_offsets() {
        let points = vec![[0.0, 0.0, 0.0]; 8];
        let wrong_triangle = CellBlock {
            types: vec![5].into(),
            offsets: vec![4].into(),
            connectivity: vec![0, 1, 2, 3].into(),
        };
        assert_eq!(
            Dataset::new(1, points.clone(), wrong_triangle, vec![]).unwrap_err(),
            DataError::InvalidCellArity {
                cell_type: 5,
                actual: 4,
                expected: 3,
            }
        );
        let repeated = CellBlock {
            types: vec![5, 5].into(),
            offsets: vec![3, 3].into(),
            connectivity: vec![0, 1, 2].into(),
        };
        assert_eq!(
            Dataset::new(1, points, repeated, vec![]).unwrap_err(),
            DataError::InvalidOffsets
        );
    }
}
