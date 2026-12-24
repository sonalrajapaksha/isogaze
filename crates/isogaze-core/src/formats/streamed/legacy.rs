use std::io::{BufRead, Read, Seek, SeekFrom};

use crate::{
    Association, VtkDtype,
    formats::legacy::{decoded, dtype, no_extra, value},
};

use super::{
    Array, BAD, CellTypes, Cells, Connectivity, FieldPlan, FormatError, MeshPlan, Source,
    payload::Payload, width,
};

const LINE_LIMIT: usize = 64 * 1024;
const FIELD_LIMIT: usize = 256;

struct Headers<'a, 'job> {
    source: &'a mut Source<'job>,
    saved: Option<String>,
}

impl Headers<'_, '_> {
    fn line(&mut self) -> Result<Option<String>, FormatError> {
        if let Some(saved) = self.saved.take() {
            return Ok(Some(saved));
        }
        loop {
            crate::admission::ProductBudgets::check_cancelled(self.source.token)?;
            let mut line = Vec::new();
            let count = (&mut self.source.file)
                .take(LINE_LIMIT as u64 + 1)
                .read_until(b'\n', &mut line)?;
            if count > LINE_LIMIT {
                return Err(FormatError::Limit);
            }
            if count == 0 {
                return Ok(None);
            }
            let line = std::str::from_utf8(line.trim_ascii()).map_err(|_| BAD)?;
            if !line.is_empty() {
                return Ok(Some(line.to_owned()));
            }
        }
    }

    fn required(&mut self) -> Result<String, FormatError> {
        self.line()?.ok_or(BAD)
    }

    fn array(&mut self, dtype: VtkDtype, count: usize) -> Result<Array, FormatError> {
        let bytes = count.checked_mul(width(dtype)).ok_or(BAD)?;
        let start = self.source.file.stream_position()?;
        let end = start.checked_add(bytes as u64).ok_or(BAD)?;
        if end > self.source.len {
            return Err(BAD);
        }
        self.source.file.seek(SeekFrom::Start(end))?;
        if end < self.source.len {
            let mut char = [0; 1];
            self.source.file.read_exact(&mut char)?;
            if char == [b'\r'] {
                self.source.file.read_exact(&mut char)?;
            }
            if char != [b'\n'] {
                return Err(BAD);
            }
        }
        self.saved = self.line()?;
        if self.saved.as_deref() == Some("METADATA") {
            self.saved = None;
            match self.required()?.as_str() {
                "INFORMATION 0" => {}
                "INFORMATION 1"
                    if self.required()? == "NAME L2_NORM_RANGE LOCATION vtkDataArray" =>
                {
                    let data = self.required()?;
                    let mut words = data.split_ascii_whitespace();
                    if words.next() != Some("DATA") || value::<usize>(&mut words)? != 2 {
                        return Err(BAD);
                    }
                    value::<f64>(&mut words)?;
                    value::<f64>(&mut words)?;
                    no_extra(&mut words)?;
                }
                _ => {
                    return Err(FormatError::Unsupported(
                        "unsupported legacy VTK array metadata",
                    ));
                }
            }
        }
        Ok(Array {
            payload: Payload::Plain { start, big: true },
            dtype,
            count,
        })
    }
}

fn field(
    input: &mut Headers<'_, '_>,
    words: &mut dyn Iterator<Item = &str>,
    association: Association,
    count: usize,
    kind: &str,
) -> Result<FieldPlan, FormatError> {
    let name = decoded(words.next().ok_or(BAD)?)?;
    let (dtype, components) = match kind {
        "FIELD" => {
            let components: usize = value(words)?;
            if value::<usize>(words)? != count {
                return Err(BAD);
            }
            (dtype(words.next())?, components)
        }
        "SCALARS" => {
            let kind = dtype(words.next())?;
            let components = words
                .next()
                .map_or(Ok(1), |count| count.parse().map_err(|_| BAD))?;
            if input.required()? != "LOOKUP_TABLE default" {
                return Err(FormatError::Unsupported(
                    "legacy VTK custom lookup tables are unsupported",
                ));
            }
            (kind, components)
        }
        "TENSORS" => (dtype(words.next())?, 9),
        _ => (dtype(words.next())?, 3),
    };
    no_extra(words)?;
    if components == 0 {
        return Err(BAD);
    }
    let array = input.array(dtype, components.checked_mul(count).ok_or(BAD)?)?;
    Ok(FieldPlan {
        association,
        name,
        components,
        array,
    })
}

fn fields(
    input: &mut Headers<'_, '_>,
    points: usize,
    cells: usize,
) -> Result<Vec<FieldPlan>, FormatError> {
    let mut scope = None;
    let mut result = Vec::new();
    while let Some(header) = input.line()? {
        let mut words = header.split_ascii_whitespace();
        match words.next().ok_or(BAD)? {
            label @ ("POINT_DATA" | "CELL_DATA") => {
                let (association, count) = if label == "POINT_DATA" {
                    (Association::Point, points)
                } else {
                    (Association::Cell, cells)
                };
                if value::<usize>(&mut words)? != count {
                    return Err(BAD);
                }
                no_extra(&mut words)?;
                scope = Some((association, count));
            }
            "FIELD" => {
                let (association, count) = scope.ok_or(FormatError::Unsupported(
                    "legacy dataset field metadata is unsupported",
                ))?;
                words.next().ok_or(BAD)?;
                let fields: usize = value(&mut words)?;
                no_extra(&mut words)?;
                if fields > FIELD_LIMIT - result.len() {
                    return Err(FormatError::Limit);
                }
                for _ in 0..fields {
                    let header = input.required()?;
                    result.push(field(
                        input,
                        &mut header.split_ascii_whitespace(),
                        association,
                        count,
                        "FIELD",
                    )?);
                }
            }
            kind @ ("SCALARS" | "VECTORS" | "NORMALS" | "TENSORS") => {
                let (association, count) = scope.ok_or(BAD)?;
                if result.len() >= FIELD_LIMIT {
                    return Err(FormatError::Limit);
                }
                result.push(field(input, &mut words, association, count, kind)?);
            }
            _ => {
                return Err(FormatError::Unsupported(
                    "unsupported legacy VTK attribute section",
                ));
            }
        }
    }
    Ok(result)
}

pub(super) fn plan(source: &mut Source<'_>) -> Result<Option<MeshPlan>, FormatError> {
    let mut input = Headers {
        source,
        saved: None,
    };
    let version = input.required()?;
    let version = version.strip_prefix("# vtk DataFile Version ").ok_or(BAD)?;
    let (major, minor) = version.split_once('.').ok_or(BAD)?;
    let major: u32 = major.parse().map_err(|_| BAD)?;
    let minor: u32 = minor.parse().map_err(|_| BAD)?;
    if !(1..=5).contains(&major) {
        return Err(FormatError::Unsupported(
            "legacy VTK version outside the supported range",
        ));
    }
    let mut title = Vec::new();
    if (&mut input.source.file)
        .take(LINE_LIMIT as u64 + 1)
        .read_until(b'\n', &mut title)?
        > LINE_LIMIT
    {
        return Err(FormatError::Limit);
    }
    if input.required()? != "BINARY" {
        return Ok(None);
    }
    let dataset = input.required()?;
    let mut words = dataset.split_ascii_whitespace();
    if words.next() != Some("DATASET") {
        return Err(BAD);
    }
    let kind = words.next().ok_or(BAD)?;
    no_extra(&mut words)?;
    if !matches!(kind, "UNSTRUCTURED_GRID" | "POLYDATA") {
        return Ok(None);
    }
    let header = input.required()?;
    let mut words = header.split_ascii_whitespace();
    if words.next() != Some("POINTS") {
        return Err(BAD);
    }
    let points: usize = value(&mut words)?;
    let point_kind = dtype(words.next())?;
    no_extra(&mut words)?;
    let xyz = input.array(point_kind, points.checked_mul(3).ok_or(BAD)?)?;

    let modern = (major, minor) >= (5, 1);
    let topology = if kind == "UNSTRUCTURED_GRID" {
        let header = input.required()?;
        let mut words = header.split_ascii_whitespace();
        if words.next() != Some("CELLS") {
            return Err(BAD);
        }
        let (cells, connectivity) = connectivity(&mut input, &mut words, modern)?;
        let header = input.required()?;
        let mut words = header.split_ascii_whitespace();
        if words.next() != Some("CELL_TYPES") || value::<usize>(&mut words)? != cells {
            return Err(BAD);
        }
        no_extra(&mut words)?;
        vec![Cells {
            types: CellTypes::Explicit(input.array(VtkDtype::Int32, cells)?),
            count: cells,
            connectivity,
        }]
    } else {
        polydata(&mut input, modern)?
    };
    let count = topology
        .iter()
        .try_fold(0usize, |sum, item| sum.checked_add(item.count).ok_or(BAD))?;
    let fields = fields(&mut input, points, count)?;
    Ok(Some(MeshPlan {
        points: xyz,
        cells: topology,
        fields,
    }))
}

fn polydata(input: &mut Headers<'_, '_>, modern: bool) -> Result<Vec<Cells>, FormatError> {
    let mut sections = Vec::new();
    let mut previous = 0;
    while let Some(header) = input.line()? {
        let mut words = header.split_ascii_whitespace();
        let (order, types) = match words.next() {
            Some("VERTICES") => (1, CellTypes::Vertices),
            Some("LINES") => (2, CellTypes::Lines),
            Some("POLYGONS") => (3, CellTypes::Polygons),
            Some("TRIANGLE_STRIPS") => {
                return Err(FormatError::Unsupported(
                    "legacy VTK triangle strips are unsupported",
                ));
            }
            _ => {
                input.saved = Some(header);
                break;
            }
        };
        if order <= previous {
            return Err(FormatError::Unsupported(
                "legacy VTK polygon sections must be in canonical order",
            ));
        }
        previous = order;
        let (count, connectivity) = connectivity(input, &mut words, modern)?;
        sections.push(Cells {
            types,
            count,
            connectivity,
        });
    }
    Ok(sections)
}

fn connectivity(
    input: &mut Headers<'_, '_>,
    words: &mut dyn Iterator<Item = &str>,
    modern: bool,
) -> Result<(usize, Connectivity), FormatError> {
    let cell_header: usize = value(words)?;
    let size: usize = value(words)?;
    no_extra(words)?;
    let result = if modern {
        let header = input.required()?;
        let mut words = header.split_ascii_whitespace();
        if words.next() != Some("OFFSETS") {
            return Err(BAD);
        }
        let kind = dtype(words.next())?;
        no_extra(&mut words)?;
        let offsets = input.array(kind, cell_header)?;
        let header = input.required()?;
        let mut words = header.split_ascii_whitespace();
        if words.next() != Some("CONNECTIVITY") {
            return Err(BAD);
        }
        let kind = dtype(words.next())?;
        no_extra(&mut words)?;
        let indices = input.array(kind, size)?;
        (
            cell_header.checked_sub(1).ok_or(BAD)?,
            Connectivity::Separate {
                offsets,
                indices,
                zero_offset: true,
            },
        )
    } else {
        (
            cell_header,
            Connectivity::Counted(input.array(VtkDtype::Int32, size)?),
        )
    };
    Ok(result)
}
