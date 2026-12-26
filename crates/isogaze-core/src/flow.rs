pub mod airfoil;
pub mod backward_step;
mod boundary;
pub(crate) mod curved;
mod flat_plate;
mod geometry;
mod graph;
pub use boundary::{BoundaryFlow, FlowOpening, boundary_flow};
mod inlet;
mod integrator;
mod locator;
mod steady;
mod temporal;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{
    Association, CellBlock, DataError, Dataset, Field, NumericBuffer, operators::gathered_field,
};
pub use flat_plate::{FlatPlateBenchmark, verify_flat_plate};
pub use geometry::{TraceDisplay, trace_geometry_at};
pub(crate) use graph::{execute_streamlines, streamline_peak_bytes};
pub use inlet::{inlet_label, inlet_point_mask};
use integrator::integrate;
pub use locator::{CellLocator, CellSample, Point};
use locator::{add, norm, scale, sub};
pub use steady::SteadyParticleTrack;
pub use temporal::{FlowFrame, TemporalFlow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, JsonSchema, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TraceDirection {
    Forward,
    Backward,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, JsonSchema, Serialize, Deserialize)]
#[serde(default)]
pub struct TraceOptions {
    pub direction: TraceDirection,
    pub tolerance: f64,
    pub min_speed: f64,
    pub max_time: f64,
    pub max_length: f64,
    pub max_step: f64,
    pub max_steps: usize,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            direction: TraceDirection::Both,
            tolerance: 1e-7,
            min_speed: 1e-12,
            max_time: 1e6,
            max_length: 1e6,
            max_step: 1e6,
            max_steps: 1024,
        }
    }
}

impl TraceOptions {
    pub(crate) fn validate(self) -> Result<(), FlowError> {
        if [
            self.tolerance,
            self.max_time,
            self.max_length,
            self.max_step,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v > 0.0)
            && self.min_speed.is_finite()
            && self.min_speed >= 0.0
            && (1..=100_000).contains(&self.max_steps)
        {
            Ok(())
        } else {
            Err(FlowError::InvalidOptions)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, JsonSchema, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seeds {
    Point(Point),
    Line {
        start: Point,
        end: Point,
        samples: usize,
    },
    Plane {
        origin: Point,
        u: Point,
        v: Point,
        samples: [usize; 2],
    },
    Sphere {
        center: Point,
        radius: f64,
        samples: usize,
    },
    Inlet {
        samples: [usize; 2],
    },
}

impl Seeds {
    fn count(self) -> usize {
        match self {
            Self::Point(_) => 1,
            Self::Line { samples, .. } | Self::Sphere { samples, .. } => samples,
            Self::Plane {
                samples: [u, v], ..
            }
            | Self::Inlet { samples: [u, v] } => u.saturating_mul(v),
        }
    }

    pub(crate) fn validate(self) -> Result<(), FlowError> {
        let finite = |point: Point| point.iter().all(|value| value.is_finite());
        let coordinates = match self {
            Self::Point(point) => finite(point),
            Self::Line { start, end, .. } => finite(start) && finite(end),
            Self::Plane { origin, u, v, .. } => finite(origin) && finite(u) && finite(v),
            Self::Sphere { center, radius, .. } => {
                finite(center) && radius.is_finite() && radius > 0.0
            }
            Self::Inlet { .. } => true,
        };
        if coordinates && (1..=4096).contains(&self.count()) {
            Ok(())
        } else {
            Err(FlowError::InvalidSeeds)
        }
    }
}

impl Default for Seeds {
    fn default() -> Self {
        Self::Inlet { samples: [12, 3] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TracePoint {
    pub position: Point,
    pub time: f64,
    pub speed: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    LeftMesh,
    TooSlow,
    TooLong,
    TooManySteps,
    InvalidVelocity,
    StepUnderflow,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    pub seed: Point,
    pub points: Vec<TracePoint>,
    pub backward_stop: Option<StopReason>,
    pub forward_stop: Option<StopReason>,
}

impl Trace {
    pub fn position_at(&self, time: f64) -> Option<Point> {
        let forward = self.points.first()?.time <= self.points.last()?.time;
        let upper = self.points.partition_point(|point| {
            if forward {
                point.time < time
            } else {
                point.time > time
            }
        });
        let next = self.points.get(upper)?;
        if next.time == time {
            return Some(next.position);
        }
        let previous = self.points.get(upper.checked_sub(1)?)?;
        let share = (time - previous.time) / (next.time - previous.time);
        Some(add(
            previous.position,
            scale(sub(next.position, previous.position), share),
        ))
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum FlowError {
    #[error("flow tracing needs tetrahedra, hexahedra, wedges or pyramids")]
    NoSolidCells,
    #[error("cell {cell_index} of VTK type {cell_type} turns inside out")]
    TurnedCell { cell_index: usize, cell_type: u8 },
    #[error("select a three-component point or cell velocity field")]
    InvalidVelocityField,
    #[error("trace limits and tolerance must be finite and positive, with 1 to 100,000 steps")]
    InvalidOptions,
    #[error("seed coordinates must be finite with 1 to 4,096 seeds")]
    InvalidSeeds,
    #[error("the average flow direction is undefined; supply a point, line, plane or sphere")]
    InvalidInlet,
    #[error("inlet patch {0} does not identify boundary faces in the input mesh")]
    InvalidInletPatch(String),
    #[error("flow tracing was cancelled")]
    Cancelled,
    #[error("flow frames need strictly increasing, finite times and at least two frames")]
    InvalidFrameTimes,
    #[error("the release and observation times must be inside the flow series")]
    OutsideTimeRange,
    #[error(transparent)]
    Dataset(#[from] DataError),
}

struct Velocity<'a> {
    locator: CellLocator<'a>,
    field: &'a Field,
    size: f64,
}

impl<'a> Velocity<'a> {
    fn new(
        mesh: &'a Dataset,
        field: &'a Field,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, FlowError> {
        if field.components != 3 {
            return Err(FlowError::InvalidVelocityField);
        }
        let locator = CellLocator::build(mesh, cancelled)?;
        let size = norm(locator.bounds().map(|[lo, hi]| hi - lo));
        Ok(Self {
            locator,
            field,
            size,
        })
    }

    fn at(&self, point: Point) -> Result<Point, StopReason> {
        let sample = self.locator.locate(point).ok_or(StopReason::LeftMesh)?;
        let velocity = std::array::from_fn(|i| sample.component(self.field, i).unwrap_or(f64::NAN));
        if velocity.iter().all(|v| v.is_finite()) && norm(velocity).is_finite() {
            Ok(velocity)
        } else {
            Err(StopReason::InvalidVelocity)
        }
    }

    fn inlet(
        &self,
        samples: [usize; 2],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Vec<Point>, FlowError> {
        let bounds = self.locator.bounds();
        let mut mean = [0.0; 3];
        for i in 0..self.field.tuple_count() {
            if i.is_multiple_of(256) && cancelled() {
                return Err(FlowError::Cancelled);
            }
            for (axis, value) in mean.iter_mut().enumerate() {
                let component = self
                    .field
                    .values
                    .value_f64(3 * i + axis)
                    .unwrap_or(f64::NAN);
                if component.is_finite() {
                    *value += component / self.field.tuple_count() as f64;
                }
            }
        }
        let axis = (0..3)
            .max_by(|&a, &b| mean[a].abs().total_cmp(&mean[b].abs()))
            .unwrap();
        if mean[axis] == 0.0 || !mean[axis].is_finite() {
            return Err(FlowError::InvalidInlet);
        }
        let mut cross_axes = [(axis + 1) % 3, (axis + 2) % 3];
        cross_axes.sort_by(|&a, &b| {
            let width = |i: usize| bounds[i][1] - bounds[i][0];
            width(b).total_cmp(&width(a))
        });
        let [u, v] = cross_axes;
        let mut points = Vec::new();
        for j in 0..samples[1] {
            for i in 0..samples[0] {
                let mut seed = [0.0; 3];
                seed[u] = interval_midpoint(bounds[u], i, samples[0]);
                seed[v] = interval_midpoint(bounds[v], j, samples[1]);
                for depth in [0.005, 0.02, 0.05, 0.1, 0.2] {
                    let (from, to) = if mean[axis] > 0.0 { (0, 1) } else { (1, 0) };
                    seed[axis] =
                        bounds[axis][from] + depth * (bounds[axis][to] - bounds[axis][from]);
                    if self
                        .at(seed)
                        .is_ok_and(|velocity| velocity[axis] * mean[axis].signum() > 0.0)
                    {
                        points.push(seed);
                        break;
                    }
                }
            }
        }
        if points.is_empty() {
            Err(FlowError::InvalidInlet)
        } else {
            Ok(points)
        }
    }
}

fn interval_midpoint([lo, hi]: [f64; 2], index: usize, count: usize) -> f64 {
    lo + (hi - lo) * (index as f64 + 0.5) / count as f64
}

fn seed_points(
    seeds: Seeds,
    velocity: &Velocity<'_>,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<Point>, FlowError> {
    seeds.validate()?;
    let points = match seeds {
        Seeds::Point(point) => vec![point],
        Seeds::Line {
            start,
            end,
            samples,
        } => (0..samples)
            .map(|i| {
                let t = if samples == 1 {
                    0.5
                } else {
                    i as f64 / (samples - 1) as f64
                };
                add(start, scale(sub(end, start), t))
            })
            .collect(),
        Seeds::Plane {
            origin,
            u,
            v,
            samples: [nu, nv],
        } => (0..nv)
            .flat_map(|j| {
                (0..nu).map(move |i| {
                    add(
                        origin,
                        add(
                            scale(u, interval_midpoint([0.0, 1.0], i, nu)),
                            scale(v, interval_midpoint([0.0, 1.0], j, nv)),
                        ),
                    )
                })
            })
            .collect(),
        Seeds::Sphere {
            center,
            radius,
            samples,
        } => {
            let angle = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
            (0..samples)
                .map(|i| {
                    let z = interval_midpoint([1.0, -1.0], i, samples);
                    let r = (1.0 - z * z).sqrt();
                    let (sin, cos) = (i as f64 * angle).sin_cos();
                    add(center, scale([r * cos, r * sin, z], radius))
                })
                .collect()
        }
        Seeds::Inlet { samples } => match inlet::labelled_seeds(
            velocity.locator.mesh(),
            samples[0] * samples[1],
            cancelled,
        )? {
            Some(points) => points,
            None => velocity.inlet(samples, cancelled)?,
        },
    };
    if points.iter().flatten().all(|x| x.is_finite()) {
        Ok(points)
    } else {
        Err(FlowError::InvalidSeeds)
    }
}

pub fn streamlines(
    mesh: &Dataset,
    association: Association,
    field: &str,
    seeds: Seeds,
    options: TraceOptions,
    cancelled: impl Fn() -> bool,
) -> Result<(Dataset, Vec<Trace>), FlowError> {
    options.validate()?;
    let field = mesh
        .field(association, field)
        .ok_or(FlowError::InvalidVelocityField)?;
    let velocity = Velocity::new(mesh, field, &cancelled)?;
    let seeds = seed_points(seeds, &velocity, &cancelled)?;
    let mut traces = Vec::with_capacity(seeds.len());
    for seed in seeds {
        let mut points = Vec::new();
        let mut backward_stop = None;
        let mut forward_stop = None;
        if options.direction != TraceDirection::Forward {
            let (mut backward, reason) = integrate(
                |p, _| velocity.at(p),
                seed,
                0.0,
                -options.max_time,
                options,
                velocity.size,
                &cancelled,
            );
            backward_stop = Some(reason);
            backward.reverse();
            points = backward;
        }
        if options.direction != TraceDirection::Backward {
            let (forward, reason) = integrate(
                |p, _| velocity.at(p),
                seed,
                0.0,
                options.max_time,
                options,
                velocity.size,
                &cancelled,
            );
            forward_stop = Some(reason);
            let skip = usize::from(!points.is_empty());
            points.extend(forward.into_iter().skip(skip));
        }
        if cancelled() {
            return Err(FlowError::Cancelled);
        }
        traces.push(Trace {
            seed,
            points,
            backward_stop,
            forward_stop,
        });
    }
    let output = trace_dataset(mesh, &velocity.locator, &traces, &cancelled)?;
    Ok((output, traces))
}

fn trace_dataset(
    mesh: &Dataset,
    locator: &CellLocator<'_>,
    traces: &[Trace],
    cancelled: &impl Fn() -> bool,
) -> Result<Dataset, FlowError> {
    let mut points = Vec::new();
    let mut offsets = Vec::new();
    let mut source_cells = Vec::new();
    let mut field_values = vec![Vec::new(); mesh.fields.len()];
    let mut times = Vec::new();
    let mut speeds = Vec::new();
    for trace in traces.iter().filter(|trace| trace.points.len() >= 2) {
        let seed_cell = locator.locate(trace.seed).ok_or(FlowError::InvalidSeeds)?;
        source_cells.push(seed_cell.cell_index);
        for point in &trace.points {
            if points.len().is_multiple_of(256) && cancelled() {
                return Err(FlowError::Cancelled);
            }
            let sample = locator
                .locate(point.position)
                .ok_or(FlowError::InvalidSeeds)?;
            for (i, field) in mesh
                .fields
                .iter()
                .enumerate()
                .filter(|(_, field)| field.association == Association::Point)
            {
                field_values[i].extend(
                    (0..field.components).map(|c| sample.component(field, c).unwrap_or(f64::NAN)),
                );
            }
            points.push(point.position);
            times.push(point.time);
            speeds.push(point.speed);
        }
        offsets.push(points.len() as u64);
    }
    let cells = CellBlock {
        types: vec![4; offsets.len()].into(),
        offsets: offsets.into(),
        connectivity: (0..points.len() as u64).collect(),
    };
    let mut fields: Vec<_> = mesh
        .fields
        .iter()
        .zip(field_values)
        .map(|(field, values)| match field.association {
            Association::Cell => gathered_field(field, &source_cells),
            Association::Point => Field {
                values: NumericBuffer::F64(values.into()),
                ..field.clone()
            },
        })
        .collect();
    for (base, values) in [("trace_time_s", times), ("trace_speed_m_s", speeds)] {
        let mut name = base.to_owned();
        while fields
            .iter()
            .any(|field| field.association == Association::Point && field.name == name)
        {
            name.insert_str(0, "trace_");
        }
        fields.push(Field {
            name,
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F64(values.into()),
        });
    }
    Ok(Dataset::new(mesh.source_generation, points, cells, fields)?)
}
