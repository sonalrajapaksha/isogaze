mod legacy;
mod payload;
mod xml;

use std::{
    fs::{File, OpenOptions},
    io::{self, BufReader},
    path::Path,
};

use crate::{
    Association, CellBlock, Dataset, Field, VtkDtype,
    admission::{ProductBudgets, SourceAdmission, SourceEstimate},
    graph::CancellationToken,
    resources::Resources,
};

use super::{Format, FormatError, xml_payload::width};
use payload::{Payload, read_typed};

pub const FILE_BUFFER: usize = 64 * 1024;
const FIXED_MEMORY: u64 = 24 * 1024 * 1024;
const BAD: FormatError = FormatError::Malformed("invalid VTK array count, offset or length");

pub(super) fn vector<T>(count: usize) -> Result<Vec<T>, FormatError> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(count)
        .map_err(|_| FormatError::Limit)?;
    Ok(values)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadProgress {
    pub completed: u64,
    pub total: u64,
}

struct Array {
    payload: Payload,
    dtype: VtkDtype,
    count: usize,
}

impl Array {
    fn bytes(&self) -> Result<usize, FormatError> {
        self.count.checked_mul(width(self.dtype)).ok_or(BAD)
    }
}

struct FieldPlan {
    association: Association,
    name: String,
    components: usize,
    array: Array,
}

enum Connectivity {
    Separate {
        offsets: Array,
        indices: Array,
        zero_offset: bool,
    },
    Counted(Array),
}

enum CellTypes {
    Explicit(Array),
    Vertices,
    Lines,
    Polygons,
}

struct Cells {
    types: CellTypes,
    count: usize,
    connectivity: Connectivity,
}

impl Cells {
    fn index_count(&self) -> Result<usize, FormatError> {
        match &self.connectivity {
            Connectivity::Separate { indices, .. } => Ok(indices.count),
            Connectivity::Counted(array) => array.count.checked_sub(self.count).ok_or(BAD),
        }
    }

    fn arrays(&self) -> impl Iterator<Item = &Array> {
        let types = match &self.types {
            CellTypes::Explicit(array) => Some(array),
            _ => None,
        };
        let connectivity = match &self.connectivity {
            Connectivity::Separate {
                offsets, indices, ..
            } => [Some(offsets), Some(indices)],
            Connectivity::Counted(array) => [Some(array), None],
        };
        [types].into_iter().chain(connectivity).flatten()
    }

    fn read(
        self,
        source: &mut Source<'_>,
        types: &mut Vec<u8>,
        offsets: &mut Vec<u64>,
        connectivity: &mut Vec<u64>,
    ) -> Result<(), FormatError> {
        let index_count = self.index_count()?;
        let first_cell = offsets.len();
        let first_index = connectivity.len();
        match self.connectivity {
            Connectivity::Separate {
                offsets: array,
                indices,
                zero_offset,
            } => {
                let mut last = 0;
                read_typed(source, &array, |index, value| {
                    let end = value.unsigned()?;
                    if zero_offset && index == 0 {
                        if end != 0 {
                            return Err(BAD);
                        }
                    } else {
                        if end <= last || end > indices.count as u64 {
                            return Err(BAD);
                        }
                        last = end;
                        offsets.push(first_index as u64 + end);
                    }
                    Ok(())
                })?;
                read_typed(source, &indices, |_, value| {
                    connectivity.push(value.unsigned()?);
                    Ok(())
                })?;
            }
            Connectivity::Counted(array) => {
                let mut remaining = 0usize;
                read_typed(source, &array, |index, value| {
                    let value = value.unsigned()?;
                    if remaining != 0 {
                        connectivity.push(value);
                        remaining -= 1;
                        return Ok(());
                    }
                    if offsets.len() - first_cell == self.count {
                        return Err(BAD);
                    }
                    remaining = usize::try_from(value).map_err(|_| BAD)?;
                    if remaining == 0 || remaining >= array.count - index {
                        return Err(BAD);
                    }
                    let end = connectivity.len().checked_add(remaining).ok_or(BAD)?;
                    if end - first_index > index_count {
                        return Err(BAD);
                    }
                    offsets.push(end as u64);
                    Ok(())
                })?;
                if remaining != 0 {
                    return Err(BAD);
                }
            }
        }
        if offsets.len() - first_cell != self.count
            || offsets
                .get(first_cell..)
                .and_then(|values| values.last())
                .copied()
                != (self.count > 0).then_some((first_index + index_count) as u64)
            || connectivity.len() - first_index != index_count
        {
            return Err(BAD);
        }
        match self.types {
            CellTypes::Explicit(array) => read_typed(source, &array, |_, value| {
                types.push(u8::try_from(value.unsigned()?).map_err(|_| BAD)?);
                Ok(())
            })?,
            topology => {
                let mut start = first_index as u64;
                for (index, &end) in offsets[first_cell..].iter().enumerate() {
                    if index.is_multiple_of(16384) {
                        ProductBudgets::check_cancelled(source.token)?;
                    }
                    let kind = match (&topology, end - start) {
                        (CellTypes::Vertices, 1) => 1,
                        (CellTypes::Lines, 2) => 3,
                        (CellTypes::Lines, 3..) => 4,
                        (CellTypes::Polygons, 3) => 5,
                        (CellTypes::Polygons, 4) => 9,
                        _ => return Err(BAD),
                    };
                    types.push(kind);
                    start = end;
                }
            }
        }
        Ok(())
    }
}

struct MeshPlan {
    points: Array,
    cells: Vec<Cells>,
    fields: Vec<FieldPlan>,
}

impl MeshPlan {
    fn totals(&self) -> Result<(usize, usize), FormatError> {
        self.cells
            .iter()
            .try_fold((0usize, 0usize), |(cells, indices), section| {
                Ok((
                    cells.checked_add(section.count).ok_or(BAD)?,
                    indices.checked_add(section.index_count()?).ok_or(BAD)?,
                ))
            })
    }

    fn estimate(&self) -> Result<(u64, SourceEstimate), FormatError> {
        let points = self.points.count / 3;
        let (cells, indices) = self.totals()?;
        let field_bytes = self.fields.iter().try_fold(0u64, |sum, field| {
            sum.checked_add(field.array.bytes()? as u64).ok_or(BAD)
        })?;
        let stored = (points as u64)
            .checked_mul(24)
            .and_then(|n| n.checked_add((cells as u64).checked_mul(9)?))
            .and_then(|n| n.checked_add((indices as u64).checked_mul(8)?))
            .and_then(|n| n.checked_add(field_bytes))
            .ok_or(BAD)?;
        let largest_copied = self
            .fields
            .iter()
            .map(|field| field.array.bytes().map(|bytes| bytes as u64))
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .chain([points as u64 * 24, cells as u64 * 8, indices as u64 * 8])
            .max()
            .unwrap_or(0);
        let memory = stored
            .checked_add(largest_copied)
            .and_then(|n| n.checked_add(FIXED_MEMORY))
            .ok_or(BAD)?;
        Ok((
            memory,
            SourceEstimate {
                points: points as u64,
                cells: cells as u64,
                file_bytes: field_bytes,
            },
        ))
    }

    fn read(self, source: &mut Source<'_>, generation: u64) -> Result<Dataset, FormatError> {
        ProductBudgets::check_cancelled(source.token)?;
        let mut xyz = vector(self.points.count / 3)?;
        let mut point = [0.0; 3];
        read_typed(source, &self.points, |index, value| {
            point[index % 3] = value.float();
            if index % 3 == 2 {
                xyz.push(point);
            }
            Ok(())
        })?;
        let (cell_count, index_count) = self.totals()?;
        let mut types = vector(cell_count)?;
        let mut offsets = vector(cell_count)?;
        let mut indices = vector(index_count)?;
        for cells in self.cells {
            cells.read(source, &mut types, &mut offsets, &mut indices)?;
        }
        let fields = self
            .fields
            .into_iter()
            .map(|field| {
                let values = payload::field(source, &field.array)?;
                Ok(Field {
                    name: field.name,
                    association: field.association,
                    components: field.components,
                    values,
                })
            })
            .collect::<Result<Vec<_>, FormatError>>()?;
        ProductBudgets::check_cancelled(source.token)?;
        let dataset = Dataset::new(
            generation,
            xyz,
            CellBlock {
                types: types.into(),
                offsets: offsets.into(),
                connectivity: indices.into(),
            },
            fields,
        )?;
        source.publish(true)?;
        Ok(dataset)
    }
}

struct Source<'a> {
    file: BufReader<File>,
    len: u64,
    token: &'a CancellationToken,
    progress: &'a mut dyn FnMut(ReadProgress),
    completed: u64,
    reported: u64,
    total: u64,
}

impl Source<'_> {
    fn publish(&mut self, finished: bool) -> Result<(), FormatError> {
        ProductBudgets::check_cancelled(self.token)?;
        if finished || self.completed.saturating_sub(self.reported) >= 4 * 1024 * 1024 {
            self.reported = self.completed;
            (self.progress)(ReadProgress {
                completed: self.completed,
                total: self.total,
            });
        }
        Ok(())
    }
}

pub fn read_vtk_file_admitted(
    path: &Path,
    format: Format,
    generation: u64,
    budgets: &ProductBudgets,
    token: &CancellationToken,
    progress: &mut dyn FnMut(ReadProgress),
) -> Result<Option<(Dataset, SourceAdmission)>, FormatError> {
    if !matches!(format, Format::Vtu | Format::Vtk) {
        return Ok(None);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(FormatError::Malformed("expected a regular input file"));
    }
    let mut source = Source {
        file: BufReader::with_capacity(FILE_BUFFER, file),
        len: metadata.len(),
        token,
        progress,
        completed: 0,
        reported: 0,
        total: 0,
    };
    ProductBudgets::check_cancelled(token)?;
    let plan = match format {
        Format::Vtu => xml::plan(&mut source)?,
        Format::Vtk => legacy::plan(&mut source)?,
        _ => return Ok(None),
    };
    let Some(plan) = plan else {
        return Ok(None);
    };
    let (memory, estimate) = plan.estimate()?;
    let what = path.display().to_string();
    let mut admission = budgets.admit_resources(
        Resources {
            memory,
            shared: estimate.first_picture(),
            ..Default::default()
        },
        &what,
    )?;
    source.total = plan.arrays().try_fold(0u64, |sum, array| {
        sum.checked_add(array.bytes()? as u64).ok_or(BAD)
    })?;
    source.publish(true)?;
    let dataset = plan.read(&mut source, generation)?;
    let after = source.file.get_ref().metadata()?;
    if metadata.len() != after.len() || metadata.modified()? != after.modified()? {
        return Err(io::Error::other("the source changed while it was read").into());
    }
    admission.finish_reading([&dataset]);
    Ok(Some((dataset, admission)))
}

impl MeshPlan {
    fn arrays(&self) -> impl Iterator<Item = &Array> {
        std::iter::once(&self.points)
            .chain(self.cells.iter().flat_map(Cells::arrays))
            .chain(self.fields.iter().map(|field| &field.array))
    }
}
