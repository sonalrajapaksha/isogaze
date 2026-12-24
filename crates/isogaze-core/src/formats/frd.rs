mod input;

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::{self, BufRead, BufReader, Cursor, Seek},
    path::Path,
    sync::Arc,
};

use input::Input;

use crate::{
    Association, Dataset, Field, ModeShape, NumericBuffer,
    admission::{ProductBudgets, SourceAdmission, SourceEstimate},
    graph::CancellationToken,
    resources::Resources,
};

use super::{FormatError, MAX_INDICES, MAX_POINTS, Mesh, ReadProgress, dataset, streamed};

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
    mode: Option<ModeShape>,
    increment: u32,
    step: u32,
    time: f64,
    fields: Vec<Field>,
    names: Vec<String>,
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
    input: &mut Input<'_, impl BufRead>,
    ids: Option<&HashMap<u64, u64>>,
    result: (usize, Encoding),
    sizing: &mut Sizing,
    limits: &Sizing,
    step: &mut Step,
) -> Result<(), FormatError> {
    let (rows, encoding) = result;
    if rows > sizing.points {
        return Err(INVALID);
    }
    let mut header = input
        .line()?
        .strip_prefix(" -4")
        .ok_or(INVALID)?
        .split_ascii_whitespace();
    let name = header.next().ok_or(INVALID)?.to_owned();
    let declared: usize = parse(header.next().ok_or(INVALID)?)?;
    if !(1..=64).contains(&declared)
        || name.len() > 32
        || step.names.len() >= MAX_FIELDS
        || step.names.contains(&name)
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
            component_names.push(component_name.to_owned());
        }
    }
    if components == 0
        || (name == "STRESS" && component_names != ["SXX", "SYY", "SZZ", "SXY", "SYZ", "SZX"])
    {
        return Err(FormatError::Unsupported(
            "unknown FRD result component layout",
        ));
    }
    let total = sizing
        .points
        .checked_mul(components)
        .ok_or(FormatError::Limit)?;
    let derived_suffix = match (name.as_str(), components) {
        ("DISP" | "FORC", 3) => Some("magnitude"),
        ("STRESS" | "STRESSR", 6) => Some("von Mises"),
        _ => None,
    };
    let derived_count = usize::from(derived_suffix.is_some()) * sizing.points;
    let required = total.checked_add(derived_count).ok_or(FormatError::Limit)?;
    sizing.scalars = sizing
        .scalars
        .checked_add(required)
        .filter(|&n| n <= limits.scalars)
        .ok_or(FormatError::Limit)?;
    step.names.push(name.clone());
    if let Some(suffix) = derived_suffix {
        let derived_name = format!("{name} {suffix}");
        if step.names.contains(&derived_name) {
            return Err(INVALID);
        }
        step.names.push(derived_name);
    }
    let Some(ids) = ids else {
        input.records(encoding, Some(rows), components, |_, _| Ok(()))?;
        return Ok(());
    };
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
    let derived = derive(&name, &values, components);
    step.fields.push(field(name, components, values));
    step.fields.extend(derived);
    Ok(())
}

#[derive(Default)]
struct Sizing {
    points: usize,
    cells: usize,
    indices: usize,
    scalars: usize,
}

impl Sizing {
    fn geometry_bytes(&self) -> u64 {
        (self.points as u64 * 24)
            .saturating_add(self.cells as u64 * 9)
            .saturating_add(self.indices as u64 * 8)
    }

    fn field_bytes(&self) -> u64 {
        self.scalars as u64 * 8
    }

    fn estimate(&self) -> Resources {
        let peak = self
            .geometry_bytes()
            .saturating_add(self.field_bytes())
            .saturating_mul(2)
            .saturating_add(self.points as u64 * 64)
            .saturating_add(24 << 20);
        let estimate = SourceEstimate {
            points: self.points as u64,
            cells: self.cells as u64,
            file_bytes: self.field_bytes(),
        };
        Resources {
            memory: peak,
            shared: estimate.first_picture(),
            ..Resources::default()
        }
    }
}

fn scan(
    mut input: Input<'_, impl BufRead>,
    limits: &Sizing,
    mut mesh: Option<&mut Mesh>,
) -> Result<(Sizing, Vec<Step>), FormatError> {
    let mut sizing = Sizing::default();
    let mut ids = HashMap::new();
    let decode = mesh.is_some();
    if let Some(mesh) = &mesh {
        ids.try_reserve(mesh.points.capacity())
            .map_err(|_| FormatError::Limit)?;
    }
    let mut steps: Vec<Step> = Vec::new();
    let mut nodes = false;
    let mut cells = false;
    let mut identity = None;
    let mut mode = None;
    input.skip_marker()?;
    loop {
        let line = input.line()?;
        let row = line.trim();
        let mut columns = row.split_ascii_whitespace();
        match columns.next() {
            Some("2C") if !nodes => {
                let count = columns.next().map(parse::<usize>).transpose()?;
                let encoding = Encoding::from_header(row, count.is_some())?;
                if let Some(count) = count {
                    if count > limits.points {
                        return Err(FormatError::Limit);
                    }
                    input.check_count(count, 4)?;
                }
                input.records(encoding, count, 3, |id, tuple| {
                    if sizing.points == limits.points {
                        return Err(FormatError::Limit);
                    }
                    if let Some(mesh) = mesh.as_deref_mut() {
                        mesh.points.push(tuple.try_into().map_err(|_| INVALID)?);
                        if ids.insert(id, sizing.points as u64).is_some() {
                            return Err(INVALID);
                        }
                    }
                    sizing.points += 1;
                    Ok(())
                })?;
                nodes = true;
            }
            Some("3C") if nodes && !cells => {
                let count = columns.next().map(parse::<usize>).transpose()?;
                if count.is_some_and(|count| count > limits.cells) {
                    return Err(FormatError::Limit);
                }
                let encoding = Encoding::from_header(row, count.is_some())?;
                input.cells(encoding, count, |layout, indices| {
                    sizing.indices = sizing
                        .indices
                        .checked_add(indices.len())
                        .filter(|&n| n <= limits.indices)
                        .ok_or(FormatError::Limit)?;
                    if sizing.cells == limits.cells {
                        return Err(FormatError::Limit);
                    }
                    if let Some(mesh) = mesh.as_deref_mut() {
                        for id in &mut *indices {
                            *id = *ids.get(id).ok_or(INVALID)?;
                        }
                        layout.append_to(indices, |kind, indices| {
                            mesh.types.push(kind);
                            mesh.offsets.push(sizing.indices as u64);
                            mesh.indices.extend_from_slice(indices);
                            Ok(())
                        })?;
                    }
                    sizing.cells += 1;
                    Ok(())
                })?;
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
                let rows = parse(columns.next().ok_or(INVALID)?)?;
                let encoding = Encoding::from_header(row, true)?;
                let (step, increment) = identity.take().unwrap_or((number, 0));
                let analysis = line.get(56..58).map(str::trim);
                let number = mode.take().or_else(|| match analysis {
                    Some("2" | "3") => parse(line.get(58..63)?).ok(),
                    _ => None,
                });
                let mode = number.map(|number| ModeShape {
                    number,
                    frequency: (analysis == Some("2") || row.contains("MODAL")).then_some(time),
                });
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
                        names: Vec::new(),
                    });
                }
                read_field(
                    &mut input,
                    decode.then_some(&ids),
                    (rows, encoding),
                    &mut sizing,
                    limits,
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
    if !nodes || !cells || sizing.points == 0 {
        return Err(INVALID);
    }
    input.finish()?;
    Ok((sizing, steps))
}

fn make_frames(
    mesh: Mesh,
    generation: u64,
    steps: Vec<Step>,
) -> Result<Vec<FrdFrame>, FormatError> {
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
            frame.mode_shape = step.mode;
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

pub(super) fn parse_frames(bytes: &[u8], generation: u64) -> Result<Vec<FrdFrame>, FormatError> {
    let mut mesh = Mesh::default();
    let limits = Sizing {
        points: MAX_POINTS,
        cells: MAX_INDICES,
        indices: MAX_INDICES,
        scalars: MAX_SCALARS,
    };
    let len = bytes.len() as u64;
    let token = CancellationToken::default();
    let (_, steps) = scan(
        Input::new(Cursor::new(bytes), len, 0, len, &token, &mut |_| {}),
        &limits,
        Some(&mut mesh),
    )?;
    make_frames(mesh, generation, steps)
}

pub fn read_frd_file_admitted(
    path: &Path,
    generation: u64,
    budgets: &ProductBudgets,
    token: &CancellationToken,
    progress: &mut dyn FnMut(ReadProgress),
) -> Result<(Vec<FrdFrame>, SourceAdmission), FormatError> {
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
    let mut reader = BufReader::with_capacity(streamed::FILE_BUFFER, file);
    let maximum = Sizing {
        points: (len / 4) as usize,
        cells: (len / 4) as usize,
        indices: (len / 4) as usize,
        scalars: usize::MAX / 8,
    };
    let total = len * 2;
    let (plan, _) = scan(
        Input::new(&mut reader, len, 0, total, token, progress),
        &maximum,
        None,
    )?;
    let mut admission = budgets.admit_resources(plan.estimate(), &path.display().to_string())?;
    let mut mesh = Mesh {
        points: streamed::vector(plan.points)?,
        types: streamed::vector(plan.cells)?,
        offsets: streamed::vector(plan.cells)?,
        indices: streamed::vector(plan.indices)?,
        fields: Vec::new(),
    };
    reader.rewind()?;
    let (actual, steps) = scan(
        Input::new(&mut reader, len, len, total, token, progress),
        &plan,
        Some(&mut mesh),
    )?;
    let after = reader.get_ref().metadata()?;
    if metadata.len() != after.len() || metadata.modified()? != after.modified()? {
        return Err(io::Error::other("the source changed while it was read").into());
    }
    let frames = make_frames(mesh, generation, steps)?;
    ProductBudgets::check_cancelled(token)?;
    admission.finish_reading_bytes(actual.geometry_bytes().saturating_add(actual.field_bytes()));
    Ok((frames, admission))
}
