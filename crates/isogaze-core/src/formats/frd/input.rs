use std::io::BufRead;

use crate::{admission::ProductBudgets, graph::CancellationToken};

use super::{Encoding, FormatError, INVALID, finite, parse, real};
use crate::formats::{
    ReadProgress,
    element_order::{self, ElementLayout},
};

const RECORD_LIMIT: usize = 1024;
const PROGRESS_BYTES: u64 = 4 * 1024 * 1024;

pub(super) struct Input<'a, R> {
    reader: R,
    line: Vec<u8>,
    pub(super) remaining: u64,
    consumed: u64,
    reported: u64,
    total: u64,
    cancellation: &'a CancellationToken,
    progress: &'a mut dyn FnMut(ReadProgress),
}

impl<'a, R: BufRead> Input<'a, R> {
    pub(super) fn new(
        reader: R,
        len: u64,
        phase: u64,
        total: u64,
        cancellation: &'a CancellationToken,
        progress: &'a mut dyn FnMut(ReadProgress),
    ) -> Self {
        Self {
            reader,
            line: Vec::new(),
            remaining: len,
            consumed: phase,
            reported: phase,
            total,
            cancellation,
            progress,
        }
    }

    pub(super) fn skip_marker(&mut self) -> Result<(), FormatError> {
        if self.reader.fill_buf()?.starts_with(b"\xEF\xBB\xBF") {
            self.reader.consume(3);
            self.advance(3)?;
        }
        Ok(())
    }

    fn advance(&mut self, bytes: usize) -> Result<(), FormatError> {
        self.remaining = self.remaining.checked_sub(bytes as u64).ok_or(INVALID)?;
        self.consumed += bytes as u64;
        if self.consumed - self.reported >= PROGRESS_BYTES {
            self.publish()?;
        }
        Ok(())
    }

    pub(super) fn publish(&mut self) -> Result<(), FormatError> {
        ProductBudgets::check_cancelled(self.cancellation)?;
        (self.progress)(ReadProgress {
            completed: self.consumed,
            total: self.total,
        });
        self.reported = self.consumed;
        Ok(())
    }

    pub(super) fn line(&mut self) -> Result<&str, FormatError> {
        ProductBudgets::check_cancelled(self.cancellation)?;
        if self.remaining == 0 {
            return Err(INVALID);
        }
        self.line.clear();
        loop {
            let buffer = self.reader.fill_buf()?;
            if buffer.is_empty() {
                return Err(INVALID);
            }
            let scan = buffer.len().min(RECORD_LIMIT + 1 - self.line.len());
            let newline = memchr::memchr(b'\n', &buffer[..scan]);
            let length = newline.unwrap_or(scan);
            if self.line.len() + length > RECORD_LIMIT {
                return Err(FormatError::Limit);
            }
            self.line.extend_from_slice(&buffer[..length]);
            let consumed = length + usize::from(newline.is_some());
            self.reader.consume(consumed);
            self.advance(consumed)?;
            if newline.is_some() || self.remaining == 0 {
                break;
            }
        }
        std::str::from_utf8(&self.line)
            .map(str::trim_end)
            .map_err(|_| INVALID)
    }

    fn word<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let mut bytes = [0; N];
        if self.remaining < N as u64 {
            return Err(INVALID);
        }
        self.reader.read_exact(&mut bytes)?;
        self.advance(N)?;
        Ok(bytes)
    }

    pub(super) fn finish(&mut self) -> Result<(), FormatError> {
        while self.remaining != 0 {
            if !self.line()?.bytes().all(|byte| byte.is_ascii_whitespace()) {
                return Err(INVALID);
            }
        }
        self.publish()
    }
    fn integer(&mut self) -> Result<u64, FormatError> {
        let bytes = self.word::<4>()?;
        let value = i32::from_le_bytes(bytes);
        u64::try_from(value).map_err(|_| INVALID)
    }

    fn real(&mut self, encoding: Encoding) -> Result<f64, FormatError> {
        let value = if matches!(encoding, Encoding::BinaryDouble) {
            let bytes = self.word::<8>()?;
            f64::from_le_bytes(bytes)
        } else {
            let bytes = self.word::<4>()?;
            f64::from(f32::from_le_bytes(bytes))
        };
        finite(value)
    }

    pub(super) fn records(
        &mut self,
        encoding: Encoding,
        count: Option<usize>,
        components: usize,
        mut insert: impl FnMut(u64, &[f64]) -> Result<(), FormatError>,
    ) -> Result<usize, FormatError> {
        let mut storage = [0.0; 64];
        let values = &mut storage[..components];
        if encoding.is_binary() {
            let count = count.ok_or(INVALID)?;
            let width = if matches!(encoding, Encoding::BinaryDouble) {
                8
            } else {
                4
            };
            self.check_count(count, 4 + components * width)?;
            for row in 0..count {
                if row.is_multiple_of(4096) {
                    ProductBudgets::check_cancelled(self.cancellation)?;
                }
                let tag = self.integer()?;
                for value in &mut *values {
                    *value = self.real(encoding)?;
                }
                insert(tag, values)?;
            }
            return Ok(count);
        }
        let mut rows = 0usize;
        loop {
            let line = self.line()?;
            if line.trim() == "-3" {
                break;
            }
            let row = line.strip_prefix(" -1").ok_or(INVALID)?;
            let (id, data) = row.split_at_checked(encoding.id_width()).ok_or(INVALID)?;
            let tag = parse(id)?;
            let mut written = row_values(data, values)?;
            while written < values.len() {
                let continuation = self.line()?.strip_prefix(" -2").ok_or(INVALID)?;
                written += row_values(continuation, &mut values[written..])?;
            }
            insert(tag, values)?;
            rows += 1;
            if count.is_some_and(|count| rows > count) {
                return Err(INVALID);
            }
        }
        if count.is_some_and(|count| rows != count) {
            return Err(INVALID);
        }
        Ok(rows)
    }

    pub(super) fn cells(
        &mut self,
        encoding: Encoding,
        count: Option<usize>,
        mut insert: impl FnMut(ElementLayout, &mut [u64]) -> Result<(), FormatError>,
    ) -> Result<usize, FormatError> {
        if let Some(count) = count {
            self.check_count(count, if encoding.is_binary() { 20 } else { 4 })?;
        }
        let mut rows = 0usize;
        loop {
            if rows.is_multiple_of(4096) {
                ProductBudgets::check_cancelled(self.cancellation)?;
            }
            let shape = if encoding.is_binary() {
                if Some(rows) == count {
                    break;
                }
                let _id = self.integer()?;
                let shape = self.integer()?;
                let _group = self.integer()?;
                let _material = self.integer()?;
                shape
            } else {
                let line = self.line()?;
                if line.trim() == "-3" {
                    break;
                }
                let mut columns = line
                    .strip_prefix(" -1")
                    .ok_or(INVALID)?
                    .split_ascii_whitespace();
                let _id: u64 = parse(columns.next().ok_or(INVALID)?)?;
                parse(columns.next().ok_or(INVALID)?)?
            };
            let layout = element_order::frd(shape)?;
            let mut indices = [0; crate::shape::MAX_NODES];
            let indices = &mut indices[..layout.count()];
            if encoding.is_binary() {
                for index in &mut *indices {
                    *index = self.integer()?;
                }
            } else {
                let mut filled = 0;
                while filled < indices.len() {
                    let mut row = self.line()?.strip_prefix(" -2").ok_or(INVALID)?;
                    let before = filled;
                    while !row.trim().is_empty() {
                        let (id, rest) =
                            row.split_at_checked(encoding.id_width()).ok_or(INVALID)?;
                        *indices.get_mut(filled).ok_or(INVALID)? = parse(id)?;
                        filled += 1;
                        row = rest;
                    }
                    if before == filled {
                        return Err(INVALID);
                    }
                }
            }
            insert(layout, indices)?;
            rows += 1;
            if count.is_some_and(|count| rows > count) {
                return Err(INVALID);
            }
        }
        if count.is_some_and(|count| rows != count) {
            return Err(INVALID);
        }
        Ok(rows)
    }

    pub(super) fn check_count(
        &self,
        count: usize,
        minimum_width: usize,
    ) -> Result<(), FormatError> {
        if count
            .checked_mul(minimum_width)
            .is_none_or(|bytes| bytes as u64 > self.remaining)
        {
            return Err(INVALID);
        }
        Ok(())
    }
}

fn row_values(mut row: &str, values: &mut [f64]) -> Result<usize, FormatError> {
    let mut read = 0;
    while !row.trim().is_empty() {
        let (value, tail) = row.split_at_checked(12).ok_or(INVALID)?;
        *values.get_mut(read).ok_or(INVALID)? = real(value)?;
        read += 1;
        row = tail;
    }
    if read == 0 {
        return Err(INVALID);
    }
    Ok(read)
}
