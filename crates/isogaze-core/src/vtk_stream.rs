//! Bounded-memory streaming statistics over one ASCII VTU data array.
//!
//! The scanner walks the file once with a fixed reader buffer, skips every payload except the
//! selected array, and stages parsed values through a fixed tile (a Metal shared buffer on
//! macOS, a host vector elsewhere). Memory use does not depend on the file size, so it applies
//! to files larger than RAM. Only the selected array and the tags around it are examined; the
//! rest of the document is not validated.
use crate::{
    Association,
    admission::{AdmissionError, ProductBudgets, SourceAdmission},
    gpu::{DeviceTile, GpuInfo, gpu_info},
    graph::CancellationToken,
    resources::Resources,
    vtk_bounds::parse_fast_f64,
};
use std::{
    fs::File,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};
use thiserror::Error;

pub const READER_BUFFER_BYTES: usize = 1024 * 1024;
pub const DEFAULT_TILE_VALUES: usize = 1 << 20;
const MAX_TAG_BYTES: usize = 64 * 1024;
const MAX_TOKEN_BYTES: usize = 128;
/// Parser state, tag buffer, token carry and bookkeeping beyond the two named buffers.
const FIXED_OVERHEAD_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum FieldStreamError {
    #[error(transparent)]
    Admission(#[from] AdmissionError),
    #[error("I/O at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("field '{0}' was not found")]
    FieldNotFound(String),
    #[error("invalid or unsupported field payload: {0}")]
    Payload(String),
    #[error("could not allocate the {0}-byte staging tile")]
    TileAllocation(u64),
    #[error("source changed while streaming")]
    Changed,
    #[error("field stream cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldStats {
    pub count: u64,
    pub min: f64,
    pub max: f64,
    pub sum: f64,
    pub non_finite: u64,
}

impl FieldStats {
    pub fn mean(&self) -> Option<f64> {
        (self.count > self.non_finite).then(|| self.sum / (self.count - self.non_finite) as f64)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldStreamReport {
    pub stats: FieldStats,
    pub components: usize,
    pub expected_values: u64,
    pub file_bytes: u64,
    /// Bytes read from the file; less than `file_bytes` when the field ends the scan early.
    pub bytes_read: u64,
    pub reserved: Resources,
    /// `"metal-shared"` or `"host"`.
    pub tile_kind: &'static str,
    pub tile_bytes: u64,
    pub gpu_before: Option<GpuInfo>,
    pub gpu_during: Option<GpuInfo>,
}

enum Tile {
    Device(DeviceTile),
    Host(Vec<f64>),
}

impl Tile {
    fn allocate(values: usize) -> Result<Self, FieldStreamError> {
        if let Some(tile) = DeviceTile::new(values) {
            return Ok(Self::Device(tile));
        }
        let mut host = Vec::new();
        host.try_reserve_exact(values)
            .map_err(|_| FieldStreamError::TileAllocation(values as u64 * 8))?;
        host.resize(values, 0.0);
        Ok(Self::Host(host))
    }
    fn kind(&self) -> &'static str {
        match self {
            Self::Device(_) => "metal-shared",
            Self::Host(_) => "host",
        }
    }
    fn slice(&mut self) -> &mut [f64] {
        match self {
            Self::Device(tile) => tile.as_mut_slice(),
            Self::Host(values) => values,
        }
    }
}

struct Accumulator {
    stats: FieldStats,
}

impl Accumulator {
    fn reduce(&mut self, tile: &[f64]) {
        for &value in tile {
            self.stats.count += 1;
            if value.is_finite() {
                self.stats.sum += value;
                if value < self.stats.min {
                    self.stats.min = value;
                }
                if value > self.stats.max {
                    self.stats.max = value;
                }
            } else {
                self.stats.non_finite += 1;
            }
        }
    }
}

/// Resources one stream holds: reader buffer, tile and fixed overhead in memory, the tile in
/// the shared ledger.
pub fn stream_reservation(tile_values: usize) -> Resources {
    let tile = tile_values as u64 * 8;
    Resources {
        memory: READER_BUFFER_BYTES as u64 + FIXED_OVERHEAD_BYTES,
        disk: 0,
        shared: tile,
    }
}

pub fn stream_field_stats(
    path: &Path,
    association: Association,
    name: &str,
    budgets: &ProductBudgets,
    tile_values: usize,
    cancellation: &CancellationToken,
) -> Result<(FieldStreamReport, SourceAdmission), FieldStreamError> {
    if tile_values == 0 {
        return Err(FieldStreamError::Payload("tile must hold a value".into()));
    }
    let io = |source| FieldStreamError::Io {
        path: path.to_path_buf(),
        source,
    };
    let before = std::fs::metadata(path).map_err(io)?;
    let reserved = stream_reservation(tile_values);
    let mut admission = budgets.admit_resources(reserved, &path.display().to_string())?;
    let gpu_before = gpu_info();
    let mut tile = Tile::allocate(tile_values)?;
    let gpu_during = gpu_info();
    let file = File::open(path).map_err(io)?;
    let mut reader = BufReader::with_capacity(READER_BUFFER_BYTES, file);
    let mut acc = Accumulator {
        stats: FieldStats {
            count: 0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            sum: 0.0,
            non_finite: 0,
        },
    };
    let scan = scan_field(
        &mut reader,
        association,
        name,
        tile.slice(),
        &mut acc,
        cancellation,
    )?;
    let after = std::fs::metadata(path).map_err(io)?;
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return Err(FieldStreamError::Changed);
    }
    let expected = scan.expected_tuples * scan.components as u64;
    if acc.stats.count != expected {
        return Err(FieldStreamError::Payload(format!(
            "field has {} values but its piece declares {expected}",
            acc.stats.count
        )));
    }
    let _ = &mut admission;
    Ok((
        FieldStreamReport {
            stats: acc.stats,
            components: scan.components,
            expected_values: expected,
            file_bytes: before.len(),
            bytes_read: scan.bytes_read,
            reserved,
            tile_kind: tile.kind(),
            tile_bytes: tile_values as u64 * 8,
            gpu_before,
            gpu_during,
        },
        admission,
    ))
}

struct ScanResult {
    expected_tuples: u64,
    components: usize,
    bytes_read: u64,
}

fn attr<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let needle = format!("{key}={quote}");
        let mut from = 0;
        while let Some(at) = tag[from..].find(&needle) {
            let start = from + at;
            let boundary = start == 0 || tag.as_bytes()[start - 1].is_ascii_whitespace();
            let value_start = start + needle.len();
            if boundary {
                let end = tag[value_start..].find(quote)? + value_start;
                return Some(&tag[value_start..end]);
            }
            from = value_start;
        }
    }
    None
}

fn scan_field(
    reader: &mut BufReader<File>,
    association: Association,
    name: &str,
    tile: &mut [f64],
    acc: &mut Accumulator,
    cancellation: &CancellationToken,
) -> Result<ScanResult, FieldStreamError> {
    let (section, expected_attr) = match association {
        Association::Point => ("PointData", "NumberOfPoints"),
        Association::Cell => ("CellData", "NumberOfCells"),
    };
    let mut bytes_read = 0u64;
    let mut tag = Vec::new();
    let mut expected_tuples: Option<u64> = None;
    let mut in_section = false;
    let io = |source| FieldStreamError::Io {
        path: PathBuf::from("<stream>"),
        source,
    };
    loop {
        if cancellation.is_cancelled() {
            return Err(FieldStreamError::Cancelled);
        }
        let buffer = reader.fill_buf().map_err(io)?;
        if buffer.is_empty() {
            return Err(FieldStreamError::FieldNotFound(name.to_string()));
        }
        // Skip text up to the next tag start.
        let Some(open) = memchr::memchr(b'<', buffer) else {
            let n = buffer.len();
            reader.consume(n);
            bytes_read += n as u64;
            continue;
        };
        reader.consume(open + 1);
        bytes_read += open as u64 + 1;
        tag.clear();
        read_tag(reader, &mut tag, &mut bytes_read)?;
        let text = std::str::from_utf8(&tag)
            .map_err(|_| FieldStreamError::Payload("non-UTF-8 tag".into()))?;
        let text = text.trim();
        let self_closing = text.ends_with('/');
        let (element, _) = text.split_once(char::is_whitespace).unwrap_or((text, ""));
        let element = element.trim_end_matches('/');
        match element {
            "Piece" => {
                expected_tuples = attr(text, expected_attr).and_then(|v| v.parse().ok());
            }
            e if e == section => in_section = !self_closing,
            e if e.strip_prefix('/') == Some(section) => in_section = false,
            "DataArray" if in_section && attr(text, "Name") == Some(name) => {
                if self_closing {
                    return Err(FieldStreamError::Payload("field array is empty".into()));
                }
                if attr(text, "format") != Some("ascii") {
                    return Err(FieldStreamError::Payload(
                        "only format=\"ascii\" arrays can be streamed".into(),
                    ));
                }
                let components = attr(text, "NumberOfComponents")
                    .map_or(Ok(1), str::parse::<usize>)
                    .map_err(|_| FieldStreamError::Payload("bad NumberOfComponents".into()))?;
                let expected = expected_tuples.ok_or_else(|| {
                    FieldStreamError::Payload("field precedes its Piece declaration".into())
                })?;
                read_payload(reader, tile, acc, cancellation, &mut bytes_read)?;
                return Ok(ScanResult {
                    expected_tuples: expected,
                    components,
                    bytes_read,
                });
            }
            _ => {}
        }
    }
}

fn read_tag(
    reader: &mut BufReader<File>,
    tag: &mut Vec<u8>,
    bytes_read: &mut u64,
) -> Result<(), FieldStreamError> {
    let io = |source| FieldStreamError::Io {
        path: PathBuf::from("<stream>"),
        source,
    };
    loop {
        let buffer = reader.fill_buf().map_err(io)?;
        if buffer.is_empty() {
            return Err(FieldStreamError::Payload("file ends inside a tag".into()));
        }
        match memchr::memchr(b'>', buffer) {
            Some(end) => {
                tag.extend_from_slice(&buffer[..end]);
                reader.consume(end + 1);
                *bytes_read += end as u64 + 1;
                return Ok(());
            }
            None => {
                tag.extend_from_slice(buffer);
                let n = buffer.len();
                reader.consume(n);
                *bytes_read += n as u64;
            }
        }
        if tag.len() > MAX_TAG_BYTES {
            return Err(FieldStreamError::Payload("tag exceeds 64 KiB".into()));
        }
    }
}

fn push_token(
    token: &[u8],
    tile: &mut [f64],
    fill: &mut usize,
    acc: &mut Accumulator,
) -> Result<(), FieldStreamError> {
    let value = parse_fast_f64(token)
        .or_else(|| std::str::from_utf8(token).ok().and_then(|t| t.parse().ok()))
        .ok_or_else(|| FieldStreamError::Payload("unparseable numeric token".into()))?;
    tile[*fill] = value;
    *fill += 1;
    if *fill == tile.len() {
        acc.reduce(tile);
        *fill = 0;
    }
    Ok(())
}

fn read_payload(
    reader: &mut BufReader<File>,
    tile: &mut [f64],
    acc: &mut Accumulator,
    cancellation: &CancellationToken,
    bytes_read: &mut u64,
) -> Result<(), FieldStreamError> {
    let io = |source| FieldStreamError::Io {
        path: PathBuf::from("<stream>"),
        source,
    };
    let mut fill = 0usize;
    let mut carry = [0u8; MAX_TOKEN_BYTES];
    let mut carry_len = 0usize;
    loop {
        if cancellation.is_cancelled() {
            return Err(FieldStreamError::Cancelled);
        }
        let buffer = reader.fill_buf().map_err(io)?;
        if buffer.is_empty() {
            return Err(FieldStreamError::Payload(
                "file ends inside the field".into(),
            ));
        }
        let end = memchr::memchr(b'<', buffer).unwrap_or(buffer.len());
        let closed = end < buffer.len();
        let chunk = &buffer[..end];
        let mut start = 0;
        for (i, &byte) in chunk.iter().enumerate() {
            if byte.is_ascii_whitespace() {
                if carry_len > 0 {
                    // The carried prefix joins this chunk's token bytes before position i.
                    let head = &chunk[start..i];
                    if carry_len + head.len() > MAX_TOKEN_BYTES {
                        return Err(FieldStreamError::Payload("numeric token too long".into()));
                    }
                    carry[carry_len..carry_len + head.len()].copy_from_slice(head);
                    push_token(&carry[..carry_len + head.len()], tile, &mut fill, acc)?;
                    carry_len = 0;
                } else if i > start {
                    push_token(&chunk[start..i], tile, &mut fill, acc)?;
                }
                start = i + 1;
            }
        }
        if start < chunk.len() {
            let tail = &chunk[start..];
            if carry_len + tail.len() > MAX_TOKEN_BYTES {
                return Err(FieldStreamError::Payload("numeric token too long".into()));
            }
            carry[carry_len..carry_len + tail.len()].copy_from_slice(tail);
            carry_len += tail.len();
        }
        reader.consume(end);
        *bytes_read += end as u64;
        if closed {
            if carry_len > 0 {
                push_token(&carry[..carry_len], tile, &mut fill, acc)?;
            }
            if fill > 0 {
                acc.reduce(&tile[..fill]);
            }
            return Ok(());
        }
    }
}
