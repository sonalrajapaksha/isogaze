use crate::{Association, Field, NumericBuffer, VtkDtype, vtk_xml::parse_numeric_buffer};

use super::{
    FormatError, MAX_INDICES, MAX_POINTS, Mesh,
    xml_payload::{binary, debit, unsigned, width},
};

const BAD: FormatError = FormatError::Malformed("invalid legacy VTK data");

struct Input<'a> {
    bytes: &'a [u8],
    binary: bool,
    budget: usize,
}

impl<'a> Input<'a> {
    fn line(&mut self) -> Result<Option<&'a str>, FormatError> {
        self.bytes = self.bytes.trim_ascii_start();
        if self.bytes.is_empty() {
            return Ok(None);
        }
        let end = memchr::memchr(b'\n', self.bytes).unwrap_or(self.bytes.len());
        let line = self.bytes[..end].trim_ascii_end();
        self.bytes = &self.bytes[end..];
        self.bytes = self.bytes.strip_prefix(b"\n").unwrap_or(self.bytes);
        std::str::from_utf8(line).map(Some).map_err(|_| BAD)
    }

    fn array(&mut self, kind: VtkDtype, count: usize) -> Result<NumericBuffer, FormatError> {
        let size = count.checked_mul(width(kind)).ok_or(FormatError::Limit)?;
        debit(&mut self.budget, size)?;
        let values = if self.binary {
            let (array, rest) = self.bytes.split_at_checked(size).ok_or(BAD)?;
            self.bytes = rest
                .strip_prefix(b"\r\n")
                .or_else(|| rest.strip_prefix(b"\n"))
                .or_else(|| rest.is_empty().then_some(rest))
                .ok_or(BAD)?;
            binary(kind, array, true)?
        } else {
            let start = self.bytes;
            for _ in 0..count {
                self.bytes = self.bytes.trim_ascii_start();
                if self.bytes.is_empty() {
                    return Err(BAD);
                }
                let end = self
                    .bytes
                    .iter()
                    .position(u8::is_ascii_whitespace)
                    .unwrap_or(self.bytes.len());
                self.bytes = &self.bytes[end..];
            }
            let text =
                std::str::from_utf8(&start[..start.len() - self.bytes.len()]).map_err(|_| BAD)?;
            parse_numeric_buffer(kind, text, "legacy array").map_err(|_| BAD)?
        };
        self.skip_cached_range()?;
        Ok(values)
    }

    fn skip_cached_range(&mut self) -> Result<(), FormatError> {
        let rest = self.bytes.trim_ascii_start();
        if !(rest.starts_with(b"METADATA\n") || rest.starts_with(b"METADATA\r\n")) {
            return Ok(());
        }
        self.line()?;
        match self.line()? {
            Some("INFORMATION 0") => Ok(()),
            Some("INFORMATION 1")
                if self.line()? == Some("NAME L2_NORM_RANGE LOCATION vtkDataArray") =>
            {
                let mut data = self.line()?.ok_or(BAD)?.split_ascii_whitespace();
                if data.next() != Some("DATA") || value::<usize>(&mut data)? != 2 {
                    return Err(BAD);
                }
                value::<f64>(&mut data)?;
                value::<f64>(&mut data)?;
                no_extra(&mut data)
            }
            _ => Err(FormatError::Unsupported(
                "unsupported legacy VTK array metadata",
            )),
        }
    }
}

pub(super) fn value<T: std::str::FromStr>(
    words: &mut dyn Iterator<Item = &str>,
) -> Result<T, FormatError> {
    words.next().ok_or(BAD)?.parse().map_err(|_| BAD)
}

pub(super) fn decoded(name: &str) -> Result<String, FormatError> {
    let bytes = name.as_bytes();
    let digit = |at: usize| {
        bytes
            .get(at)
            .and_then(|byte| char::from(*byte).to_digit(16))
            .map(|value| value as u8)
    };
    let mut plain = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match (byte, digit(at + 1), digit(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                plain.push(high * 16 + low);
                at += 3;
            }
            _ => {
                plain.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(plain).map_err(|_| BAD)
}

pub(super) fn no_extra(words: &mut dyn Iterator<Item = &str>) -> Result<(), FormatError> {
    if words.next().is_some() {
        Err(BAD)
    } else {
        Ok(())
    }
}

pub(super) fn dtype(name: Option<&str>) -> Result<VtkDtype, FormatError> {
    Ok(match name.ok_or(BAD)? {
        "char" | "signed_char" => VtkDtype::Int8,
        "unsigned_char" => VtkDtype::UInt8,
        "short" => VtkDtype::Int16,
        "unsigned_short" => VtkDtype::UInt16,
        "int" | "vtktypeint32" | "vtkIdType" | "vtkidtype" => VtkDtype::Int32,
        "unsigned_int" | "vtktypeuint32" => VtkDtype::UInt32,
        "long_long" | "vtktypeint64" => VtkDtype::Int64,
        "unsigned_long_long" | "vtktypeuint64" => VtkDtype::UInt64,
        "float" => VtkDtype::Float32,
        "double" => VtkDtype::Float64,
        _ => {
            return Err(FormatError::Unsupported(
                "unsupported legacy VTK scalar type",
            ));
        }
    })
}

fn points(input: &mut Input<'_>, mesh: &mut Mesh) -> Result<(), FormatError> {
    let mut line = input.line()?.ok_or(BAD)?.split_ascii_whitespace();
    if line.next() != Some("POINTS") {
        return Err(BAD);
    }
    let count = value::<usize>(&mut line)?;
    if count > MAX_POINTS {
        return Err(FormatError::Limit);
    }
    let kind = dtype(line.next())?;
    no_extra(&mut line)?;
    let coordinates = input.array(kind, count * 3)?;
    for offset in (0..coordinates.len()).step_by(3) {
        mesh.point([0, 1, 2].map(|i| coordinates.value_f64(offset + i).unwrap()))?;
    }
    Ok(())
}

fn connectivity(
    input: &mut Input<'_>,
    cells: usize,
    size: usize,
    modern: bool,
) -> Result<(Vec<usize>, Vec<u64>), FormatError> {
    if size > MAX_INDICES || cells > MAX_INDICES {
        return Err(FormatError::Limit);
    }
    if modern {
        let mut offsets_header = input.line()?.ok_or(BAD)?.split_ascii_whitespace();
        if offsets_header.next() != Some("OFFSETS") {
            return Err(BAD);
        }
        let offsets = unsigned(input.array(dtype(offsets_header.next())?, cells)?)?;
        no_extra(&mut offsets_header)?;
        let mut conn_header = input.line()?.ok_or(BAD)?.split_ascii_whitespace();
        if conn_header.next() != Some("CONNECTIVITY")
            || offsets.first() != Some(&0)
            || offsets.last().copied() != Some(size as u64)
        {
            return Err(BAD);
        }
        let indices = unsigned(input.array(dtype(conn_header.next())?, size)?)?;
        no_extra(&mut conn_header)?;
        let endpoints = offsets
            .into_iter()
            .skip(1)
            .map(|offset| usize::try_from(offset).map_err(|_| BAD))
            .collect::<Result<_, _>>()?;
        return Ok((endpoints, indices));
    }
    let records = unsigned(input.array(VtkDtype::Int32, size)?)?;
    let mut indices = Vec::new();
    let mut offsets = Vec::new();
    let mut rest = records.as_slice();
    for _ in 0..cells {
        let (&count, remaining) = rest.split_first().ok_or(BAD)?;
        let (cell, tail) = remaining
            .split_at_checked(usize::try_from(count).map_err(|_| BAD)?)
            .ok_or(BAD)?;
        indices.extend_from_slice(cell);
        offsets.push(indices.len());
        rest = tail;
    }
    if !rest.is_empty() {
        return Err(BAD);
    }
    Ok((offsets, indices))
}

pub(super) fn parse(bytes: &[u8]) -> Result<Mesh, FormatError> {
    let mut input = Input {
        bytes,
        binary: false,
        budget: 24 * 1024 * 1024,
    };
    let version = input
        .line()?
        .ok_or(BAD)?
        .strip_prefix("# vtk DataFile Version ")
        .ok_or(BAD)?;
    let (major, minor) = version.split_once('.').ok_or(BAD)?;
    let major: u32 = major.parse().map_err(|_| BAD)?;
    let minor: u32 = minor.parse().map_err(|_| BAD)?;
    let modern = (major, minor) >= (5, 1);
    if !(1..=5).contains(&major) {
        return Err(FormatError::Unsupported(
            "legacy VTK version outside the supported range",
        ));
    }
    let end = memchr::memchr(b'\n', input.bytes).ok_or(BAD)?;
    input.bytes = &input.bytes[end + 1..];
    input.binary = match input.line()? {
        Some("ASCII") => false,
        Some("BINARY") => true,
        _ => return Err(BAD),
    };
    let mut kind = input.line()?.ok_or(BAD)?.split_ascii_whitespace();
    if kind.next() != Some("DATASET") {
        return Err(BAD);
    }
    let kind = kind.next().ok_or(BAD)?;
    if !matches!(kind, "POLYDATA" | "UNSTRUCTURED_GRID") {
        return Err(FormatError::Unsupported(
            "legacy VTK supports polygonal and unstructured grids",
        ));
    }
    let mut mesh = Mesh::default();
    points(&mut input, &mut mesh)?;
    let mut line = input.line()?;
    if kind == "UNSTRUCTURED_GRID" {
        let mut header = line.ok_or(BAD)?.split_ascii_whitespace();
        if header.next() != Some("CELLS") {
            return Err(BAD);
        }
        let (cells, size) = (value(&mut header)?, value(&mut header)?);
        no_extra(&mut header)?;
        let (offsets, indices) = connectivity(&mut input, cells, size, modern)?;
        let mut header = input.line()?.ok_or(BAD)?.split_ascii_whitespace();
        if header.next() != Some("CELL_TYPES") || value::<usize>(&mut header)? != offsets.len() {
            return Err(BAD);
        }
        no_extra(&mut header)?;
        let types = unsigned(input.array(VtkDtype::Int32, offsets.len())?)?;
        let mut start = 0;
        for (end, kind) in offsets.into_iter().zip(types) {
            mesh.cell(
                kind.try_into().map_err(|_| BAD)?,
                indices.get(start..end).ok_or(BAD)?,
            )?;
            start = end;
        }
        line = input.line()?;
    } else {
        let mut previous = 0;
        while let Some(header) = line {
            let mut words = header.split_ascii_whitespace();
            let order = match words.next() {
                Some("VERTICES") => 1,
                Some("LINES") => 2,
                Some("POLYGONS") => 3,
                Some("TRIANGLE_STRIPS") => {
                    return Err(FormatError::Unsupported(
                        "legacy VTK triangle strips are unsupported",
                    ));
                }
                _ => break,
            };
            if order <= previous {
                return Err(FormatError::Unsupported(
                    "legacy VTK polygon sections must be in canonical order",
                ));
            }
            previous = order;
            let (cells, size) = (value(&mut words)?, value(&mut words)?);
            no_extra(&mut words)?;
            let (offsets, indices) = connectivity(&mut input, cells, size, modern)?;
            let mut start = 0;
            for end in offsets {
                let cell = indices.get(start..end).ok_or(BAD)?;
                match order {
                    1 => mesh.cell(1, cell)?,
                    2 => mesh.cell(if cell.len() == 2 { 3 } else { 4 }, cell)?,
                    _ => mesh.face(cell)?,
                }
                start = end;
            }
            line = input.line()?;
        }
    }
    fields(&mut input, &mut mesh, line)?;
    Ok(mesh)
}

fn fields<'a>(
    input: &mut Input<'a>,
    mesh: &mut Mesh,
    mut line: Option<&'a str>,
) -> Result<(), FormatError> {
    let mut association = None;
    let mut count = 0;
    while let Some(header) = line {
        let mut words = header.split_ascii_whitespace();
        match words.next() {
            Some(tag @ ("POINT_DATA" | "CELL_DATA")) => {
                let (selected, size) = if tag == "POINT_DATA" {
                    (Association::Point, mesh.points.len())
                } else {
                    (Association::Cell, mesh.types.len())
                };
                count = value(&mut words)?;
                if count != size {
                    return Err(BAD);
                }
                association = Some(selected);
            }
            Some("FIELD") => {
                let association = association.ok_or(FormatError::Unsupported(
                    "legacy dataset field metadata is unsupported",
                ))?;
                words.next().ok_or(BAD)?;
                let fields = value::<usize>(&mut words)?;
                if fields > 256_usize.saturating_sub(mesh.fields.len()) {
                    return Err(FormatError::Limit);
                }
                for _ in 0..fields {
                    let mut array = input.line()?.ok_or(BAD)?.split_ascii_whitespace();
                    let name = array.next().ok_or(BAD)?;
                    let components: usize = value(&mut array)?;
                    let tuples = value::<usize>(&mut array)?;
                    let kind = dtype(array.next())?;
                    no_extra(&mut array)?;
                    if tuples != count || components == 0 {
                        return Err(BAD);
                    }
                    let values = input.array(
                        kind,
                        components.checked_mul(tuples).ok_or(FormatError::Limit)?,
                    )?;
                    mesh.fields.push(Field {
                        name: decoded(name)?,
                        association,
                        components,
                        values,
                    });
                }
            }
            Some(tag @ ("SCALARS" | "VECTORS" | "NORMALS" | "TENSORS")) => {
                if mesh.fields.len() >= 256 {
                    return Err(FormatError::Limit);
                }
                let association = association.ok_or(BAD)?;
                let name = words.next().ok_or(BAD)?;
                let kind = dtype(words.next())?;
                let components: usize = match tag {
                    "SCALARS" => {
                        let components = words
                            .next()
                            .map_or(Ok(1), |count| count.parse().map_err(|_| BAD))?;
                        if input.line()? != Some("LOOKUP_TABLE default") {
                            return Err(FormatError::Unsupported(
                                "legacy VTK custom lookup tables are unsupported",
                            ));
                        }
                        components
                    }
                    "TENSORS" => 9,
                    _ => 3,
                };
                if components == 0 {
                    return Err(BAD);
                }
                let values = input.array(
                    kind,
                    components.checked_mul(count).ok_or(FormatError::Limit)?,
                )?;
                mesh.fields.push(Field {
                    name: decoded(name)?,
                    association,
                    components,
                    values,
                });
            }
            _ => {
                return Err(FormatError::Unsupported(
                    "unsupported legacy VTK attribute section",
                ));
            }
        }
        no_extra(&mut words)?;
        line = input.line()?;
    }
    Ok(())
}
