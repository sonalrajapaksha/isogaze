use std::io::Read;

use flate2::bufread::ZlibDecoder;

use crate::{NumericBuffer, VtkDtype};

use super::FormatError;

const BAD: FormatError = FormatError::Malformed("invalid VTK binary array");
const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Clone, Copy)]
pub(super) enum Compression {
    None,
    Zlib,
    Lz4,
}

impl Compression {
    pub fn present(self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn decode(self, input: &[u8], output: &mut [u8]) -> Result<(), FormatError> {
        match self {
            Self::Zlib => {
                let mut decoder = ZlibDecoder::new(input);
                decoder.read_exact(output).map_err(|_| BAD)?;
                if decoder.read(&mut [0]).map_err(|_| BAD)? != 0
                    || decoder.total_in() != input.len() as u64
                {
                    return Err(BAD);
                }
            }
            Self::Lz4 => {
                if lz4_flex::block::decompress_into(input, output).map_err(|_| BAD)? != output.len()
                {
                    return Err(BAD);
                }
            }
            Self::None => return Err(BAD),
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Encoding {
    pub big: bool,
    pub wide: bool,
    pub compression: Compression,
}

impl Encoding {
    pub fn unpack(self, mut bytes: &[u8], budget: &mut usize) -> Result<Vec<u8>, FormatError> {
        let word = |bytes: &mut &[u8]| -> Result<usize, FormatError> {
            let value = if self.wide {
                let (value, rest) = bytes.split_first_chunk::<8>().ok_or(BAD)?;
                *bytes = rest;
                if self.big {
                    u64::from_be_bytes(*value)
                } else {
                    u64::from_le_bytes(*value)
                }
            } else {
                let (value, rest) = bytes.split_first_chunk::<4>().ok_or(BAD)?;
                *bytes = rest;
                u64::from(if self.big {
                    u32::from_be_bytes(*value)
                } else {
                    u32::from_le_bytes(*value)
                })
            };
            usize::try_from(value).map_err(|_| FormatError::Limit)
        };
        let first = word(&mut bytes)?;
        if !self.compression.present() {
            debit(budget, first)?;
            return Ok(bytes.get(..first).ok_or(BAD)?.to_vec());
        }

        let block_size = word(&mut bytes)?;
        let last_size = word(&mut bytes)?;
        let word_size = if self.wide { 8 } else { 4 };
        let header_size = first.checked_mul(word_size).ok_or(FormatError::Limit)?;
        let (mut sizes, mut blocks) = bytes.split_at_checked(header_size).ok_or(BAD)?;
        if first == 0 {
            return Ok(Vec::new());
        }
        if block_size == 0 || last_size > block_size {
            return Err(BAD);
        }
        let final_size = if last_size == 0 {
            block_size
        } else {
            last_size
        };
        let size = block_size
            .checked_mul(first - 1)
            .and_then(|n| n.checked_add(final_size))
            .ok_or(FormatError::Limit)?;
        debit(budget, size)?;
        let mut output = Vec::with_capacity(size);
        for block in 0..first {
            let size = word(&mut sizes)?;
            let (input, remaining) = blocks.split_at_checked(size).ok_or(BAD)?;
            blocks = remaining;
            let expected = if block == first - 1 {
                final_size
            } else {
                block_size
            };
            let start = output.len();
            output.resize(start + expected, 0);
            self.compression.decode(input, &mut output[start..])?;
        }
        Ok(output)
    }
}

pub(super) fn debit(budget: &mut usize, bytes: usize) -> Result<(), FormatError> {
    *budget = budget.checked_sub(bytes).ok_or(FormatError::Limit)?;
    Ok(())
}

pub(super) fn base64(input: &[u8]) -> Result<Vec<u8>, FormatError> {
    const fn decode_table() -> [u8; 256] {
        let mut table = [255; 256];
        let mut i = 0;
        while i < BASE64.len() {
            table[BASE64[i] as usize] = i as u8;
            i += 1;
        }
        table
    }
    const VALUES: [u8; 256] = decode_table();
    let mut bytes = input
        .iter()
        .copied()
        .filter(|byte| !byte.is_ascii_whitespace());
    let mut output = Vec::with_capacity(input.len() / 4 * 3);
    while let Some(first) = bytes.next() {
        let [second, third, fourth] = [
            bytes.next().ok_or(BAD)?,
            bytes.next().ok_or(BAD)?,
            bytes.next().ok_or(BAD)?,
        ];
        let [a, b, c, d] = [first, second, third, fourth].map(|byte| VALUES[byte as usize]);
        if a == 255 || b == 255 {
            return Err(BAD);
        }
        output.push((a << 2) | (b >> 4));
        if third == b'=' && fourth == b'=' && b & 15 == 0 {
            continue;
        }
        if c == 255 {
            return Err(BAD);
        }
        output.push((b << 4) | (c >> 2));
        if fourth == b'=' && c & 3 == 0 {
            continue;
        }
        if d == 255 {
            return Err(BAD);
        }
        output.push((c << 6) | d);
    }
    Ok(output)
}

pub(super) fn dtype(raw: &str) -> Result<VtkDtype, FormatError> {
    Ok(match raw {
        "Int8" => VtkDtype::Int8,
        "UInt8" => VtkDtype::UInt8,
        "Int16" => VtkDtype::Int16,
        "UInt16" => VtkDtype::UInt16,
        "Int32" => VtkDtype::Int32,
        "UInt32" => VtkDtype::UInt32,
        "Int64" => VtkDtype::Int64,
        "UInt64" => VtkDtype::UInt64,
        "Float32" => VtkDtype::Float32,
        "Float64" => VtkDtype::Float64,
        _ => return Err(FormatError::Unsupported("unknown VTK numeric type")),
    })
}

pub(super) fn width(dtype: VtkDtype) -> usize {
    match dtype {
        VtkDtype::Int8 | VtkDtype::UInt8 => 1,
        VtkDtype::Int16 | VtkDtype::UInt16 => 2,
        VtkDtype::Int32 | VtkDtype::UInt32 | VtkDtype::Float32 => 4,
        _ => 8,
    }
}

pub(super) fn binary(
    dtype: VtkDtype,
    bytes: &[u8],
    big: bool,
) -> Result<NumericBuffer, FormatError> {
    if !bytes.len().is_multiple_of(width(dtype)) {
        return Err(BAD);
    }
    macro_rules! read_bytes {
        ($kind:ident, $type:ty, $width:expr) => {{
            let values: Vec<_> = bytes
                .as_chunks::<$width>()
                .0
                .iter()
                .map(|&bytes| {
                    if big {
                        <$type>::from_be_bytes(bytes)
                    } else {
                        <$type>::from_le_bytes(bytes)
                    }
                })
                .collect();
            NumericBuffer::$kind(values.into())
        }};
    }
    Ok(match dtype {
        VtkDtype::Int8 => read_bytes!(I8, i8, 1),
        VtkDtype::UInt8 => NumericBuffer::U8(bytes.into()),
        VtkDtype::Int16 => read_bytes!(I16, i16, 2),
        VtkDtype::UInt16 => read_bytes!(U16, u16, 2),
        VtkDtype::Int32 => read_bytes!(I32, i32, 4),
        VtkDtype::UInt32 => read_bytes!(U32, u32, 4),
        VtkDtype::Int64 => read_bytes!(I64, i64, 8),
        VtkDtype::UInt64 => read_bytes!(U64, u64, 8),
        VtkDtype::Float32 => read_bytes!(F32, f32, 4),
        VtkDtype::Float64 => read_bytes!(F64, f64, 8),
    })
}

pub(super) fn unsigned(values: NumericBuffer) -> Result<Vec<u64>, FormatError> {
    macro_rules! convert {
        ($values:expr) => {
            $values
                .iter()
                .map(|&value| u64::try_from(value).map_err(|_| BAD))
                .collect()
        };
    }
    match values {
        NumericBuffer::U64(values) => Ok(values.to_vec()),
        NumericBuffer::I64(values) => convert!(values),
        NumericBuffer::U32(values) => convert!(values),
        NumericBuffer::I32(values) => convert!(values),
        NumericBuffer::U16(values) => convert!(values),
        NumericBuffer::I16(values) => convert!(values),
        NumericBuffer::U8(values) => convert!(values),
        NumericBuffer::I8(values) => convert!(values),
        _ => Err(BAD),
    }
}
