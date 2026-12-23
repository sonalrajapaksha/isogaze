use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use quick_xml::{Reader, events::Event};

use crate::{
    Association, Dataset, Field, NumericBuffer,
    partition::{GLOBAL_POINT_ID, join, owned_vtk_cells, vtk_global_ids},
};

use super::{Format, FormatError, INPUT_LIMIT, Mesh, dataset, read_bounded, read_mesh_bytes};

const INVALID: FormatError = FormatError::Malformed("invalid VTK parallel manifest");
const MAX_PIECES: usize = 128;
const MAX_PARTITION_BYTES: usize = 24 * 1024 * 1024;

fn manifest(
    path: &Path,
    format: Format,
) -> Result<(Manifest, Format, usize, Vec<PathBuf>), FormatError> {
    let (kind, child) = match format {
        Format::Pvtu => ("PUnstructuredGrid", Format::Vtu),
        Format::Pvtp => ("PPolyData", Format::Vtp),
        Format::Pvti => ("PImageData", Format::Vti),
        Format::Pvtr => ("PRectilinearGrid", Format::Vtr),
        Format::Pvts => ("PStructuredGrid", Format::Vts),
        _ => return Err(INVALID),
    };
    let source = path.canonicalize()?;
    let root = source.parent().ok_or(INVALID)?;
    let input = read_bounded(&source, INPUT_LIMIT)?;
    let manifest = sources(&input, kind)?;
    let mut seen = HashSet::new();
    let paths = manifest
        .names
        .iter()
        .map(|reference| {
            if reference.contains(['\\', ':'])
                || Path::new(reference)
                    .components()
                    .any(|part| !matches!(part, Component::Normal(_)))
            {
                return Err(FormatError::Malformed(
                    "VTK piece path must be relative and local",
                ));
            }
            let path = root.join(reference).canonicalize()?;
            if !path.starts_with(root)
                || Format::detect(&path) != Some(child)
                || !seen.insert(path.clone())
            {
                return Err(FormatError::Malformed(
                    "VTK piece escapes the manifest directory, has the wrong type or is repeated",
                ));
            }
            Ok(path)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((manifest, child, input.len(), paths))
}

pub(super) fn paths(path: &Path, format: Format) -> Result<Vec<PathBuf>, FormatError> {
    manifest(path, format).map(|(_, _, _, paths)| paths)
}

pub(super) fn read(path: &Path, format: Format, generation: u64) -> Result<Dataset, FormatError> {
    let (manifest, child, input_len, paths) = manifest(path, format)?;
    let mut remaining_bytes = INPUT_LIMIT
        .checked_sub(input_len)
        .ok_or(FormatError::Limit)?;
    let mut decoded = 0_usize;
    let mut partitions = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = read_bounded(&path, remaining_bytes)?;
        remaining_bytes -= bytes.len();
        let dataset = read_mesh_bytes(&bytes, child, generation)?;
        let bytes = dataset.points.len() * 24
            + dataset.cells.types.len() * 9
            + dataset.cells.connectivity.len() * 8
            + dataset
                .fields
                .iter()
                .map(|field| field.values.len() * super::xml_payload::width(field.values.dtype()))
                .sum::<usize>();
        decoded = decoded
            .checked_add(bytes)
            .filter(|&n| n <= MAX_PARTITION_BYTES)
            .ok_or(FormatError::Limit)?;
        partitions.push(vtk_global_ids(
            owned_vtk_cells(dataset, manifest.ghost_level > 0)?,
            manifest.global_ids.as_deref(),
        )?);
    }
    if partitions
        .iter()
        .any(|part| part.field(Association::Point, GLOBAL_POINT_ID).is_some())
    {
        return join(&partitions, generation).map_err(Into::into);
    }
    dataset(concatenate(&partitions)?, generation)
}

struct Manifest {
    names: Vec<String>,
    ghost_level: u32,
    global_ids: Option<String>,
}

fn sources(input: &[u8], expected: &str) -> Result<Manifest, FormatError> {
    let mut reader = Reader::from_reader(input);
    let mut stack: Vec<String> = Vec::new();
    let mut root_seen = false;
    let mut grid_seen = false;
    let mut names = Vec::new();
    let mut ghost_level = 0;
    let mut global_ids = None;
    loop {
        let event = reader.read_event().map_err(|_| INVALID)?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let name = tag.name();
                let name = std::str::from_utf8(name.as_ref()).map_err(|_| INVALID)?;
                let attribute = |name: &str| -> Result<Option<String>, FormatError> {
                    tag.try_get_attribute(name)
                        .map_err(|_| INVALID)?
                        .map(|value| {
                            if value.value.len() > 4096 {
                                return Err(FormatError::Limit);
                            }
                            value
                                .decode_and_unescape_value(reader.decoder())
                                .map(|v| v.into_owned())
                                .map_err(|_| INVALID)
                        })
                        .transpose()
                };
                match (stack.len(), stack.last().map(String::as_str), name) {
                    (0, _, "VTKFile")
                        if !root_seen
                            && !empty
                            && attribute("type")?.as_deref() == Some(expected) =>
                    {
                        root_seen = true;
                    }
                    (1, Some("VTKFile"), name) if name == expected && !grid_seen && !empty => {
                        grid_seen = true;
                        if let Some(level) = attribute("GhostLevel")? {
                            ghost_level = level.parse::<u32>().map_err(|_| INVALID)?;
                        }
                    }
                    (2, Some(parent), "Piece") if parent == expected => {
                        if names.len() == MAX_PIECES {
                            return Err(FormatError::Limit);
                        }
                        names.push(attribute("Source")?.ok_or(INVALID)?);
                    }
                    (2, Some(parent), "PPointData") if parent == expected => {
                        global_ids = attribute("GlobalIds")?;
                    }
                    (2, Some(parent), "PCellData" | "PPoints" | "PCoordinates")
                        if parent == expected => {}
                    (
                        3,
                        Some("PPointData" | "PCellData" | "PPoints" | "PCoordinates"),
                        "PDataArray",
                    ) => {}
                    _ => return Err(INVALID),
                }
                if !empty {
                    stack.push(name.into());
                }
            }
            Event::End(_) => {
                stack.pop().ok_or(INVALID)?;
            }
            Event::Decl(_) if !root_seen => {}
            Event::Comment(_) => {}
            Event::Text(text) if text.trim_ascii().is_empty() => {}
            Event::Eof => break,
            _ => return Err(INVALID),
        }
    }
    if !stack.is_empty() || names.is_empty() {
        return Err(INVALID);
    }
    Ok(Manifest {
        names,
        ghost_level,
        global_ids,
    })
}

fn concatenate(partitions: &[Dataset]) -> Result<Mesh, FormatError> {
    let mut mesh = Mesh::default();
    let first = partitions.first().ok_or(INVALID)?;
    if partitions
        .iter()
        .any(|part| part.fields.len() != first.fields.len())
    {
        return Err(FormatError::Malformed(
            "VTK pieces must have matching field schemas",
        ));
    }
    for partition in partitions {
        let base = mesh.points.len() as u64;
        for &point in partition.points.iter() {
            mesh.point(point)?;
        }
        let mut start = 0;
        for (&kind, &end) in partition
            .cells
            .types
            .iter()
            .zip(partition.cells.offsets.iter())
        {
            let end = end as usize;
            let indices: Vec<_> = partition.cells.connectivity[start..end]
                .iter()
                .map(|index| base + index)
                .collect();
            mesh.cell(kind, &indices)?;
            start = end;
        }
    }
    for field in first.fields.iter() {
        let values: Vec<_> = partitions
            .iter()
            .map(|part| {
                part.field(field.association, &field.name)
                    .filter(|other| {
                        other.components == field.components
                            && other.values.dtype() == field.values.dtype()
                    })
                    .map(|other| &other.values)
                    .ok_or(FormatError::Malformed(
                        "VTK pieces must have matching field schemas",
                    ))
            })
            .collect::<Result<_, _>>()?;
        macro_rules! append {
            ($kind:ident) => {{
                let mut combined = Vec::new();
                for value in &values {
                    let NumericBuffer::$kind(chunk) = value else {
                        return Err(INVALID);
                    };
                    combined.extend_from_slice(chunk);
                }
                NumericBuffer::$kind(combined.into())
            }};
        }
        mesh.fields.push(Field {
            name: field.name.clone(),
            components: field.components,
            association: field.association,
            values: match &field.values {
                NumericBuffer::I8(_) => append!(I8),
                NumericBuffer::U8(_) => append!(U8),
                NumericBuffer::I16(_) => append!(I16),
                NumericBuffer::U16(_) => append!(U16),
                NumericBuffer::I32(_) => append!(I32),
                NumericBuffer::U32(_) => append!(U32),
                NumericBuffer::I64(_) => append!(I64),
                NumericBuffer::U64(_) => append!(U64),
                NumericBuffer::F32(_) => append!(F32),
                NumericBuffer::F64(_) => append!(F64),
            },
        });
    }
    Ok(mesh)
}
