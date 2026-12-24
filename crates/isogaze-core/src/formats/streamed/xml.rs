use std::{
    io::{BufRead, Read, Seek, SeekFrom},
    ops::Range,
};

use quick_xml::{Writer, events::Event};

use crate::{Association, bounded_xml::BoundedXml};

use super::{
    Array, BAD, CellTypes, Cells, Connectivity, FieldPlan, FormatError, MeshPlan, Source,
    payload::Payload,
};
use crate::formats::xml::{Storage, read_document};

const METADATA_LIMIT: usize = 2 * 1024 * 1024;
const ARRAY_LIMIT: usize = 256;
const TRAILER_LIMIT: usize = 64 * 1024;

struct Index {
    document: Vec<u8>,
    inline: Vec<Range<u64>>,
    appended: Option<(Range<u64>, bool)>,
}

fn skip_until(
    file: &mut (impl BufRead + Seek),
    limit: u64,
    token: &crate::graph::CancellationToken,
    stop: impl Fn(u8) -> bool,
) -> Result<Range<u64>, FormatError> {
    let start = file.stream_position()?;
    let mut end = start;
    loop {
        crate::admission::ProductBudgets::check_cancelled(token)?;
        let bytes = file.fill_buf()?;
        let remaining = usize::try_from(limit.saturating_sub(end)).unwrap_or(usize::MAX);
        let bytes = &bytes[..bytes.len().min(remaining)];
        let found = bytes.iter().copied().position(&stop);
        let size = found.unwrap_or(bytes.len());
        file.consume(size);
        end += size as u64;
        if found.is_some() {
            return Ok(start..end);
        }
        if size == 0 {
            return Err(BAD);
        }
    }
}

fn read_index(source: &mut Source<'_>) -> Result<Index, FormatError> {
    let mut reader = BoundedXml::new(&mut source.file);
    let mut writer = Writer::new(Vec::new());
    let mut buffer = Vec::new();
    let mut inline = Vec::new();
    let appended = loop {
        crate::admission::ProductBudgets::check_cancelled(source.token)?;
        buffer.clear();
        let event = reader.read_event_into(&mut buffer).map_err(|_| BAD)?;
        if matches!(event, Event::Eof) {
            break None;
        }
        if let Event::Start(tag) = &event
            && tag.local_name().as_ref() == b"AppendedData"
        {
            let encoded = tag
                .attributes()
                .find_map(|attribute| {
                    let attribute = attribute.ok()?;
                    (attribute.key.as_ref() == b"encoding").then_some(attribute.value)
                })
                .ok_or(BAD)?;
            let encoded = match encoded.as_ref() {
                b"raw" => false,
                b"base64" => true,
                _ => return Err(BAD),
            };
            writer.write_event(event.borrow())?;
            let file = reader.input_mut();
            skip_until(file, source.len, source.token, |byte| {
                !byte.is_ascii_whitespace()
            })?;
            let mut marker = [0; 1];
            file.read_exact(&mut marker)?;
            if marker != [b'_'] {
                return Err(BAD);
            }
            let start = file.stream_position()?;
            let trailer_start = source.len.saturating_sub(TRAILER_LIMIT as u64).max(start);
            let mut trailer = vec![0; (source.len - trailer_start) as usize];
            file.seek(SeekFrom::Start(trailer_start))?;
            file.read_exact(&mut trailer)?;
            let close = b"</AppendedData>";
            let last = memchr::memmem::rfind(&trailer, close).ok_or(BAD)?;
            if trailer[last + close.len()..].trim_ascii() != b"</VTKFile>" {
                return Err(BAD);
            }
            writer
                .get_mut()
                .extend_from_slice(b"_</AppendedData></VTKFile>");
            break Some((start..trailer_start + last as u64, encoded));
        }
        let array = match &event {
            Event::Start(tag) if tag.local_name().as_ref() == b"DataArray" => Some(true),
            Event::Empty(tag) if tag.local_name().as_ref() == b"DataArray" => Some(false),
            _ => None,
        };
        writer.write_event(event)?;
        if writer.get_ref().len() > METADATA_LIMIT {
            return Err(FormatError::Limit);
        }
        if let Some(has_body) = array {
            if inline.len() == ARRAY_LIMIT {
                return Err(FormatError::Limit);
            }
            let file = reader.input_mut();
            inline.push(if has_body {
                skip_until(file, source.len, source.token, |byte| byte == b'<')?
            } else {
                let start = file.stream_position()?;
                start..start
            });
        }
    };
    Ok(Index {
        document: writer.into_inner(),
        inline,
        appended,
    })
}

pub(super) fn plan(source: &mut Source<'_>) -> Result<Option<MeshPlan>, FormatError> {
    let index = read_index(source)?;
    let document = read_document(&index.document, "UnstructuredGrid")?;
    if document.arrays.len() != index.inline.len() {
        return Err(BAD);
    }
    if document
        .arrays
        .iter()
        .all(|array| matches!(array.storage, Storage::Ascii(_)))
    {
        return Ok(None);
    }
    let encoding = document.encoding;
    let count = |key| {
        document
            .piece
            .get(key)
            .ok_or(BAD)?
            .parse::<usize>()
            .map_err(|_| BAD)
    };
    let points = count("NumberOfPoints")?;
    let cells = count("NumberOfCells")?;
    let mut offsets = document
        .arrays
        .iter()
        .filter_map(|array| {
            if let Storage::Appended(offset) = array.storage {
                Some(offset as u64)
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    offsets.sort_unstable();
    if offsets.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(BAD);
    }
    let (mut coordinate_array, mut cell_types, mut cell_offsets, mut connectivity) =
        (None, None, None, None);
    let mut fields = Vec::new();
    for (metadata, inline) in document.arrays.into_iter().zip(index.inline) {
        let payload = match metadata.storage {
            Storage::Inline(_) => Payload::Vtu {
                range: inline,
                encoding,
                base64: true,
            },
            Storage::Appended(offset) => {
                let (block, base64) = index.appended.as_ref().ok_or(BAD)?;
                let offset = offset as u64;
                let found = offsets.binary_search(&offset).map_err(|_| BAD)?;
                let start = block.start.checked_add(offset).ok_or(BAD)?;
                let end = offsets.get(found + 1).map_or(Ok(block.end), |next| {
                    block.start.checked_add(*next).ok_or(BAD)
                })?;
                if start >= end || end > block.end {
                    return Err(BAD);
                }
                Payload::Vtu {
                    range: start..end,
                    encoding,
                    base64: *base64,
                }
            }
            Storage::Ascii(_) => Payload::Ascii(inline),
        };
        let observed = payload.count(source, metadata.dtype)?;
        if !observed.is_multiple_of(metadata.components)
            || metadata
                .tuples
                .is_some_and(|tuples| tuples != observed / metadata.components)
        {
            return Err(BAD);
        }
        let array = Array {
            payload,
            dtype: metadata.dtype,
            count: observed,
        };
        let slot = match (metadata.parent.as_str(), metadata.name.as_str()) {
            ("Points", _)
                if metadata.components == 3 && observed == points.checked_mul(3).ok_or(BAD)? =>
            {
                &mut coordinate_array
            }
            ("Cells", "types") if metadata.components == 1 && observed == cells => &mut cell_types,
            ("Cells", "offsets") if metadata.components == 1 && observed == cells => {
                &mut cell_offsets
            }
            ("Cells", "connectivity") if metadata.components == 1 && observed >= cells => {
                &mut connectivity
            }
            (parent @ ("PointData" | "CellData"), _) => {
                let (association, tuples) = if parent == "PointData" {
                    (Association::Point, points)
                } else {
                    (Association::Cell, cells)
                };
                if observed != tuples.checked_mul(metadata.components).ok_or(BAD)? {
                    return Err(BAD);
                }
                fields.push(FieldPlan {
                    association,
                    name: metadata.name,
                    components: metadata.components,
                    array,
                });
                continue;
            }
            _ => return Err(BAD),
        };
        if slot.replace(array).is_some() {
            return Err(BAD);
        }
    }
    Ok(Some(MeshPlan {
        points: coordinate_array.ok_or(BAD)?,
        cells: vec![Cells {
            types: CellTypes::Explicit(cell_types.ok_or(BAD)?),
            count: cells,
            connectivity: Connectivity::Separate {
                offsets: cell_offsets.ok_or(BAD)?,
                indices: connectivity.ok_or(BAD)?,
                zero_offset: false,
            },
        }],
        fields,
    }))
}
