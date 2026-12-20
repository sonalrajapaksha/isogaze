//! Single-pass bounded ASCII VTU catalog and exact point bounds discovery.
type Bounds3d = [[f64; 2]; 3];

use crate::{
    VtkDtype,
    catalog::{VtuCatalog, catalog_vtu_ascii_reader_with_points},
    graph::CancellationToken,
    resources::{Budget, ResourceError, Resources},
    vtk_xml::VtkXmlError,
};
use quick_xml::events::Event;
use std::{
    fs::File,
    io::{BufRead, BufReader, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use thiserror::Error;

const DEFAULT_READER_BUFFER_BYTES: usize = 256 * 1024;
const MIN_READER_BUFFER_BYTES: usize = 64 * 1024;
#[cfg(unix)]
const PARALLEL_THRESHOLD_BYTES: u64 = 4 * 1024 * 1024;
#[cfg(unix)]
const WORKER_BUFFER_BYTES: usize = 256 * 1024;
#[cfg(unix)]
const WAVE_CHUNK_BYTES: u64 = 8 * 1024 * 1024;
#[cfg(unix)]
const MAX_PARALLEL_WORKERS: usize = 8;

const MAX_TOKEN_LEN: usize = 128;

const POW10_F64: [f64; 23] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16,
    1e17, 1e18, 1e19, 1e20, 1e21, 1e22,
];

const POW10_F32: [f32; 11] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10];

#[derive(Debug, Error)]
pub enum BoundsError {
    #[error(transparent)]
    Catalog(#[from] VtkXmlError),
    #[error("I/O at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid or unsupported ASCII point payload: {0}")]
    Payload(&'static str),
    #[error("source changed during bounds discovery")]
    Changed,
    #[error("bounds discovery cancelled")]
    Cancelled,
    #[error(transparent)]
    Resource(#[from] ResourceError),
}

/// Scan metadata and exact finite point bounds in a single pass without retaining the point array.
/// Plain ASCII Float32/Float64 point arrays are supported; markup inside point data is rejected.
pub fn catalog_vtu_ascii_with_bounds(
    path: impl AsRef<Path>,
) -> Result<(VtuCatalog, Option<Bounds3d>), BoundsError> {
    catalog_vtu_ascii_with_bounds_cancellable(path, &CancellationToken::default())
}

/// Cancellable variant of [`catalog_vtu_ascii_with_bounds`].
pub fn catalog_vtu_ascii_with_bounds_cancellable(
    path: impl AsRef<Path>,
    cancellation: &CancellationToken,
) -> Result<(VtuCatalog, Option<Bounds3d>), BoundsError> {
    catalog_vtu_ascii_with_bounds_inner(path.as_ref(), None, cancellation)
}

/// Budget-admitted and cancellable single-pass catalog + exact point bounds discovery.
/// Reserves buffer memory from `budget` before reading and releases it on return or cancellation.
pub fn catalog_vtu_ascii_with_bounds_admitted(
    path: impl AsRef<Path>,
    budget: &Budget,
    cancellation: &CancellationToken,
) -> Result<(VtuCatalog, Option<Bounds3d>), BoundsError> {
    catalog_vtu_ascii_with_bounds_inner(path.as_ref(), Some(budget), cancellation)
}

fn catalog_vtu_ascii_with_bounds_inner(
    path: &Path,
    budget: Option<&Budget>,
    cancellation: &CancellationToken,
) -> Result<(VtuCatalog, Option<Bounds3d>), BoundsError> {
    if cancellation.is_cancelled() {
        return Err(BoundsError::Cancelled);
    }
    let metadata = std::fs::metadata(path).map_err(|source| BoundsError::Io {
        path: path.into(),
        source,
    })?;
    let file_len = metadata.len();

    let (reader_buf_bytes, parallel_workers, _lease) =
        select_buffers_and_reserve(budget, file_len)?;

    let file = File::open(path).map_err(|source| BoundsError::Io {
        path: path.into(),
        source,
    })?;
    let reader = BufReader::with_capacity(reader_buf_bytes, file);

    let mut bounds: Option<Bounds3d> = None;
    let mut found_points = false;
    let mut event_buf = Vec::new();

    let catalog = catalog_vtu_ascii_reader_with_points(
        reader,
        Some(cancellation),
        || BoundsError::Cancelled,
        |xml, num_points, dtype, is_empty| {
            found_points = true;
            if is_empty {
                if num_points != 0 {
                    return Err(BoundsError::Payload("point value count mismatch"));
                }
                bounds = None;
                return Ok(());
            }

            #[cfg(unix)]
            let scanned = {
                let start_pos =
                    xml.get_mut()
                        .stream_position()
                        .map_err(|source| BoundsError::Io {
                            path: path.into(),
                            source,
                        })?;
                if parallel_workers > 1
                    && file_len.saturating_sub(start_pos) >= PARALLEL_THRESHOLD_BYTES
                {
                    let file_ref = xml.get_ref().get_ref();
                    let (b, end_pos) = scan_points_parallel_unix(
                        file_ref,
                        start_pos,
                        file_len,
                        num_points,
                        dtype,
                        parallel_workers,
                        WAVE_CHUNK_BYTES,
                        cancellation,
                    )?;
                    xml.get_mut()
                        .seek(SeekFrom::Start(end_pos))
                        .map_err(|source| BoundsError::Io {
                            path: path.into(),
                            source,
                        })?;
                    b
                } else {
                    scan_points_buffered(xml.get_mut(), num_points, dtype, Some(cancellation))?
                }
            };

            #[cfg(not(unix))]
            let scanned = {
                let _ = parallel_workers;
                scan_points_buffered(xml.get_mut(), num_points, dtype, Some(cancellation))?
            };

            bounds = scanned;
            event_buf.clear();
            match xml
                .read_event_into(&mut event_buf)
                .map_err(VtkXmlError::from)?
            {
                Event::End(tag) if tag.name().as_ref() == b"DataArray" => Ok(()),
                _ => Err(BoundsError::Payload("markup in point array")),
            }
        },
    )?;

    if cancellation.is_cancelled() {
        return Err(BoundsError::Cancelled);
    }
    if catalog.number_of_points != 0 && !found_points {
        return Err(BoundsError::Payload("missing points"));
    }
    let after = std::fs::metadata(path).map_err(|source| BoundsError::Io {
        path: path.into(),
        source,
    })?;
    if metadata.len() != after.len() || metadata.modified().ok() != after.modified().ok() {
        return Err(BoundsError::Changed);
    }
    Ok((catalog, bounds))
}

fn select_buffers_and_reserve(
    budget: Option<&Budget>,
    file_len: u64,
) -> Result<(usize, usize, Option<crate::resources::Lease>), BoundsError> {
    #[cfg(unix)]
    let desired_workers = if file_len >= PARALLEL_THRESHOLD_BYTES {
        std::thread::available_parallelism()
            .map(|n| n.get().clamp(1, MAX_PARALLEL_WORKERS))
            .unwrap_or(1)
    } else {
        1
    };
    #[cfg(not(unix))]
    let desired_workers = {
        let _ = file_len;
        1usize
    };

    let Some(budget) = budget else {
        return Ok((DEFAULT_READER_BUFFER_BYTES, desired_workers, None));
    };

    #[cfg(unix)]
    if desired_workers > 1 {
        for workers in (2..=desired_workers).rev() {
            let mem = (DEFAULT_READER_BUFFER_BYTES + workers * WORKER_BUFFER_BYTES) as u64;
            if let Ok(lease) = budget.try_reserve(Resources {
                memory: mem,
                disk: 0,
                ..Resources::default()
            }) {
                return Ok((DEFAULT_READER_BUFFER_BYTES, workers, Some(lease)));
            }
        }
    }

    if let Ok(lease) = budget.try_reserve(Resources {
        memory: DEFAULT_READER_BUFFER_BYTES as u64,
        disk: 0,
        ..Resources::default()
    }) {
        return Ok((DEFAULT_READER_BUFFER_BYTES, 1, Some(lease)));
    }

    let lease = budget.try_reserve(Resources {
        memory: MIN_READER_BUFFER_BYTES as u64,
        disk: 0,
        ..Resources::default()
    })?;
    Ok((MIN_READER_BUFFER_BYTES, 1, Some(lease)))
}

#[inline]
pub(crate) fn parse_fast_f64(bytes: &[u8]) -> Option<f64> {
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0;
    let neg = match bytes[0] {
        b'-' => {
            i = 1;
            true
        }
        b'+' => {
            i = 1;
            false
        }
        _ => false,
    };
    if i >= bytes.len() {
        return None;
    }
    let mut mantissa: u64 = 0;
    let mut sig_digits: u32 = 0;
    let mut frac_digits: u32 = 0;
    let mut saw_digit = false;
    let mut saw_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            saw_digit = true;
            let d = (b - b'0') as u64;
            if mantissa == 0 {
                if d != 0 {
                    mantissa = d;
                    sig_digits = 1;
                }
            } else {
                sig_digits += 1;
                if sig_digits > 15 {
                    return None;
                }
                mantissa = mantissa * 10 + d;
            }
            if saw_dot {
                frac_digits += 1;
                if frac_digits > 22 {
                    return None;
                }
            }
        } else if b == b'.' && !saw_dot {
            saw_dot = true;
        } else {
            return None;
        }
        i += 1;
    }
    if !saw_digit {
        return None;
    }
    if mantissa == 0 {
        return Some(if neg { -0.0 } else { 0.0 });
    }
    let val = if frac_digits == 0 {
        mantissa as f64
    } else {
        (mantissa as f64) / POW10_F64[frac_digits as usize]
    };
    Some(if neg { -val } else { val })
}

#[inline]
fn parse_fast_f32(bytes: &[u8]) -> Option<f32> {
    if bytes.is_empty() {
        return None;
    }
    let mut i = 0;
    let neg = match bytes[0] {
        b'-' => {
            i = 1;
            true
        }
        b'+' => {
            i = 1;
            false
        }
        _ => false,
    };
    if i >= bytes.len() {
        return None;
    }
    let mut mantissa: u32 = 0;
    let mut sig_digits: u32 = 0;
    let mut frac_digits: u32 = 0;
    let mut saw_digit = false;
    let mut saw_dot = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            saw_digit = true;
            let d = (b - b'0') as u32;
            if mantissa == 0 {
                if d != 0 {
                    mantissa = d;
                    sig_digits = 1;
                }
            } else {
                sig_digits += 1;
                if sig_digits > 7 {
                    return None;
                }
                mantissa = mantissa * 10 + d;
            }
            if saw_dot {
                frac_digits += 1;
                if frac_digits > 10 {
                    return None;
                }
            }
        } else if b == b'.' && !saw_dot {
            saw_dot = true;
        } else {
            return None;
        }
        i += 1;
    }
    if !saw_digit {
        return None;
    }
    if mantissa == 0 {
        return Some(if neg { -0.0 } else { 0.0 });
    }
    let val = if frac_digits == 0 {
        mantissa as f32
    } else {
        (mantissa as f32) / POW10_F32[frac_digits as usize]
    };
    Some(if neg { -val } else { val })
}

#[inline]
fn parse_coord(token: &[u8], dtype: VtkDtype) -> Result<f64, BoundsError> {
    let value = match dtype {
        VtkDtype::Float32 => {
            if let Some(v) = parse_fast_f32(token) {
                f64::from(v)
            } else {
                let text = std::str::from_utf8(token)
                    .map_err(|_| BoundsError::Payload("invalid point encoding"))?;
                let v = text
                    .parse::<f32>()
                    .map_err(|_| BoundsError::Payload("invalid point value"))?;
                f64::from(v)
            }
        }
        _ => {
            if let Some(v) = parse_fast_f64(token) {
                v
            } else {
                let text = std::str::from_utf8(token)
                    .map_err(|_| BoundsError::Payload("invalid point encoding"))?;
                text.parse::<f64>()
                    .map_err(|_| BoundsError::Payload("invalid point value"))?
            }
        }
    };
    if !value.is_finite() {
        return Err(BoundsError::Payload("nonfinite or excess point values"));
    }
    Ok(value)
}

#[derive(Debug, Clone, Copy)]
struct LocalAccum {
    count: usize,
    axis: usize,
    bounds: [[f64; 2]; 3],
}

impl LocalAccum {
    fn new() -> Self {
        Self {
            count: 0,
            axis: 0,
            bounds: [[f64::INFINITY, f64::NEG_INFINITY]; 3],
        }
    }

    #[inline]
    fn push(&mut self, value: f64, limit: usize) -> Result<(), BoundsError> {
        if self.count >= limit {
            return Err(BoundsError::Payload("nonfinite or excess point values"));
        }
        let slot = &mut self.bounds[self.axis];
        if value < slot[0] {
            slot[0] = value;
        }
        if value > slot[1] {
            slot[1] = value;
        }
        self.count += 1;
        self.axis = if self.axis == 2 { 0 } else { self.axis + 1 };
        Ok(())
    }

    fn merge(&mut self, other: &LocalAccum, limit: usize) -> Result<(), BoundsError> {
        if other.count == 0 {
            return Ok(());
        }
        let new_count = self
            .count
            .checked_add(other.count)
            .ok_or(BoundsError::Payload("point count overflow"))?;
        if new_count > limit {
            return Err(BoundsError::Payload("nonfinite or excess point values"));
        }
        let shift = self.axis;
        for local_axis in 0..3 {
            if other.count > local_axis {
                let dst = &mut self.bounds[(local_axis + shift) % 3];
                let src = other.bounds[local_axis];
                if src[0] < dst[0] {
                    dst[0] = src[0];
                }
                if src[1] > dst[1] {
                    dst[1] = src[1];
                }
            }
        }
        self.count = new_count;
        self.axis = new_count % 3;
        Ok(())
    }

    fn into_bounds(self) -> Option<Bounds3d> {
        if self.count == 0 {
            None
        } else {
            Some(self.bounds)
        }
    }
}

/// Parse all tokens from `slice` into `accum`, carrying any split token in `carry`.
/// Returns `Ok(Some(idx))` if `<` was encountered at `slice[idx]`, or `Ok(None)` if all bytes
/// in `slice` were consumed.
fn feed_slice(
    slice: &[u8],
    dtype: VtkDtype,
    limit: usize,
    carry: &mut [u8; MAX_TOKEN_LEN],
    carry_len: &mut usize,
    skip_leading_token: &mut bool,
    accum: &mut LocalAccum,
) -> Result<Option<usize>, BoundsError> {
    let mut i = 0;
    let len = slice.len();

    if *skip_leading_token {
        while i < len {
            let b = slice[i];
            if b == b'<' {
                return Ok(Some(i));
            }
            if b == b'&' {
                return Err(BoundsError::Payload("markup in point array"));
            }
            if b.is_ascii_whitespace() {
                *skip_leading_token = false;
                i += 1;
                break;
            }
            i += 1;
        }
        if *skip_leading_token {
            return Ok(None);
        }
    }

    if *carry_len > 0 {
        while i < len {
            let b = slice[i];
            if b == b'<' {
                let value = parse_coord(&carry[..*carry_len], dtype)?;
                accum.push(value, limit)?;
                *carry_len = 0;
                return Ok(Some(i));
            }
            if b == b'&' {
                return Err(BoundsError::Payload("markup in point array"));
            }
            if b.is_ascii_whitespace() {
                let value = parse_coord(&carry[..*carry_len], dtype)?;
                accum.push(value, limit)?;
                *carry_len = 0;
                i += 1;
                break;
            }
            if *carry_len >= MAX_TOKEN_LEN {
                return Err(BoundsError::Payload("point token too long"));
            }
            carry[*carry_len] = b;
            *carry_len += 1;
            i += 1;
        }
        if *carry_len > 0 {
            return Ok(None);
        }
    }

    while i < len {
        // Skip ASCII whitespace.
        while i < len && slice[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= len {
            break;
        }
        let b = slice[i];
        if b == b'<' {
            return Ok(Some(i));
        }
        if b == b'&' {
            return Err(BoundsError::Payload("markup in point array"));
        }
        let start = i;
        i += 1;
        while i < len {
            let c = slice[i];
            if c.is_ascii_whitespace() || c == b'<' || c == b'&' {
                break;
            }
            i += 1;
        }
        let tok_len = i - start;
        if tok_len > MAX_TOKEN_LEN {
            return Err(BoundsError::Payload("point token too long"));
        }
        if i == len {
            // Token may continue into the next buffer fill.
            carry[..tok_len].copy_from_slice(&slice[start..i]);
            *carry_len = tok_len;
            return Ok(None);
        }
        if slice[i] == b'&' {
            return Err(BoundsError::Payload("markup in point array"));
        }
        let value = parse_coord(&slice[start..i], dtype)?;
        accum.push(value, limit)?;
        if slice[i] == b'<' {
            return Ok(Some(i));
        }
        i += 1;
    }

    Ok(None)
}

fn scan_points_buffered<R: BufRead>(
    reader: &mut R,
    points: usize,
    dtype: VtkDtype,
    cancellation: Option<&CancellationToken>,
) -> Result<Option<Bounds3d>, BoundsError> {
    let expected = points
        .checked_mul(3)
        .ok_or(BoundsError::Payload("point count overflow"))?;
    let mut carry = [0u8; MAX_TOKEN_LEN];
    let mut carry_len = 0usize;
    let mut skip_leading = false;
    let mut accum = LocalAccum::new();

    loop {
        if cancellation.is_some_and(CancellationToken::is_cancelled) {
            return Err(BoundsError::Cancelled);
        }
        let data = reader
            .fill_buf()
            .map_err(|_| BoundsError::Payload("point read failed"))?;
        if data.is_empty() {
            return Err(BoundsError::Payload("truncated point array"));
        }
        let stop = feed_slice(
            data,
            dtype,
            expected,
            &mut carry,
            &mut carry_len,
            &mut skip_leading,
            &mut accum,
        )?;
        match stop {
            Some(pos) => {
                reader.consume(pos);
                break;
            }
            None => {
                let len = data.len();
                reader.consume(len);
            }
        }
    }

    if accum.count != expected {
        return Err(BoundsError::Payload("point value count mismatch"));
    }
    Ok(accum.into_bounds())
}

#[cfg(unix)]
struct ChunkOutcome {
    accum: LocalAccum,
    hit_tag: Option<u64>,
}

#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
fn scan_points_parallel_unix(
    file: &File,
    payload_start: u64,
    file_len: u64,
    points: usize,
    dtype: VtkDtype,
    workers: usize,
    chunk_bytes: u64,
    cancellation: &CancellationToken,
) -> Result<(Option<Bounds3d>, u64), BoundsError> {
    let expected = points
        .checked_mul(3)
        .ok_or(BoundsError::Payload("point count overflow"))?;
    let mut total = LocalAccum::new();
    let mut wave_start = payload_start;

    while wave_start < file_len {
        if cancellation.is_cancelled() {
            return Err(BoundsError::Cancelled);
        }
        let mut ranges = Vec::with_capacity(workers);
        for w in 0..workers {
            let start = wave_start.saturating_add((w as u64).saturating_mul(chunk_bytes));
            if start >= file_len {
                break;
            }
            let end = start.saturating_add(chunk_bytes).min(file_len);
            ranges.push((start, end));
        }
        if ranges.is_empty() {
            break;
        }
        let next_wave_start = ranges.last().unwrap().1;

        let outcomes: Vec<Result<ChunkOutcome, BoundsError>> = std::thread::scope(|scope| {
            let mut handles = Vec::with_capacity(ranges.len());
            for (start, end) in ranges {
                handles.push(scope.spawn(move || {
                    scan_chunk_unix(
                        file,
                        payload_start,
                        start,
                        end,
                        file_len,
                        dtype,
                        expected,
                        cancellation,
                    )
                }));
            }
            handles
                .into_iter()
                .map(|h| h.join().expect("bounds worker panicked"))
                .collect()
        });

        for outcome in outcomes {
            let outcome = outcome?;
            total.merge(&outcome.accum, expected)?;
            if let Some(end_pos) = outcome.hit_tag {
                if total.count != expected {
                    return Err(BoundsError::Payload("point value count mismatch"));
                }
                return Ok((total.into_bounds(), end_pos));
            }
        }

        wave_start = next_wave_start;
    }

    Err(BoundsError::Payload("truncated point array"))
}

#[cfg(unix)]
#[allow(clippy::too_many_arguments)]
fn scan_chunk_unix(
    file: &File,
    payload_start: u64,
    chunk_start: u64,
    chunk_end: u64,
    file_len: u64,
    dtype: VtkDtype,
    limit: usize,
    cancellation: &CancellationToken,
) -> Result<ChunkOutcome, BoundsError> {
    use std::os::unix::fs::FileExt;

    let mut skip_leading = false;
    if chunk_start > payload_start {
        let mut prev = [0u8; 1];
        read_exact_at(file, &mut prev, chunk_start - 1)?;
        if prev[0] == b'<' || prev[0] == b'&' {
            // An earlier chunk already hit `<` or `&`, so this chunk will be ignored on merge.
            return Ok(ChunkOutcome {
                accum: LocalAccum::new(),
                hit_tag: Some(chunk_start - 1),
            });
        }
        if !prev[0].is_ascii_whitespace() {
            skip_leading = true;
        }
    }

    let mut buf = vec![0u8; WORKER_BUFFER_BYTES];
    let mut carry = [0u8; MAX_TOKEN_LEN];
    let mut carry_len = 0usize;
    let mut accum = LocalAccum::new();
    let mut pos = chunk_start;

    while pos < chunk_end {
        if cancellation.is_cancelled() {
            return Err(BoundsError::Cancelled);
        }
        let to_read = usize::try_from((chunk_end - pos).min(buf.len() as u64)).unwrap();
        let n = file
            .read_at(&mut buf[..to_read], pos)
            .map_err(|_| BoundsError::Payload("point read failed"))?;
        if n == 0 {
            return Err(BoundsError::Payload("truncated point array"));
        }
        if let Some(rel) = feed_slice(
            &buf[..n],
            dtype,
            limit,
            &mut carry,
            &mut carry_len,
            &mut skip_leading,
            &mut accum,
        )? {
            return Ok(ChunkOutcome {
                accum,
                hit_tag: Some(pos + rel as u64),
            });
        }
        pos += n as u64;
    }

    // If a token started inside this chunk and straddles `chunk_end`, finish it here.
    if carry_len > 0 && chunk_end < file_len {
        let tail_max =
            usize::try_from((file_len - chunk_end).min((MAX_TOKEN_LEN + 1) as u64)).unwrap();
        let mut tail = [0u8; MAX_TOKEN_LEN + 1];
        let mut filled = 0usize;
        while filled < tail_max {
            let n = file
                .read_at(&mut tail[filled..tail_max], chunk_end + filled as u64)
                .map_err(|_| BoundsError::Payload("point read failed"))?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        for (idx, &b) in tail[..filled].iter().enumerate() {
            if b == b'<' {
                let value = parse_coord(&carry[..carry_len], dtype)?;
                accum.push(value, limit)?;
                return Ok(ChunkOutcome {
                    accum,
                    hit_tag: Some(chunk_end + idx as u64),
                });
            }
            if b == b'&' {
                return Err(BoundsError::Payload("markup in point array"));
            }
            if b.is_ascii_whitespace() {
                let value = parse_coord(&carry[..carry_len], dtype)?;
                accum.push(value, limit)?;
                return Ok(ChunkOutcome {
                    accum,
                    hit_tag: None,
                });
            }
            if carry_len >= MAX_TOKEN_LEN {
                return Err(BoundsError::Payload("point token too long"));
            }
            carry[carry_len] = b;
            carry_len += 1;
        }
        if chunk_end + filled as u64 >= file_len {
            // Reached EOF without closing tag.
            return Err(BoundsError::Payload("truncated point array"));
        }
        return Err(BoundsError::Payload("point token too long"));
    }

    Ok(ChunkOutcome {
        accum,
        hit_tag: None,
    })
}

#[cfg(unix)]
fn read_exact_at(file: &File, mut buf: &mut [u8], mut offset: u64) -> Result<(), BoundsError> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        let n = file
            .read_at(buf, offset)
            .map_err(|_| BoundsError::Payload("point read failed"))?;
        if n == 0 {
            return Err(BoundsError::Payload("truncated point array"));
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_float_parsers_match_stdlib_bit_for_bit() {
        let cases = [
            "0",
            "-0",
            "+0",
            "0.0",
            "-0.0",
            "1",
            "-1",
            "+42",
            "0.5",
            "-0.125",
            "3.14159265358979",
            "-123456.7890123",
            "0.000000001234567",
            "999999999999999",
            "1.00000000000000",
            "1e-5",
            "-2.5E+12",
            "0.000000000000000000000001",
            "12345678901234567890.5",
            ".5",
            "-.25",
            "42.",
        ];
        for s in cases {
            let expected_f64: f64 = s.parse().unwrap();
            let got_f64 = parse_coord(s.as_bytes(), VtkDtype::Float64).unwrap();
            assert_eq!(
                got_f64.to_bits(),
                expected_f64.to_bits(),
                "f64 mismatch for {s}"
            );

            let expected_f32: f32 = s.parse().unwrap();
            let got_f32 = parse_coord(s.as_bytes(), VtkDtype::Float32).unwrap();
            assert_eq!(
                got_f32.to_bits(),
                f64::from(expected_f32).to_bits(),
                "f32 mismatch for {s}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn parallel_chunk_scanner_matches_buffered_across_odd_chunk_sizes() {
        let dir = std::env::temp_dir().join(format!(
            "isogaze-bounds-par-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("varied.vtu");
        let mut body = String::new();
        let mut expected = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
        let n_points = 500usize;
        for i in 0..n_points {
            let x = (i as f64) * 0.125 - 30.5;
            let y = -((i as f64) * 1e-3 + 1.5);
            let z = ((i % 17) as f64) * 1.23456789e2;
            expected[0][0] = expected[0][0].min(x);
            expected[0][1] = expected[0][1].max(x);
            expected[1][0] = expected[1][0].min(y);
            expected[1][1] = expected[1][1].max(y);
            expected[2][0] = expected[2][0].min(z);
            expected[2][1] = expected[2][1].max(z);
            if i % 5 == 0 {
                body.push_str(&format!("{x:.6} {y:e} {z:.8}\n"));
            } else {
                body.push_str(&format!("{x} {y} {z} "));
            }
        }
        // Trim trailing whitespace so the last digit is adjacent to `<`.
        let body = body.trim_end();
        let xml = format!(
            "<VTKFile type=\"UnstructuredGrid\"><UnstructuredGrid><Piece NumberOfPoints=\"{n_points}\" NumberOfCells=\"0\"><Points><DataArray type=\"Float64\" NumberOfComponents=\"3\" format=\"ascii\">{body}</DataArray></Points><Cells><DataArray type=\"Int64\" Name=\"connectivity\" format=\"ascii\"></DataArray><DataArray type=\"Int64\" Name=\"offsets\" format=\"ascii\"></DataArray><DataArray type=\"UInt8\" Name=\"types\" format=\"ascii\"></DataArray></Cells></Piece></UnstructuredGrid></VTKFile>"
        );
        std::fs::write(&path, &xml).unwrap();
        let payload_start = xml.find(body).unwrap() as u64;
        let payload_end = payload_start + body.len() as u64;
        let file = File::open(&path).unwrap();
        let file_len = xml.len() as u64;

        for chunk_bytes in [7u64, 13, 17, 64, 257, 1024] {
            let (bounds, end_pos) = scan_points_parallel_unix(
                &file,
                payload_start,
                file_len,
                n_points,
                VtkDtype::Float64,
                4,
                chunk_bytes,
                &CancellationToken::default(),
            )
            .unwrap();
            assert_eq!(end_pos, payload_end, "end_pos for chunk {chunk_bytes}");
            let bounds = bounds.unwrap();
            for axis in 0..3 {
                assert!(
                    (bounds[axis][0] - expected[axis][0]).abs() < 1e-6,
                    "min mismatch axis {axis} chunk {chunk_bytes}"
                );
                assert!(
                    (bounds[axis][1] - expected[axis][1]).abs() < 1e-6,
                    "max mismatch axis {axis} chunk {chunk_bytes}"
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
