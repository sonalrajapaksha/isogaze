use std::{collections::HashMap, sync::Arc};

use crate::{Association, Dataset, Field, NumericBuffer};

use super::{FormatError, MAX_POINTS, Mesh, dataset};

const INVALID: FormatError = FormatError::Malformed("invalid CalculiX FRD record");
const MAX_FRAMES: usize = 256;
const MAX_FIELDS: usize = 128;
const MAX_SCALARS: usize = 6 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct FrdFrame {
    pub step: u32,
    pub increment: u32,
    pub time: f64,
    pub dataset: Arc<Dataset>,
}

#[derive(Clone, Copy)]
enum Encoding {
    ShortAscii,
    LongAscii,
    BinaryFloat,
    BinaryDouble,
}

impl Encoding {
    fn from_header(header: &str, has_number: bool) -> Result<Self, FormatError> {
        if !has_number {
            return Ok(Self::LongAscii);
        }
        match header.split_ascii_whitespace().last() {
            Some("0") => Ok(Self::ShortAscii),
            Some("1") => Ok(Self::LongAscii),
            Some("2") => Ok(Self::BinaryFloat),
            Some("3") => Ok(Self::BinaryDouble),
            _ => Err(FormatError::Unsupported("unknown FRD encoding")),
        }
    }

    fn id_width(self) -> usize {
        if matches!(self, Self::ShortAscii) {
            5
        } else {
            10
        }
    }

    fn is_binary(self) -> bool {
        matches!(self, Self::BinaryFloat | Self::BinaryDouble)
    }
}

struct Input<'a> {
    rest: &'a [u8],
}

impl<'a> Input<'a> {
    fn line(&mut self) -> Result<&'a str, FormatError> {
        if self.rest.is_empty() {
            return Err(INVALID);
        }
        let end = memchr::memchr(b'\n', self.rest).unwrap_or(self.rest.len());
        let (line, tail) = self.rest.split_at(end);
        self.rest = tail.strip_prefix(b"\n").unwrap_or(tail);
        std::str::from_utf8(line)
            .map(|line| line.trim_end())
            .map_err(|_| INVALID)
    }

    fn word<const N: usize>(&mut self) -> Result<[u8; N], FormatError> {
        let (value, rest) = self.rest.split_first_chunk::<N>().ok_or(INVALID)?;
        self.rest = rest;
        Ok(*value)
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

    fn records(
        &mut self,
        encoding: Encoding,
        count: Option<usize>,
        components: usize,
        mut insert: impl FnMut(u64, &[f64]) -> Result<(), FormatError>,
    ) -> Result<(), FormatError> {
        let mut values = vec![0.0; components];
        if encoding.is_binary() {
            for _ in 0..count.ok_or(INVALID)? {
                let tag = self.integer()?;
                for value in &mut values {
                    *value = self.real(encoding)?;
                }
                insert(tag, &values)?;
            }
            return Ok(());
        }
        let mut rows = 0;
        loop {
            let row = self.line()?;
            if row.trim() == "-3" {
                break;
            }
            let row = row.strip_prefix(" -1").ok_or(INVALID)?;
            let (id, mut data) = row.split_at_checked(encoding.id_width()).ok_or(INVALID)?;
            let tag = parse(id)?;
            for (index, value) in values.iter_mut().enumerate() {
                if index != 0 && data.trim().is_empty() {
                    let continuation = self.line()?.strip_prefix(" -2").ok_or(INVALID)?;
                    data = continuation;
                }
                let (token, tail) = data.split_at_checked(12).ok_or(INVALID)?;
                *value = real(token)?;
                data = tail;
            }
            if !data.trim().is_empty() {
                return Err(INVALID);
            }
            insert(tag, &values)?;
            rows += 1;
            if count.is_some_and(|count| rows > count) {
                return Err(INVALID);
            }
        }
        if count.is_some_and(|count| rows != count) {
            return Err(INVALID);
        }
        Ok(())
    }

    fn cells(
        &mut self,
        mesh: &mut Mesh,
        ids: &HashMap<u64, u64>,
        encoding: Encoding,
        count: Option<usize>,
    ) -> Result<(), FormatError> {
        let mut rows = 0;
        loop {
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
            let (kind, size) = match shape {
                1 => (12, 8),
                2 => (13, 6),
                3 => (10, 4),
                7 => (5, 3),
                9 => (9, 4),
                11 => (3, 2),
                _ => {
                    return Err(FormatError::Unsupported(
                        "FRD requires supported linear elements",
                    ));
                }
            };
            let mut indices = [0; 8];
            if encoding.is_binary() {
                for index in &mut indices[..size] {
                    *index = *ids.get(&self.integer()?).ok_or(INVALID)?;
                }
            } else {
                let mut row = self.line()?.strip_prefix(" -2").ok_or(INVALID)?;
                for index in &mut indices[..size] {
                    let (id, rest) = row.split_at_checked(encoding.id_width()).ok_or(INVALID)?;
                    *index = *ids.get(&parse(id)?).ok_or(INVALID)?;
                    row = rest;
                }
                if !row.trim().is_empty() {
                    return Err(INVALID);
                }
            }
            mesh.cell(kind, &indices[..size])?;
            rows += 1;
            if count.is_some_and(|count| rows > count) {
                return Err(INVALID);
            }
        }
        if count.is_some_and(|count| rows != count) {
            return Err(INVALID);
        }
        Ok(())
    }
}

fn parse<T: std::str::FromStr>(value: &str) -> Result<T, FormatError> {
    value.trim().parse().map_err(|_| INVALID)
}

fn finite(value: f64) -> Result<f64, FormatError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(INVALID)
    }
}

fn real(value: &str) -> Result<f64, FormatError> {
    if value.contains(['D', 'd']) {
        finite(parse(&value.replace(['D', 'd'], "E"))?)
    } else {
        finite(parse(value)?)
    }
}

struct Step {
    mode: Option<u32>,
    increment: u32,
    step: u32,
    time: f64,
    fields: Vec<Field>,
}

fn field(name: String, components: usize, values: Vec<f64>) -> Field {
    Field {
        name,
        association: Association::Point,
        components,
        values: NumericBuffer::F64(values.into()),
    }
}

fn derive(name: &str, values: &[f64], components: usize) -> Option<Field> {
    match (name, components) {
        ("DISP" | "FORC", 3) => Some(field(
            format!("{name} magnitude"),
            1,
            values
                .chunks_exact(3)
                .map(|v| {
                    if v.iter().all(|x| x.is_finite()) {
                        v[0].hypot(v[1]).hypot(v[2])
                    } else {
                        f64::NAN
                    }
                })
                .collect(),
        )),
        ("STRESS" | "STRESSR", 6) => Some(field(
            format!("{name} von Mises"),
            1,
            values
                .chunks_exact(6)
                .map(|v| {
                    if v.iter().any(|x| !x.is_finite()) {
                        return f64::NAN;
                    }
                    let scale = v.iter().map(|x| x.abs()).fold(0.0, f64::max);
                    if scale == 0.0 {
                        return 0.0;
                    }
                    let [x, y, z, xy, yz, zx] = std::array::from_fn(|i| v[i] / scale);
                    scale
                        * (0.5 * ((x - y).powi(2) + (y - z).powi(2) + (z - x).powi(2))
                            + 3.0 * (xy * xy + yz * yz + zx * zx))
                            .sqrt()
                })
                .collect(),
        )),
        _ => None,
    }
}

fn read_field(
    input: &mut Input<'_>,
    ids: &HashMap<u64, u64>,
    header: &str,
    scalar_count: &mut usize,
    step: &mut Step,
) -> Result<(), FormatError> {
    let mut columns = header.split_ascii_whitespace();
    columns.next();
    let _result_id: u32 = parse(columns.next().ok_or(INVALID)?)?;
    let _time = real(columns.next().ok_or(INVALID)?)?;
    let rows: usize = parse(columns.next().ok_or(INVALID)?)?;
    if rows > ids.len() {
        return Err(INVALID);
    }
    let encoding = Encoding::from_header(header, true)?;
    let mut header = input
        .line()?
        .strip_prefix(" -4")
        .ok_or(INVALID)?
        .split_ascii_whitespace();
    let name = header.next().ok_or(INVALID)?;
    let declared: usize = parse(header.next().ok_or(INVALID)?)?;
    if !(1..=64).contains(&declared)
        || name.len() > 32
        || step.fields.len() >= MAX_FIELDS
        || step.fields.iter().any(|existing| existing.name == name)
    {
        return Err(INVALID);
    }
    let mut components = 0;
    let mut component_names = Vec::new();
    for _ in 0..declared {
        let mut component = input
            .line()?
            .strip_prefix(" -5")
            .ok_or(INVALID)?
            .split_ascii_whitespace();
        let component_name = component.next().ok_or(INVALID)?;
        if component_name != "ALL" {
            components += 1;
            component_names.push(component_name);
        }
    }
    if components == 0
        || (name == "STRESS" && component_names != ["SXX", "SYY", "SZZ", "SXY", "SYZ", "SZX"])
    {
        return Err(FormatError::Unsupported(
            "unknown FRD result component layout",
        ));
    }
    let total = ids
        .len()
        .checked_mul(components)
        .ok_or(FormatError::Limit)?;
    let derived_count = if matches!(
        (name, components),
        ("DISP" | "FORC", 3) | ("STRESS" | "STRESSR", 6)
    ) {
        ids.len()
    } else {
        0
    };
    *scalar_count = scalar_count
        .checked_add(total + derived_count)
        .filter(|&n| n <= MAX_SCALARS)
        .ok_or(FormatError::Limit)?;
    let mut values = vec![f64::NAN; total];
    let mut seen = vec![false; ids.len()];
    input.records(encoding, Some(rows), components, |tag, tuple| {
        let index = *ids.get(&tag).ok_or(INVALID)? as usize;
        if std::mem::replace(&mut seen[index], true) {
            return Err(INVALID);
        }
        values[index * components..(index + 1) * components].copy_from_slice(tuple);
        Ok(())
    })?;
    let derived = derive(name, &values, components);
    step.fields.push(field(name.into(), components, values));
    step.fields.extend(derived);
    Ok(())
}

pub(super) fn parse_frames(bytes: &[u8], generation: u64) -> Result<Vec<FrdFrame>, FormatError> {
    let mut input = Input { rest: bytes };
    let mut mesh = Mesh::default();
    let mut ids = HashMap::new();
    let mut steps: Vec<Step> = Vec::new();
    let mut nodes = false;
    let mut cells = false;
    let mut identity = None;
    let mut mode = None;
    let mut scalar_count = 0;
    loop {
        let row = input.line()?.trim();
        let mut columns = row.split_ascii_whitespace();
        match columns.next() {
            Some("2C") if !nodes => {
                let count = columns.next().map(parse::<usize>).transpose()?;
                if count.is_some_and(|n| n > MAX_POINTS) {
                    return Err(FormatError::Limit);
                }
                let encoding = Encoding::from_header(row, count.is_some())?;
                input.records(encoding, count, 3, |id, tuple| {
                    let index = mesh.point(tuple.try_into().map_err(|_| INVALID)?)?;
                    if ids.insert(id, index).is_some() {
                        return Err(INVALID);
                    }
                    Ok(())
                })?;
                nodes = true;
            }
            Some("3C") if nodes && !cells => {
                let count = columns.next().map(parse::<usize>).transpose()?;
                let encoding = Encoding::from_header(row, count.is_some())?;
                input.cells(&mut mesh, &ids, encoding, count)?;
                cells = true;
            }
            Some("1PSTEP") if cells => {
                let _dataset: u32 = parse(columns.next().ok_or(INVALID)?)?;
                let increment: u32 = parse(columns.next().ok_or(INVALID)?)?;
                let step: u32 = parse(columns.next().ok_or(INVALID)?)?;
                identity = Some((step, increment));
            }
            Some("1PMODE") if cells => {
                mode = Some(parse(columns.next().ok_or(INVALID)?)?);
            }
            Some("100CL" | "100C") if cells => {
                let number: u32 = parse(columns.next().ok_or(INVALID)?)?;
                let time = real(columns.next().ok_or(INVALID)?)?;
                let (step, increment) = identity.take().unwrap_or((number, 0));
                let mode = mode.take();
                if !steps.last().is_some_and(|last| {
                    (last.step, last.increment, last.mode) == (step, increment, mode)
                        && last.time == time
                }) {
                    if steps.len() == MAX_FRAMES {
                        return Err(FormatError::Limit);
                    }
                    steps.push(Step {
                        mode,
                        step,
                        increment,
                        time,
                        fields: Vec::new(),
                    });
                }
                read_field(
                    &mut input,
                    &ids,
                    row,
                    &mut scalar_count,
                    steps.last_mut().ok_or(INVALID)?,
                )?;
            }
            Some("9999") if identity.is_none() => break,
            Some(record)
                if record.starts_with("1U")
                    || record == "1C"
                    || (record.starts_with("1P") && record != "1PSTEP") => {}
            None => {}
            _ => return Err(INVALID),
        }
    }
    if !nodes || !cells || mesh.points.is_empty() || !input.rest.iter().all(u8::is_ascii_whitespace)
    {
        return Err(INVALID);
    }
    let base = dataset(mesh, generation)?;
    if steps.is_empty() {
        return Ok(vec![FrdFrame {
            step: 0,
            increment: 0,
            time: 0.0,
            dataset: Arc::new(base),
        }]);
    }
    steps
        .into_iter()
        .enumerate()
        .map(|(index, step)| {
            let mut frame = base.clone();
            frame.source_generation = generation
                .checked_add(index as u64)
                .ok_or(FormatError::Limit)?;
            frame.fields = step.fields.into();
            Ok(FrdFrame {
                step: step.step,
                increment: step.increment,
                time: step.time,
                dataset: Arc::new(frame),
            })
        })
        .collect()
}
