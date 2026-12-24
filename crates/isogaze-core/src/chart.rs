use thiserror::Error;

use crate::{
    Association, Dataset, Field,
    flow::{CellLocator, CellSample, FlowError, Point},
    vtk_series::TimeSeries,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChartField {
    pub association: Association,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChartKind {
    Line {
        start: Point,
        end: Point,
        count: usize,
    },
    Histogram {
        bins: usize,
    },
    Scatter,
    Time {
        point: Point,
        cell: Option<usize>,
    },
    MeanBars,
}

impl ChartKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Line { .. } => "Line profile",
            Self::Histogram { .. } => "Histogram",
            Self::Scatter => "Scatter",
            Self::Time { .. } => "Time history",
            Self::MeanBars => "Mean values",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Marks {
    Line,
    Points,
    Bars,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartSample {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub position: Option<Point>,
    pub time: Option<f64>,
    pub tuple: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChartSeries {
    pub name: String,
    pub color: [u8; 3],
    pub samples: Vec<ChartSample>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub title: String,
    pub x_label: String,
    pub y_label: String,
    pub marks: Marks,
    pub series: Vec<ChartSeries>,
}

#[derive(Debug, Error)]
pub enum ChartError {
    #[error("select existing fields with compatible units and associations")]
    Fields,
    #[error("choose two finite endpoints and 2 to 16,384 samples")]
    Line,
    #[error("choose 1 to 512 histogram bins")]
    Bins,
    #[error("line and point history sampling need a solid mesh")]
    Mesh,
    #[error(transparent)]
    Flow(FlowError),
    #[error("time history requires a loaded time series and a valid point or cell")]
    Time,
    #[error("the chart has no finite samples")]
    Empty,
    #[error("a logarithmic axis requires strictly positive values")]
    Log,
    #[error("chart calculation cancelled")]
    Cancelled,
}

impl From<FlowError> for ChartError {
    fn from(error: FlowError) -> Self {
        match error {
            FlowError::NoSolidCells => Self::Mesh,
            FlowError::Cancelled => Self::Cancelled,
            error => Self::Flow(error),
        }
    }
}

pub fn field_unit(name: &str) -> Option<&'static str> {
    if ["_m_s_gradient", "_m_s_divergence", "_m_s_vorticity"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        return Some("1/s");
    }
    if name.ends_with("_m_s_q_criterion") {
        return Some("1/s²");
    }
    [
        ("_kg_m3", "kg/m³"),
        ("_kg_s", "kg/s"),
        ("_m_s2", "m/s²"),
        ("_m_s", "m/s"),
        ("_pa_s", "Pa·s"),
        ("_pa", "Pa"),
        ("_m2", "m²"),
        ("_m3", "m³"),
        ("_s", "s"),
        ("_m", "m"),
        ("_k", "K"),
    ]
    .into_iter()
    .find_map(|(suffix, unit)| name.ends_with(suffix).then_some(unit))
}

fn field_label(name: &str) -> String {
    field_unit(name).map_or_else(|| name.to_owned(), |unit| format!("{name} ({unit})"))
}

impl ChartField {
    fn get<'a>(&self, mesh: &'a Dataset) -> Result<&'a Field, ChartError> {
        mesh.field(self.association, &self.name)
            .ok_or(ChartError::Fields)
    }
}

fn magnitude(mut components: impl Iterator<Item = f64>) -> f64 {
    let first = components.next().unwrap_or(f64::NAN);
    components.next().map_or(first, |second| {
        components.fold(first.hypot(second), f64::hypot)
    })
}

fn scalar(field: &Field, tuple: usize) -> f64 {
    magnitude((0..field.components).map(|c| {
        field
            .values
            .value_f64(tuple * field.components + c)
            .unwrap_or(f64::NAN)
    }))
}

fn probe(field: &Field, sample: Option<CellSample<'_>>) -> f64 {
    sample.map_or(f64::NAN, |sample| {
        magnitude((0..field.components).map(|c| sample.component(field, c).unwrap_or(f64::NAN)))
    })
}

fn datum(x: f64, y: f64) -> ChartSample {
    ChartSample {
        x,
        y,
        width: 0.0,
        position: None,
        time: None,
        tuple: None,
    }
}

fn tuple_position(mesh: &Dataset, association: Association, index: usize) -> Option<Point> {
    match association {
        Association::Point => mesh.points.get(index).copied(),
        Association::Cell => {
            let end = *mesh.cells.offsets.get(index)? as usize;
            let start = index
                .checked_sub(1)
                .map_or(0, |previous| mesh.cells.offsets[previous] as usize);
            let corners = &mesh.cells.connectivity[start..end];
            let count = corners.len() as f64;
            Some(corners.iter().fold([0.0; 3], |sum, &id| {
                std::array::from_fn(|axis| sum[axis] + mesh.points[id as usize][axis] / count)
            }))
        }
    }
}

pub const SERIES_COLORS: [[u8; 3]; 8] = [
    [0, 114, 178],
    [213, 94, 0],
    [0, 158, 115],
    [204, 121, 167],
    [230, 159, 0],
    [86, 180, 233],
    [163, 107, 46],
    [115, 119, 130],
];

pub fn build_chart(
    kind: ChartKind,
    mesh: &Dataset,
    time_series: Option<&TimeSeries>,
    x: Option<&ChartField>,
    fields: &[ChartField],
    cancelled: impl Fn() -> bool,
) -> Result<Chart, ChartError> {
    if fields.is_empty() || fields.len() > SERIES_COLORS.len() {
        return Err(ChartError::Fields);
    }
    let check = || {
        if cancelled() {
            Err(ChartError::Cancelled)
        } else {
            Ok(())
        }
    };
    let resolved = fields
        .iter()
        .map(|key| key.get(mesh))
        .collect::<Result<Vec<_>, _>>()?;
    let unit = field_unit(&fields[0].name);
    if fields.iter().any(|field| field_unit(&field.name) != unit) {
        return Err(ChartError::Fields);
    }
    let values_label = if fields.len() == 1 {
        field_label(&fields[0].name)
    } else {
        unit.map_or_else(|| "Value".to_owned(), |unit| format!("Value ({unit})"))
    };
    let mut series: Vec<_> = resolved
        .iter()
        .zip(SERIES_COLORS)
        .map(|(field, color)| ChartSeries {
            name: field.name.clone(),
            color,
            samples: Vec::new(),
        })
        .collect();
    let (x_label, y_label, marks) = match kind {
        ChartKind::Line { start, end, count } => {
            let delta: Point = std::array::from_fn(|i| end[i] - start[i]);
            let length = delta[0].hypot(delta[1]).hypot(delta[2]);
            if !(2..=16_384).contains(&count) || !length.is_finite() || length == 0.0 {
                return Err(ChartError::Line);
            }
            let locator = CellLocator::build(mesh, &cancelled)?;
            for index in 0..count {
                if index.is_multiple_of(256) {
                    check()?;
                }
                let fraction = index as f64 / (count - 1) as f64;
                let position = std::array::from_fn(|i| fraction.mul_add(delta[i], start[i]));
                let sample = locator.locate(position);
                for (&field, output) in resolved.iter().zip(&mut series) {
                    output.samples.push(ChartSample {
                        position: Some(position),
                        tuple: sample.map(|sample| sample.cell_index),
                        ..datum(fraction * length, probe(field, sample))
                    });
                }
            }
            ("Distance".into(), values_label, Marks::Line)
        }
        ChartKind::Time { point, cell } => {
            let time_series = time_series
                .filter(|series| !series.frames.is_empty())
                .ok_or(ChartError::Time)?;
            if point.iter().any(|value| !value.is_finite())
                || cell.is_some_and(|index| {
                    resolved.iter().any(|field| {
                        field.association != Association::Cell || index >= field.tuple_count()
                    })
                })
            {
                return Err(ChartError::Time);
            }
            for frame in &time_series.frames {
                check()?;
                let sample = if cell.is_none() {
                    CellLocator::build(&frame.dataset, &cancelled)?.locate(point)
                } else {
                    None
                };
                for (key, output) in fields.iter().zip(&mut series) {
                    let field = key.get(&frame.dataset)?;
                    let value =
                        cell.map_or_else(|| probe(field, sample), |index| scalar(field, index));
                    output.samples.push(ChartSample {
                        time: Some(frame.time),
                        position: cell.map_or(Some(point), |index| {
                            tuple_position(&frame.dataset, Association::Cell, index)
                        }),
                        tuple: cell.or_else(|| sample.map(|sample| sample.cell_index)),
                        ..datum(frame.time, value)
                    });
                }
            }
            ("Time (s)".into(), values_label, Marks::Line)
        }
        ChartKind::Scatter => {
            let x = x.ok_or(ChartError::Fields)?.get(mesh)?;
            if resolved
                .iter()
                .any(|field| field.association != x.association)
            {
                return Err(ChartError::Fields);
            }
            for index in 0..x.tuple_count() {
                if index.is_multiple_of(256) {
                    check()?;
                }
                let position = tuple_position(mesh, x.association, index);
                let x_value = scalar(x, index);
                for (&field, output) in resolved.iter().zip(&mut series) {
                    output.samples.push(ChartSample {
                        position,
                        tuple: Some(index),
                        ..datum(x_value, scalar(field, index))
                    });
                }
            }
            (field_label(&x.name), values_label, Marks::Points)
        }
        ChartKind::Histogram { bins } => {
            if !(1..=512).contains(&bins) {
                return Err(ChartError::Bins);
            }
            let mut range = [f64::INFINITY, f64::NEG_INFINITY];
            for field in &resolved {
                for index in 0..field.tuple_count() {
                    if index.is_multiple_of(256) {
                        check()?;
                    }
                    let value = scalar(field, index);
                    if value.is_finite() {
                        range[0] = range[0].min(value);
                        range[1] = range[1].max(value);
                    }
                }
            }
            if !range[0].is_finite() {
                return Err(ChartError::Empty);
            }
            let [lo, hi] = range;
            let span = hi / 2.0 - lo / 2.0;
            let bins = if lo == hi { 1 } else { bins };
            let width = if lo == hi {
                lo.abs().max(1.0) * 1e-3
            } else {
                (span / bins as f64) * 2.0
            };
            for (&field, series) in resolved.iter().zip(&mut series) {
                let mut counts = vec![0; bins];
                for index in 0..field.tuple_count() {
                    if index.is_multiple_of(256) {
                        check()?;
                    }
                    let value = scalar(field, index);
                    if value.is_finite() {
                        let bin = (((value / 2.0 - lo / 2.0) / span) * bins as f64) as usize;
                        counts[bin.min(bins - 1)] += 1;
                    }
                }
                series.samples = counts
                    .into_iter()
                    .enumerate()
                    .map(|(index, count)| {
                        let t = (index as f64 + 0.5) / bins as f64;
                        ChartSample {
                            width,
                            ..datum(lo * (1.0 - t) + hi * t, count as f64)
                        }
                    })
                    .collect();
            }
            (values_label, "Count".into(), Marks::Bars)
        }
        ChartKind::MeanBars => {
            for (series_index, (&field, output)) in resolved.iter().zip(&mut series).enumerate() {
                let mut count = 0;
                let mut mean = f64::NAN;
                for index in 0..field.tuple_count() {
                    if index.is_multiple_of(256) {
                        check()?;
                    }
                    let value = scalar(field, index);
                    if value.is_finite() {
                        count += 1;
                        let weight = 1.0 / f64::from(count);
                        mean = if count == 1 {
                            value
                        } else {
                            mean * (1.0 - weight) + value * weight
                        };
                    }
                }
                output.samples.push(ChartSample {
                    width: 0.8,
                    ..datum((series_index + 1) as f64, mean)
                });
            }
            ("Series".into(), values_label, Marks::Bars)
        }
    };
    let chart = Chart {
        title: kind.label().into(),
        x_label,
        y_label,
        marks,
        series,
    };
    chart.axes(false, false)?;
    Ok(chart)
}

#[derive(Debug, Clone, Copy)]
pub struct Axis {
    low: f64,
    high: f64,
    log: bool,
}

impl Axis {
    pub fn fraction(self, value: f64) -> f64 {
        let value = if self.log { value.log10() } else { value };
        if self.low == self.high {
            return 0.5;
        }
        (value / 2.0 - self.low / 2.0) / (self.high / 2.0 - self.low / 2.0)
    }

    pub fn value(self, t: f64) -> f64 {
        let value = self.low * (1.0 - t) + self.high * t;
        if self.log {
            10.0_f64.powf(value)
        } else {
            value
        }
    }
}

impl Chart {
    pub fn axes(&self, log_x: bool, log_y: bool) -> Result<[Axis; 2], ChartError> {
        let mut axes = [log_x, log_y].map(|log| Axis {
            low: f64::INFINITY,
            high: f64::NEG_INFINITY,
            log,
        });
        let mut include = |index: usize, value: f64| {
            if !value.is_finite() {
                return Ok(());
            }
            let axis = &mut axes[index];
            if axis.log && value <= 0.0 {
                return Err(ChartError::Log);
            }
            let value = if axis.log { value.log10() } else { value };
            axis.low = axis.low.min(value);
            axis.high = axis.high.max(value);
            Ok(())
        };
        for sample in self.series.iter().flat_map(|series| &series.samples) {
            if !sample.x.is_finite() || !sample.y.is_finite() {
                continue;
            }
            include(0, sample.x)?;
            include(1, sample.y)?;
            if self.marks == Marks::Bars {
                include(0, sample.x - sample.width / 2.0)?;
                include(0, sample.x + sample.width / 2.0)?;
                if !log_y {
                    include(1, 0.0)?;
                }
            }
        }
        if axes.iter().any(|axis| !axis.low.is_finite()) {
            Err(ChartError::Empty)
        } else {
            Ok(axes)
        }
    }
}
