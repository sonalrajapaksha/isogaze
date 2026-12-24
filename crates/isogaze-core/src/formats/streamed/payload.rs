use std::{
    io::{self, BufRead, Read, Seek, SeekFrom},
    ops::Range,
};

use crate::{NumericBuffer, VtkDtype, formats::xml_payload::Encoding};

use super::{Array, BAD, FILE_BUFFER, FormatError, Source, width};

const BLOCK_LIMIT: usize = 4 * 1024 * 1024;
const BLOCK_COUNT_LIMIT: usize = 1_048_576;

pub(super) enum Payload {
    Ascii(Range<u64>),
    Plain {
        start: u64,
        big: bool,
    },
    Vtu {
        range: Range<u64>,
        encoding: Encoding,
        base64: bool,
    },
}

struct BlockHeader {
    blocks: usize,
    stride: usize,
    tail: usize,
    total: usize,
}

fn input<'a>(
    source: &'a mut Source<'_>,
    range: &Range<u64>,
    encoded: bool,
) -> Result<Box<dyn Read + 'a>, FormatError> {
    if range.start > range.end || range.end > source.len {
        return Err(BAD);
    }
    source.file.seek(SeekFrom::Start(range.start))?;
    let file = (&mut source.file).take(range.end - range.start);
    if encoded {
        Ok(Box::new(Base64Reader::new(file)))
    } else {
        Ok(Box::new(file))
    }
}

fn word(reader: &mut dyn Read, encoding: Encoding) -> Result<usize, FormatError> {
    let value = if encoding.wide {
        let mut bytes = [0; 8];
        reader.read_exact(&mut bytes).map_err(|_| BAD)?;
        if encoding.big {
            u64::from_be_bytes(bytes)
        } else {
            u64::from_le_bytes(bytes)
        }
    } else {
        let mut bytes = [0; 4];
        reader.read_exact(&mut bytes).map_err(|_| BAD)?;
        u64::from(if encoding.big {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    usize::try_from(value).map_err(|_| BAD)
}

fn header(
    reader: &mut dyn Read,
    encoding: Encoding,
    physical: usize,
) -> Result<BlockHeader, FormatError> {
    let first = word(reader, encoding)?;
    let width = if encoding.wide { 8 } else { 4 };
    if !encoding.compression.present() {
        if first > physical.checked_sub(width).ok_or(BAD)? {
            return Err(BAD);
        }
        return Ok(BlockHeader {
            blocks: 0,
            stride: 0,
            tail: 0,
            total: first,
        });
    }
    let stride = word(reader, encoding)?;
    let tail = word(reader, encoding)?;
    if first > BLOCK_COUNT_LIMIT
        || first
            .checked_add(3)
            .and_then(|n| n.checked_mul(width))
            .is_none_or(|n| n > physical)
        || stride > BLOCK_LIMIT
        || tail > stride
        || (first > 0 && stride == 0)
    {
        return Err(BAD);
    }
    let tail = if tail == 0 { stride } else { tail };
    let total = if first == 0 {
        0
    } else {
        stride
            .checked_mul(first - 1)
            .and_then(|n| n.checked_add(tail))
            .ok_or(BAD)?
    };
    Ok(BlockHeader {
        blocks: first,
        stride,
        tail,
        total,
    })
}

fn block_size(
    reader: &mut dyn Read,
    encoding: Encoding,
    expected: usize,
) -> Result<usize, FormatError> {
    let compressed = word(reader, encoding)?;
    if compressed == 0
        || compressed > BLOCK_LIMIT + FILE_BUFFER
        || expected > compressed.saturating_mul(1032)
    {
        return Err(BAD);
    }
    Ok(compressed)
}

fn physical_length(range: &Range<u64>, base64: bool) -> Result<usize, FormatError> {
    let encoded =
        usize::try_from(range.end.checked_sub(range.start).ok_or(BAD)?).map_err(|_| BAD)?;
    Ok(if base64 {
        encoded.div_ceil(4).saturating_mul(3)
    } else {
        encoded
    })
}

impl Payload {
    pub(super) fn count(
        &self,
        source: &mut Source<'_>,
        dtype: VtkDtype,
    ) -> Result<usize, FormatError> {
        if let Self::Ascii(range) = self {
            return ascii(source, range, |_| Ok(()));
        }
        let Self::Vtu {
            range,
            encoding,
            base64,
        } = self
        else {
            return Err(BAD);
        };
        let physical = physical_length(range, *base64)?;
        let token = source.token;
        let mut reader = input(source, range, *base64)?;
        let head = header(reader.as_mut(), *encoding, physical)?;
        if encoding.compression.present() {
            let word_size = if encoding.wide { 8 } else { 4 };
            let mut occupied = (3 + head.blocks) * word_size;
            for i in 0..head.blocks {
                if i % 1024 == 0 {
                    crate::admission::ProductBudgets::check_cancelled(token)?;
                }
                let expected = if i + 1 == head.blocks {
                    head.tail
                } else {
                    head.stride
                };
                occupied = occupied
                    .checked_add(block_size(reader.as_mut(), *encoding, expected)?)
                    .ok_or(BAD)?;
                if occupied > physical {
                    return Err(BAD);
                }
            }
        }
        if !head.total.is_multiple_of(width(dtype)) {
            return Err(BAD);
        }
        Ok(head.total / width(dtype))
    }
}

#[derive(Clone, Copy)]
pub(super) enum Number {
    Signed(i64),
    Unsigned(u64),
    Single(f32),
    Float(f64),
}

impl Number {
    fn parse(dtype: VtkDtype, token: &str) -> Result<Self, FormatError> {
        macro_rules! cast {
            ($typename:ty, $variant:ident, $storage:ty) => {
                token
                    .parse::<$typename>()
                    .map(|value| Self::$variant(value as $storage))
            };
        }
        match dtype {
            VtkDtype::Int8 => cast!(i8, Signed, i64).map_err(|_| BAD),
            VtkDtype::Int16 => cast!(i16, Signed, i64).map_err(|_| BAD),
            VtkDtype::Int32 => cast!(i32, Signed, i64).map_err(|_| BAD),
            VtkDtype::Int64 => cast!(i64, Signed, i64).map_err(|_| BAD),
            VtkDtype::UInt8 => cast!(u8, Unsigned, u64).map_err(|_| BAD),
            VtkDtype::UInt16 => cast!(u16, Unsigned, u64).map_err(|_| BAD),
            VtkDtype::UInt32 => cast!(u32, Unsigned, u64).map_err(|_| BAD),
            VtkDtype::UInt64 => cast!(u64, Unsigned, u64).map_err(|_| BAD),
            VtkDtype::Float32 => cast!(f32, Single, f32).map_err(|_| BAD),
            VtkDtype::Float64 => cast!(f64, Float, f64).map_err(|_| BAD),
        }
    }
    pub fn unsigned(self) -> Result<u64, FormatError> {
        match self {
            Self::Unsigned(value) => Ok(value),
            Self::Signed(value) => u64::try_from(value).map_err(|_| BAD),
            Self::Single(_) | Self::Float(_) => Err(BAD),
        }
    }

    pub fn float(self) -> f64 {
        match self {
            Self::Unsigned(value) => value as f64,
            Self::Signed(value) => value as f64,
            Self::Single(value) => f64::from(value),
            Self::Float(value) => value,
        }
    }
}

fn each_value(
    dtype: VtkDtype,
    bytes: &[u8],
    big: bool,
    mut value: impl FnMut(Number) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    macro_rules! decode {
        ($size:literal, $type:ty, $variant:ident, $target:ty) => {{
            for &word in bytes.as_chunks::<$size>().0 {
                let next = if big {
                    <$type>::from_be_bytes(word)
                } else {
                    <$type>::from_le_bytes(word)
                };
                value(Number::$variant(next as $target))?;
            }
        }};
    }
    match dtype {
        VtkDtype::Int8 => decode!(1, i8, Signed, i64),
        VtkDtype::UInt8 => decode!(1, u8, Unsigned, u64),
        VtkDtype::Int16 => decode!(2, i16, Signed, i64),
        VtkDtype::UInt16 => decode!(2, u16, Unsigned, u64),
        VtkDtype::Int32 => decode!(4, i32, Signed, i64),
        VtkDtype::UInt32 => decode!(4, u32, Unsigned, u64),
        VtkDtype::Int64 => decode!(8, i64, Signed, i64),
        VtkDtype::UInt64 => decode!(8, u64, Unsigned, u64),
        VtkDtype::Float32 => decode!(4, f32, Single, f32),
        VtkDtype::Float64 => decode!(8, f64, Float, f64),
    }
    Ok(())
}

pub(super) fn read_typed(
    source: &mut Source<'_>,
    array: &Array,
    mut value: impl FnMut(usize, Number) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    let size = array.bytes()?;
    if let Payload::Ascii(range) = &array.payload {
        let mut index = 0;
        ascii(source, range, |token| {
            if index >= array.count {
                return Err(BAD);
            }
            value(index, Number::parse(array.dtype, token)?)?;
            index += 1;
            Ok(())
        })?;
        if index != array.count {
            return Err(BAD);
        }
        source.completed = source.completed.checked_add(size as u64).ok_or(BAD)?;
        return source.publish(false);
    }
    let mut rest = [0; 8];
    let mut carry = 0;
    let mut index = 0;
    let number_bytes = width(array.dtype);
    let (token, report) = (source.token, &mut *source.progress);
    let (mut completed, mut reported, total) = (source.completed, source.reported, source.total);
    let mut chunk = |mut bytes: &[u8], big: bool| {
        crate::admission::ProductBudgets::check_cancelled(token)?;
        completed = completed.checked_add(bytes.len() as u64).ok_or(BAD)?;
        if completed.saturating_sub(reported) >= 4 * 1024 * 1024 {
            report(super::ReadProgress { completed, total });
            reported = completed;
        }
        let mut next = |number| {
            value(index, number)?;
            index += 1;
            Ok(())
        };
        if carry != 0 {
            let amount = (number_bytes - carry).min(bytes.len());
            rest[carry..carry + amount].copy_from_slice(&bytes[..amount]);
            bytes = &bytes[amount..];
            carry += amount;
            if carry != number_bytes {
                return Ok(());
            }
            each_value(array.dtype, &rest[..number_bytes], big, &mut next)?;
        }
        let complete = bytes.len() / number_bytes * number_bytes;
        each_value(array.dtype, &bytes[..complete], big, &mut next)?;
        carry = bytes.len() - complete;
        rest[..carry].copy_from_slice(&bytes[complete..]);
        Ok(())
    };
    match &array.payload {
        Payload::Ascii(_) => return Err(BAD),
        Payload::Plain { start, big } => {
            let end = start.checked_add(size as u64).ok_or(BAD)?;
            if end > source.len {
                return Err(BAD);
            }
            source.file.seek(SeekFrom::Start(*start))?;
            read_bytes(&mut source.file, size, |bytes| chunk(bytes, *big))?;
        }
        Payload::Vtu {
            range,
            encoding,
            base64,
        } => {
            if range.start > range.end || range.end > source.len {
                return Err(BAD);
            }
            source.file.seek(SeekFrom::Start(range.start))?;
            let file = (&mut source.file).take(range.end - range.start);
            let mut reader: Box<dyn Read> = if *base64 {
                Box::new(Base64Reader::new(file))
            } else {
                Box::new(file)
            };
            let physical = physical_length(range, *base64)?;
            let head = header(reader.as_mut(), *encoding, physical)?;
            if head.total != size {
                return Err(BAD);
            }
            if encoding.compression.present() {
                let mut block_sizes = super::vector(head.blocks)?;
                for i in 0..head.blocks {
                    let expected = if i + 1 == head.blocks {
                        head.tail
                    } else {
                        head.stride
                    };
                    block_sizes.push(block_size(reader.as_mut(), *encoding, expected)?);
                }
                let mut compressed = Vec::new();
                let mut clear = Vec::new();
                for (i, size) in block_sizes.into_iter().enumerate() {
                    crate::admission::ProductBudgets::check_cancelled(token)?;
                    compressed.resize(size, 0);
                    reader.read_exact(&mut compressed).map_err(|_| BAD)?;
                    let expected = if i + 1 == head.blocks {
                        head.tail
                    } else {
                        head.stride
                    };
                    clear.resize(expected, 0);
                    encoding.compression.decode(&compressed, &mut clear)?;
                    for part in clear.chunks(FILE_BUFFER) {
                        chunk(part, encoding.big)?;
                    }
                }
            } else {
                read_bytes(reader.as_mut(), size, |bytes| chunk(bytes, encoding.big))?;
            }
        }
    }
    if carry != 0 || index != array.count {
        return Err(BAD);
    }
    source.completed = completed;
    source.reported = reported;
    Ok(())
}

fn ascii(
    source: &mut Source<'_>,
    range: &Range<u64>,
    mut token: impl FnMut(&str) -> Result<(), FormatError>,
) -> Result<usize, FormatError> {
    if range.start > range.end || range.end > source.len {
        return Err(BAD);
    }
    source.file.seek(SeekFrom::Start(range.start))?;
    let mut file = (&mut source.file).take(range.end - range.start);
    let mut word = [0u8; 256];
    let mut available = 0;
    let mut count = 0usize;
    loop {
        crate::admission::ProductBudgets::check_cancelled(source.token)?;
        let bytes = file.fill_buf()?;
        if bytes.is_empty() {
            if available != 0 {
                token(std::str::from_utf8(&word[..available]).map_err(|_| BAD)?)?;
                count = count.checked_add(1).ok_or(BAD)?;
            }
            break;
        }
        for &byte in bytes {
            if byte.is_ascii_whitespace() {
                if available != 0 {
                    token(std::str::from_utf8(&word[..available]).map_err(|_| BAD)?)?;
                    count = count.checked_add(1).ok_or(BAD)?;
                    available = 0;
                }
            } else {
                *word.get_mut(available).ok_or(BAD)? = byte;
                available += 1;
            }
        }
        let consumed = bytes.len();
        file.consume(consumed);
    }
    if file.limit() != 0 {
        return Err(BAD);
    }
    Ok(count)
}

fn read_bytes(
    reader: &mut dyn Read,
    mut size: usize,
    mut chunk: impl FnMut(&[u8]) -> Result<(), FormatError>,
) -> Result<(), FormatError> {
    let mut buffer = [0; FILE_BUFFER];
    while size != 0 {
        let amount = size.min(buffer.len());
        reader.read_exact(&mut buffer[..amount]).map_err(|_| BAD)?;
        chunk(&buffer[..amount])?;
        size -= amount;
    }
    Ok(())
}

pub(super) fn field(source: &mut Source<'_>, array: &Array) -> Result<NumericBuffer, FormatError> {
    macro_rules! typed {
        ($kind:ident, $variant:ident, $type:ty) => {{
            let mut values = super::vector(array.count)?;
            read_typed(source, array, |_, number| {
                let Number::$variant(number) = number else {
                    return Err(BAD);
                };
                values.push(number as $type);
                Ok(())
            })?;
            NumericBuffer::$kind(values.into())
        }};
    }
    Ok(match array.dtype {
        VtkDtype::Int8 => typed!(I8, Signed, i8),
        VtkDtype::UInt8 => typed!(U8, Unsigned, u8),
        VtkDtype::Int16 => typed!(I16, Signed, i16),
        VtkDtype::UInt16 => typed!(U16, Unsigned, u16),
        VtkDtype::Int32 => typed!(I32, Signed, i32),
        VtkDtype::UInt32 => typed!(U32, Unsigned, u32),
        VtkDtype::Int64 => typed!(I64, Signed, i64),
        VtkDtype::UInt64 => typed!(U64, Unsigned, u64),
        VtkDtype::Float32 => typed!(F32, Single, f32),
        VtkDtype::Float64 => typed!(F64, Float, f64),
    })
}

struct Base64Reader<R> {
    inner: R,
    input: Box<[u8; FILE_BUFFER]>,
    begin: usize,
    end: usize,
    pending: [u8; 3],
    pending_start: usize,
    pending_end: usize,
}

impl<R: Read> Base64Reader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            input: Box::new([0; FILE_BUFFER]),
            begin: 0,
            end: 0,
            pending: [0; 3],
            pending_start: 0,
            pending_end: 0,
        }
    }

    fn character(&mut self) -> io::Result<Option<u8>> {
        loop {
            if self.begin == self.end {
                self.end = self.inner.read(&mut *self.input)?;
                self.begin = 0;
                if self.end == 0 {
                    return Ok(None);
                }
            }
            let byte = self.input[self.begin];
            self.begin += 1;
            if !byte.is_ascii_whitespace() {
                return Ok(Some(byte));
            }
        }
    }

    fn quartet(&mut self) -> io::Result<bool> {
        let Some(a) = self.character()? else {
            return Ok(false);
        };
        let malformed = || io::Error::new(io::ErrorKind::InvalidData, "invalid VTK base64");
        let b = self.character()?.ok_or_else(malformed)?;
        let c = self.character()?.ok_or_else(malformed)?;
        let d = self.character()?.ok_or_else(malformed)?;
        let decode = |byte: u8| match byte {
            b'A'..=b'Z' => Ok(byte - b'A'),
            b'a'..=b'z' => Ok(byte - b'a' + 26),
            b'0'..=b'9' => Ok(byte - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(malformed()),
        };
        let a = decode(a)?;
        let b = decode(b)?;
        self.pending[0] = (a << 2) | (b >> 4);
        self.pending_start = 0;
        self.pending_end = 1;
        if c == b'=' && d == b'=' && b & 15 == 0 {
            return Ok(true);
        }
        let c = decode(c)?;
        self.pending[1] = (b << 4) | (c >> 2);
        self.pending_end = 2;
        if d == b'=' && c & 3 == 0 {
            return Ok(true);
        }
        self.pending[2] = (c << 6) | decode(d)?;
        self.pending_end = 3;
        Ok(true)
    }
}

impl<R: Read> Read for Base64Reader<R> {
    fn read(&mut self, mut out: &mut [u8]) -> io::Result<usize> {
        let initial = out.len();
        while !out.is_empty() {
            if self.pending_start == self.pending_end && !self.quartet()? {
                break;
            }
            let size = out.len().min(self.pending_end - self.pending_start);
            out[..size]
                .copy_from_slice(&self.pending[self.pending_start..self.pending_start + size]);
            self.pending_start += size;
            out = &mut out[size..];
        }
        Ok(initial - out.len())
    }
}
