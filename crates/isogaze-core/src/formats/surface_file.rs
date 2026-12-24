use std::{
    fs::{File, OpenOptions},
    io::{self, BufRead, BufReader, Read, Seek},
    path::Path,
};

use crate::{
    CellBlock, Dataset,
    admission::{ProductBudgets, SourceAdmission, SourceEstimate},
    graph::CancellationToken,
    resources::Resources,
};

use super::{
    Format, FormatError, ReadProgress,
    mesh::{self, PlyHeader},
    streamed::{FILE_BUFFER, vector},
};

const PLY_HEADER_LIMIT: usize = 256 * 1024;
const STL_HEADER_SIZE: u64 = 84;
const STL_FACET_SIZE: u64 = 50;
const INVALID: FormatError = FormatError::Malformed("invalid binary surface mesh length");

enum Surface {
    Stl { cells: usize },
    Ply { header: PlyHeader, big: bool },
}

fn stl(reader: &mut BufReader<File>, len: u64) -> Result<Option<Surface>, FormatError> {
    if len < STL_HEADER_SIZE {
        return Ok(None);
    }
    let mut header = [0; STL_HEADER_SIZE as usize];
    reader.read_exact(&mut header)?;
    let cells = u32::from_le_bytes(header[80..].try_into().unwrap()) as u64;
    if STL_HEADER_SIZE + cells * STL_FACET_SIZE != len {
        let text = header
            .strip_prefix(b"\xEF\xBB\xBF")
            .unwrap_or(&header)
            .trim_ascii_start();
        if text.starts_with(b"solid") || text.is_empty() {
            return Ok(None);
        }
        return Err(INVALID);
    }
    Ok(Some(Surface::Stl {
        cells: cells as usize,
    }))
}

fn ply(
    reader: &mut BufReader<File>,
    len: u64,
    token: &CancellationToken,
) -> Result<Option<Surface>, FormatError> {
    let mut bytes = Vec::new();
    loop {
        ProductBudgets::check_cancelled(token)?;
        let start = bytes.len();
        let remaining = PLY_HEADER_LIMIT.saturating_sub(start);
        if remaining == 0 {
            return Err(FormatError::Limit);
        }
        reader
            .by_ref()
            .take(remaining as u64)
            .read_until(b'\n', &mut bytes)?;
        let line = &bytes[start..];
        if line.last() != Some(&b'\n') {
            return Err(INVALID);
        }
        if line.trim_ascii() == b"end_header" {
            break;
        }
    }
    let mut header_bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    let header = mesh::ply_header(&mut header_bytes)?;
    let Some(big) = header.order else {
        return Ok(None);
    };
    let vertex_bytes = header
        .points
        .checked_mul(header.coordinates.iter().sum())
        .ok_or(INVALID)? as u64;
    let faces = header.faces as u64;
    let payload = len.checked_sub(bytes.len() as u64).ok_or(INVALID)?;
    if payload < vertex_bytes.saturating_add(faces.saturating_mul(13))
        || payload > vertex_bytes.saturating_add(faces.saturating_mul(17))
    {
        return Err(INVALID);
    }
    Ok(Some(Surface::Ply { header, big }))
}

struct ReadState<'a> {
    len: u64,
    consumed: u64,
    reported: u64,
    token: &'a CancellationToken,
    progress: &'a mut dyn FnMut(ReadProgress),
}

impl ReadState<'_> {
    fn advance(&mut self, bytes: u64) -> Result<(), FormatError> {
        self.consumed += bytes;
        if self.consumed.saturating_sub(self.reported) >= 4 << 20 {
            self.report()?;
        }
        Ok(())
    }

    fn report(&mut self) -> Result<(), FormatError> {
        ProductBudgets::check_cancelled(self.token)?;
        (self.progress)(ReadProgress {
            completed: self.consumed,
            total: self.len,
        });
        self.reported = self.consumed;
        Ok(())
    }
}

pub fn read_surface_file_admitted(
    path: &Path,
    format: Format,
    generation: u64,
    budgets: &ProductBudgets,
    token: &CancellationToken,
    progress: &mut dyn FnMut(ReadProgress),
) -> Result<Option<(Dataset, SourceAdmission)>, FormatError> {
    if !matches!(format, Format::Stl | Format::Ply) {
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
    let len = metadata.len();
    if len > 4 << 30 {
        return Err(FormatError::Limit);
    }
    let mut reader = BufReader::with_capacity(FILE_BUFFER, file);
    let shape = match format {
        Format::Stl => stl(&mut reader, len)?,
        Format::Ply => ply(&mut reader, len, token)?,
        _ => unreachable!(),
    };
    let Some(shape) = shape else {
        return Ok(None);
    };
    let (points, cells, indices) = match &shape {
        Surface::Stl { cells } => (*cells * 3, *cells, *cells * 3),
        Surface::Ply { header, .. } => (header.points, header.faces, header.faces * 4),
    };
    let stored = points as u64 * 24 + cells as u64 * 9 + indices as u64 * 8;
    let estimate = SourceEstimate {
        points: points as u64,
        cells: cells as u64,
        file_bytes: 0,
    };
    let mut admission = budgets.admit_resources(
        Resources {
            memory: 2 * stored + (2 << 20),
            shared: estimate.first_picture(),
            ..Resources::default()
        },
        &path.display().to_string(),
    )?;
    let mut state = ReadState {
        len,
        consumed: reader.stream_position()?,
        reported: 0,
        token,
        progress,
    };
    state.report()?;
    let mut xyz = vector(points)?;
    let mut types = vector(cells)?;
    let mut offsets = vector(cells)?;
    let mut connectivity = vector(indices)?;
    let mut cell = |indices: &[u64]| {
        connectivity.extend_from_slice(indices);
        types.push(if indices.len() == 3 { 5 } else { 9 });
        offsets.push(connectivity.len() as u64);
    };
    match shape {
        Surface::Stl { cells } => {
            for index in 0..cells {
                if index.is_multiple_of(4096) {
                    ProductBudgets::check_cancelled(token)?;
                }
                let mut bytes = [0; STL_FACET_SIZE as usize];
                reader.read_exact(&mut bytes)?;
                xyz.extend(mesh::stl_points(&bytes));
                let first = index as u64 * 3;
                cell(&[first, first + 1, first + 2]);
                state.advance(STL_FACET_SIZE)?;
            }
        }
        Surface::Ply { header, big } => {
            let width = header.coordinates.iter().sum::<usize>() as u64;
            for index in 0..header.points {
                if index.is_multiple_of(4096) {
                    ProductBudgets::check_cancelled(token)?;
                }
                xyz.push(mesh::ply_point(&mut reader, header.coordinates, big)?);
                state.advance(width)?;
            }
            for index in 0..header.faces {
                if index.is_multiple_of(4096) {
                    ProductBudgets::check_cancelled(token)?;
                }
                let (indices, count) = mesh::ply_face(&mut reader, header.signed, big)?;
                cell(&indices[..count]);
                state.advance(1 + count as u64 * 4)?;
            }
        }
    }
    if !reader.fill_buf()?.is_empty() {
        return Err(INVALID);
    }
    let after = reader.get_ref().metadata()?;
    if len != after.len() || metadata.modified()? != after.modified()? {
        return Err(io::Error::other("the source changed while it was read").into());
    }
    let dataset = Dataset::new(
        generation,
        xyz,
        CellBlock {
            types: types.into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        },
        Vec::new(),
    )?;
    state.consumed = len;
    state.report()?;
    admission.finish_reading([&dataset]);
    Ok(Some((dataset, admission)))
}
