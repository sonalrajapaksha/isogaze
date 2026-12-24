use std::collections::BTreeMap;

use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};

use crate::{Association, Field, NumericBuffer, VtkDtype, vtk_xml::parse_numeric_buffer};

use super::{
    Format, FormatError, MAX_INDICES, MAX_POINTS, Mesh,
    xml_payload::{Compression, Encoding, base64, binary, debit, dtype, unsigned, width},
};

const INVALID: FormatError = FormatError::Malformed("invalid VTK XML structure");
const SHAPE: FormatError = FormatError::Malformed("VTK XML array size does not match the mesh");
const ARRAY_LIMIT: usize = 256;
const GRID_LIMIT: usize = 500_000;

pub(super) type Attributes = BTreeMap<String, String>;

pub(super) struct Array<'a> {
    pub(super) name: String,
    pub(super) parent: String,
    pub(super) dtype: VtkDtype,
    pub(super) components: usize,
    pub(super) tuples: Option<usize>,
    pub(super) storage: Storage<'a>,
}

pub(super) enum Storage<'a> {
    Ascii(&'a [u8]),
    Inline(&'a [u8]),
    Appended(usize),
}

struct Appended<'a> {
    bytes: &'a [u8],
    raw: bool,
}

pub(super) struct Document<'a> {
    pub(super) encoding: Encoding,
    grid: Attributes,
    pub(super) piece: Attributes,
    pub(super) arrays: Vec<Array<'a>>,
    appended: Option<Appended<'a>>,
}

fn attrs(tag: &BytesStart<'_>, reader: &Reader<&[u8]>) -> Result<Attributes, FormatError> {
    let mut map = Attributes::new();
    for attribute in tag.attributes() {
        let attribute = attribute.map_err(|_| INVALID)?;
        if map.len() == 32 || attribute.value.len() > 4096 {
            return Err(FormatError::Limit);
        }
        let key = std::str::from_utf8(attribute.key.as_ref()).map_err(|_| INVALID)?;
        let value = attribute
            .decode_and_unescape_value(reader.decoder())
            .map_err(|_| INVALID)?;
        map.insert(key.into(), value.into_owned());
    }
    Ok(map)
}

fn attr<'a>(attrs: &'a Attributes, key: &str) -> Result<&'a str, FormatError> {
    attrs.get(key).map(String::as_str).ok_or(INVALID)
}

pub(super) fn read_document<'a>(
    input: &'a [u8],
    expected: &str,
) -> Result<Document<'a>, FormatError> {
    let mut reader = Reader::from_reader(input);
    let mut stack: Vec<String> = Vec::new();
    let mut encoding = None;
    let mut grid = None;
    let mut piece = None;
    let mut arrays = Vec::new();
    let mut appended = None;
    let mut current_array = None;
    let mut closed = false;
    loop {
        let event = reader.read_event().map_err(|_| INVALID)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.local_name();
                let name = std::str::from_utf8(name.as_ref()).map_err(|_| INVALID)?;
                match (stack.len(), stack.last().map(String::as_str), name) {
                    (0, _, "VTKFile") if encoding.is_none() && !empty => {
                        let values = attrs(&tag, &reader)?;
                        if attr(&values, "type")? != expected {
                            return Err(FormatError::Unsupported(
                                "VTK XML dataset type does not match its extension",
                            ));
                        }
                        let big = match attr(&values, "byte_order")? {
                            "LittleEndian" => false,
                            "BigEndian" => true,
                            _ => return Err(INVALID),
                        };
                        let wide = match values.get("header_type").map(String::as_str) {
                            None | Some("UInt32") => false,
                            Some("UInt64") => true,
                            _ => return Err(INVALID),
                        };
                        let compression = match values.get("compressor").map(String::as_str) {
                            None | Some("") => Compression::None,
                            Some("vtkZLibDataCompressor") => Compression::Zlib,
                            Some("vtkLZ4DataCompressor") => Compression::Lz4,
                            _ => {
                                return Err(FormatError::Unsupported(
                                    "VTK XML supports zlib and LZ4 compression",
                                ));
                            }
                        };
                        encoding = Some(Encoding {
                            big,
                            wide,
                            compression,
                        });
                    }
                    (1, Some("VTKFile"), tag_name)
                        if tag_name == expected && grid.is_none() && !empty =>
                    {
                        grid = Some(attrs(&tag, &reader)?);
                    }
                    (2, Some(parent), "Piece") if parent == expected => {
                        if piece.is_some() {
                            return Err(FormatError::Unsupported(
                                "serial VTK XML requires one Piece",
                            ));
                        }
                        piece = Some(attrs(&tag, &reader)?);
                    }
                    (2, Some(parent), "FieldData") if parent == expected => {}
                    (
                        3,
                        Some("Piece"),
                        "Points" | "Cells" | "Coordinates" | "Verts" | "Lines" | "Strips" | "Polys"
                        | "PointData" | "CellData",
                    ) => {}
                    (3, Some("FieldData"), "DataArray") => {
                        return Err(FormatError::Unsupported(
                            "VTK dataset field data is unsupported",
                        ));
                    }
                    (4, Some(parent), "DataArray") => {
                        if arrays.len() == ARRAY_LIMIT {
                            return Err(FormatError::Limit);
                        }
                        let mut values = attrs(&tag, &reader)?;
                        let storage = match values.get("format").map(String::as_str) {
                            Some("ascii") | None => Storage::Ascii(&[]),
                            Some("binary") => Storage::Inline(&[]),
                            Some("appended") => Storage::Appended(
                                attr(&values, "offset")?.parse().map_err(|_| INVALID)?,
                            ),
                            _ => {
                                return Err(FormatError::Unsupported(
                                    "unknown VTK XML array encoding",
                                ));
                            }
                        };
                        let array = Array {
                            name: values.remove("Name").unwrap_or_default(),
                            parent: parent.into(),
                            dtype: dtype(attr(&values, "type")?)?,
                            components: values
                                .get("NumberOfComponents")
                                .map_or(Ok(1), |v| v.parse().map_err(|_| INVALID))?,
                            tuples: values
                                .get("NumberOfTuples")
                                .map(|v| v.parse().map_err(|_| INVALID))
                                .transpose()?,
                            storage,
                        };
                        if array.components == 0 {
                            return Err(SHAPE);
                        }
                        if empty {
                            arrays.push(array);
                        } else {
                            current_array = Some(array);
                        }
                    }
                    (5, Some("DataArray"), "InformationKey") => {}
                    (6, Some("InformationKey"), "Value") => {}
                    (1, Some("VTKFile"), "AppendedData") if piece.is_some() && !empty => {
                        let values = attrs(&tag, &reader)?;
                        let raw = match attr(&values, "encoding")? {
                            "raw" => true,
                            "base64" => false,
                            _ => return Err(INVALID),
                        };
                        let remainder = &input[reader.buffer_position() as usize..];
                        let head = remainder
                            .trim_ascii_start()
                            .strip_prefix(b"_")
                            .ok_or(INVALID)?;
                        let end = memchr::memmem::rfind(head, b"</AppendedData>").ok_or(INVALID)?;
                        if head[end + b"</AppendedData>".len()..].trim_ascii() != b"</VTKFile>" {
                            return Err(INVALID);
                        }
                        appended = Some(Appended {
                            bytes: &head[..end],
                            raw,
                        });
                        closed = true;
                        break;
                    }
                    _ => return Err(INVALID),
                }
                if !empty {
                    stack.push(name.into());
                }
            }
            Event::End(_) => match stack.pop().as_deref() {
                Some("DataArray") => arrays.push(current_array.take().ok_or(INVALID)?),
                Some("VTKFile") => closed = true,
                Some(_) => {}
                None => return Err(INVALID),
            },
            Event::Text(_)
                if matches!(
                    stack.last().map(String::as_str),
                    Some("InformationKey" | "Value")
                ) => {}
            Event::Text(text) if current_array.is_some() => {
                let data = text.into_inner();
                let std::borrow::Cow::Borrowed(bytes) = data else {
                    return Err(INVALID);
                };
                let array = current_array.as_mut().ok_or(INVALID)?;
                match &mut array.storage {
                    Storage::Ascii(body) | Storage::Inline(body) if body.is_empty() => {
                        *body = bytes
                    }
                    _ if bytes.trim_ascii().is_empty() => {}
                    _ => return Err(INVALID),
                }
            }
            Event::Text(text) if text.trim_ascii().is_empty() => {}
            Event::Decl(_) if encoding.is_none() => {}
            Event::Comment(_) if current_array.is_none() => {}
            Event::Eof => break,
            _ => return Err(INVALID),
        }
    }
    if !closed || (!stack.is_empty() && appended.is_none()) {
        return Err(INVALID);
    }
    Ok(Document {
        encoding: encoding.ok_or(INVALID)?,
        grid: grid.ok_or(INVALID)?,
        piece: piece.ok_or(INVALID)?,
        arrays,
        appended,
    })
}

struct Arrays<'a> {
    document: &'a Document<'a>,
    budget: usize,
}

impl Arrays<'_> {
    fn decode(&mut self, array: &Array<'_>) -> Result<NumericBuffer, FormatError> {
        let values = match array.storage {
            Storage::Ascii(bytes) => {
                let text = std::str::from_utf8(bytes).map_err(|_| INVALID)?;
                let count = text.split_whitespace().count();
                debit(
                    &mut self.budget,
                    count
                        .checked_mul(width(array.dtype))
                        .ok_or(FormatError::Limit)?,
                )?;
                parse_numeric_buffer(array.dtype, text, &array.name)
                    .map_err(|_| FormatError::Malformed("invalid VTK XML numeric token"))?
            }
            Storage::Inline(bytes) => {
                let data = base64(bytes)?;
                let payload = self.document.encoding.unpack(&data, &mut self.budget)?;
                binary(array.dtype, &payload, self.document.encoding.big)?
            }
            Storage::Appended(offset) => {
                let appended = self.document.appended.as_ref().ok_or(INVALID)?;
                let limit = self
                    .document
                    .arrays
                    .iter()
                    .filter_map(|a| match a.storage {
                        Storage::Appended(next) if next > offset => Some(next),
                        _ => None,
                    })
                    .min()
                    .unwrap_or(appended.bytes.len());
                let bytes = appended.bytes.get(offset..limit).ok_or(INVALID)?;
                let encoded;
                let data = if appended.raw {
                    bytes
                } else {
                    encoded = base64(bytes)?;
                    &encoded
                };
                let payload = self.document.encoding.unpack(data, &mut self.budget)?;
                binary(array.dtype, &payload, self.document.encoding.big)?
            }
        };
        if !values.len().is_multiple_of(array.components)
            || array
                .tuples
                .is_some_and(|n| n != values.len() / array.components)
        {
            return Err(SHAPE);
        }
        Ok(values)
    }

    fn indices(&mut self, parent: &str, name: &str) -> Result<Vec<u64>, FormatError> {
        let mut found = self
            .document
            .arrays
            .iter()
            .filter(|a| a.parent == parent && a.name == name);
        let array = found.next().ok_or(INVALID)?;
        if found.next().is_some() || array.components != 1 {
            return Err(INVALID);
        }
        let values = self.decode(array)?;
        if values.len() > MAX_INDICES {
            return Err(FormatError::Limit);
        }
        unsigned(values)
    }

    fn points(&mut self, mesh: &mut Mesh, count: usize) -> Result<(), FormatError> {
        let mut arrays = self.document.arrays.iter().filter(|a| a.parent == "Points");
        let array = arrays.next().ok_or(INVALID)?;
        if arrays.next().is_some() || array.components != 3 {
            return Err(SHAPE);
        }
        let values = self.decode(array)?;
        if count > MAX_POINTS || values.len() / 3 != count {
            return Err(SHAPE);
        }
        for index in (0..values.len()).step_by(3) {
            mesh.point([0, 1, 2].map(|axis| values.value_f64(index + axis).unwrap()))?;
        }
        Ok(())
    }

    fn cells(&mut self, mesh: &mut Mesh, parent: &str, expected: usize) -> Result<(), FormatError> {
        let types = if parent == "Cells" {
            Some(self.indices(parent, "types")?)
        } else {
            None
        };
        let offsets = self.indices(parent, "offsets")?;
        let indices = self.indices(parent, "connectivity")?;
        if offsets.len() != expected || types.as_ref().is_some_and(|types| types.len() != expected)
        {
            return Err(SHAPE);
        }
        let mut start = 0;
        for (index, end) in offsets.into_iter().enumerate() {
            let end = usize::try_from(end).map_err(|_| SHAPE)?;
            let cell = indices
                .get(start..end)
                .filter(|cell| !cell.is_empty())
                .ok_or(SHAPE)?;
            match (parent, &types) {
                ("Cells", Some(types)) => {
                    mesh.cell(types[index].try_into().map_err(|_| SHAPE)?, cell)?
                }
                ("Polys", None) => mesh.face(cell)?,
                ("Verts", None) => mesh.cell(1, cell)?,
                ("Lines", None) => mesh.cell(if cell.len() == 2 { 3 } else { 4 }, cell)?,
                _ => return Err(INVALID),
            }
            start = end;
        }
        if start != indices.len() {
            return Err(SHAPE);
        }
        Ok(())
    }
}

fn dimensions(extent: &str) -> Result<[usize; 3], FormatError> {
    let [x0, x1, y0, y1, z0, z1] = tuple::<i64, 6>(extent)?;
    let mut dimensions = [0; 3];
    for (axis, (lo, hi)) in [(x0, x1), (y0, y1), (z0, z1)].into_iter().enumerate() {
        dimensions[axis] = hi
            .checked_sub(lo)
            .and_then(|size| size.checked_add(1))
            .and_then(|size| usize::try_from(size).ok())
            .filter(|&size| (1..=GRID_LIMIT).contains(&size))
            .ok_or(FormatError::Limit)?;
    }
    Ok(dimensions)
}

fn tuple<T: std::str::FromStr, const N: usize>(input: &str) -> Result<[T; N], FormatError> {
    input
        .split_ascii_whitespace()
        .take(N + 1)
        .map(|item| item.parse::<T>().map_err(|_| INVALID))
        .collect::<Result<Vec<_>, _>>()?
        .try_into()
        .map_err(|_| INVALID)
}

pub(super) fn grid_cells(mesh: &mut Mesh, dimensions: [usize; 3]) -> Result<(), FormatError> {
    let [nx, ny, nz] = dimensions.map(|n| n.saturating_sub(1).max(1));
    let axes: Vec<_> = dimensions
        .into_iter()
        .zip([1, dimensions[0], dimensions[0] * dimensions[1]])
        .filter_map(|(count, stride)| (count > 1).then_some(stride as u64))
        .collect();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let p = (x + dimensions[0] * (y + z * dimensions[1])) as u64;
                match axes.as_slice() {
                    [] => mesh.cell(1, &[p])?,
                    &[a] => mesh.cell(3, &[p, p + a])?,
                    &[a, b] => mesh.cell(9, &[p, p + a, p + a + b, p + b])?,
                    &[a, b, c] => mesh.cell(
                        12,
                        &[
                            p,
                            p + a,
                            p + a + b,
                            p + b,
                            p + c,
                            p + a + c,
                            p + a + b + c,
                            p + b + c,
                        ],
                    )?,
                    _ => unreachable!(),
                }
            }
        }
    }
    Ok(())
}

fn structured(mesh: &mut Mesh, arrays: &mut Arrays<'_>, format: Format) -> Result<(), FormatError> {
    let extent = attr(&arrays.document.piece, "Extent")?;
    let dimensions = dimensions(extent)?;
    let count = dimensions
        .into_iter()
        .try_fold(1_usize, |n, d| n.checked_mul(d))
        .filter(|&n| n <= MAX_POINTS)
        .ok_or(FormatError::Limit)?;
    if format == Format::Vts {
        arrays.points(mesh, count)?;
    } else {
        let mut coordinates: [Vec<f64>; 3] = Default::default();
        if format == Format::Vti {
            let [x, _, y, _, z, _] = tuple::<i64, 6>(extent)?;
            let origin = tuple::<f64, 3>(attr(&arrays.document.grid, "Origin")?)?;
            let spacing = tuple::<f64, 3>(attr(&arrays.document.grid, "Spacing")?)?;
            let identity = [1., 0., 0., 0., 1., 0., 0., 0., 1.];
            let direction = arrays
                .document
                .grid
                .get("Direction")
                .map_or(Ok(identity), |direction| tuple(direction))?;
            for axis in 0..3 {
                coordinates[axis] = (0..dimensions[axis])
                    .map(|index| (index as f64 + [x, y, z][axis] as f64) * spacing[axis])
                    .collect();
            }
            for &z in &coordinates[2] {
                for &y in &coordinates[1] {
                    for &x in &coordinates[0] {
                        mesh.point(std::array::from_fn(|axis| {
                            origin[axis]
                                + direction[axis * 3] * x
                                + direction[axis * 3 + 1] * y
                                + direction[axis * 3 + 2] * z
                        }))?;
                    }
                }
            }
        } else {
            let mut source = arrays
                .document
                .arrays
                .iter()
                .filter(|a| a.parent == "Coordinates");
            for (axis, series) in coordinates.iter_mut().enumerate() {
                let array = source.next().ok_or(INVALID)?;
                let values = arrays.decode(array)?;
                if array.components != 1 || values.len() != dimensions[axis] {
                    return Err(SHAPE);
                }
                *series = (0..values.len())
                    .map(|index| values.value_f64(index).unwrap())
                    .collect();
            }
            if source.next().is_some() {
                return Err(INVALID);
            }
            for &z in &coordinates[2] {
                for &y in &coordinates[1] {
                    for &x in &coordinates[0] {
                        mesh.point([x, y, z])?;
                    }
                }
            }
        }
    }
    grid_cells(mesh, dimensions)
}

pub(super) fn parse(input: &[u8], format: Format) -> Result<Mesh, FormatError> {
    let grid = match format {
        Format::Vtu => "UnstructuredGrid",
        Format::Vtp => "PolyData",
        Format::Vti => "ImageData",
        Format::Vtr => "RectilinearGrid",
        Format::Vts => "StructuredGrid",
        _ => return Err(INVALID),
    };
    let document = read_document(input, grid)?;
    let count = |key| {
        attr(&document.piece, key)?
            .parse::<usize>()
            .map_err(|_| INVALID)
    };
    let mut mesh = Mesh::default();
    let mut arrays = Arrays {
        document: &document,
        budget: 32 * 1024 * 1024,
    };
    match format {
        Format::Vtu => {
            arrays.points(&mut mesh, count("NumberOfPoints")?)?;
            arrays.cells(&mut mesh, "Cells", count("NumberOfCells")?)?;
        }
        Format::Vtp => {
            arrays.points(&mut mesh, count("NumberOfPoints")?)?;
            if count("NumberOfStrips")? != 0 {
                return Err(FormatError::Unsupported(
                    "VTK triangle strips are unsupported",
                ));
            }
            for (parent, key) in [
                ("Verts", "NumberOfVerts"),
                ("Lines", "NumberOfLines"),
                ("Polys", "NumberOfPolys"),
            ] {
                let count = count(key)?;
                if count > 0 || document.arrays.iter().any(|array| array.parent == parent) {
                    arrays.cells(&mut mesh, parent, count)?;
                }
            }
        }
        _ => structured(&mut mesh, &mut arrays, format)?,
    }
    for array in &document.arrays {
        if let Some(association) = match array.parent.as_str() {
            "PointData" => Some(Association::Point),
            "CellData" => Some(Association::Cell),
            _ => None,
        } {
            mesh.fields.push(Field {
                name: array.name.clone(),
                association,
                components: array.components,
                values: arrays.decode(array)?,
            });
        }
    }
    Ok(mesh)
}
