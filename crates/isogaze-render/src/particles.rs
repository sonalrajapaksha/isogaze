use crate::{
    FieldStats, LineLook, OutlineCache, Paint, RangeMode, RenderSnapshot, Style, VectorDisplay,
    field_stats, is_solid,
};
use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    flow::{
        FlowFrame, Seeds, TemporalFlow, Trace, TraceDirection, TraceOptions, TracePoint,
        streamlines,
    },
};
use std::sync::Arc;

const SEEDS: usize = 6;
const RELEASES: usize = 3;
const TRAIL: f64 = 0.065;
const TRAIL_OPACITY: [f32; 6] = [0.70, 0.55, 0.40, 0.29, 0.17, 0.08];
const HEAD_RADIUS: f64 = 0.0053;
const RELEASE_OFFSET: f64 = 0.618_033_988_749_894_9;

fn between(points: &[TracePoint], time: f64) -> Option<([f64; 3], f64)> {
    let next = points.partition_point(|point| point.time < time);
    let after = points.get(next)?;
    let before = &points[next.saturating_sub(1)];
    if after.time == time || next == 0 {
        return (after.time == time).then_some((after.position, after.speed));
    }
    let share = (time - before.time) / (after.time - before.time);
    let mix = |a: f64, b: f64| a + share * (b - a);
    Some((
        std::array::from_fn(|axis| mix(before.position[axis], after.position[axis])),
        mix(before.speed, after.speed),
    ))
}

#[derive(Debug, Clone)]
pub struct Particles {
    traces: Vec<Vec<TracePoint>>,
    span: [f64; 2],
    pub is_steady: bool,
    speed: FieldStats,
}

pub const PARTICLE_FIELD: &str = "speed_m_s";

const AROUND_PARTICLES: f32 = 0.13;

pub fn opacity_around_particles(opacity: f32, model: &Dataset) -> f32 {
    let hides_them = model.cells.types.iter().any(|kind| is_solid(*kind));
    if hides_them && opacity == 1.0 {
        AROUND_PARTICLES
    } else {
        opacity
    }
}

pub type TimeStep = (f64, Arc<Dataset>);

pub fn whole_range(
    steps: &[TimeStep],
    association: Association,
    name: &str,
    display: VectorDisplay,
) -> Option<[f64; 2]> {
    steps
        .iter()
        .filter_map(|(_, dataset)| dataset.field(association, name))
        .map(|field| field_stats(field, display))
        .filter(|stats| stats.finite_count > 0)
        .map(|stats| [stats.min, stats.max])
        .reduce(|[low, high], [min, max]| [low.min(min), high.max(max)])
}

pub fn step_at(steps: &[TimeStep], time: f64) -> usize {
    steps.partition_point(|(at, _)| *at <= time).max(1) - 1
}

impl RenderSnapshot {
    pub fn particle_shell(self: Arc<Self>, outlines: &mut OutlineCache) -> Arc<Self> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot.volume = None;
        snapshot.glyphs.clear();
        for triangle in &mut snapshot.triangles {
            triangle.color = [153; 3];
        }
        for point in &mut snapshot.points {
            point.color = [128; 3];
        }
        for edge in &mut snapshot.edges {
            edge.color = [128; 3];
        }
        snapshot.overlay_edges.clear();
        Arc::new(snapshot).with_model_outline(outlines)
    }

    pub fn with_particles(
        self: Arc<Self>,
        particles: &Particles,
        time: f64,
    ) -> Result<Arc<Self>, String> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        let radius = f64::from(snapshot.radius);
        let range = particles.speed_range();
        let mut colors = snapshot.color_transfer.clone();
        if colors.range_mode != RangeMode::Custom {
            colors.range_mode = RangeMode::Custom;
            colors.custom_range = range;
        }
        colors
            .validate_picture_log(Some(range))
            .map_err(str::to_owned)?;
        snapshot.active_field = Some((Association::Point, PARTICLE_FIELD.into()));
        snapshot.field_stats = Some(particles.speed.clone());
        snapshot.color_domain = colors.domain(Some(range), None);
        snapshot.color_transfer = colors.clone();
        let mut snapshot = Arc::new(snapshot);
        let paint = Paint::Field {
            association: Association::Point,
            name: PARTICLE_FIELD.into(),
            display: VectorDisplay::Magnitude,
            colors,
        };
        let (heads, trails) = particles.geometry(time, radius);
        for (trail, opacity) in trails.into_iter().zip(TRAIL_OPACITY).rev() {
            if let Some(dataset) = trail.dataset() {
                snapshot = snapshot
                    .with_layer(
                        Arc::new(dataset),
                        Style {
                            paint: paint.clone(),
                            opacity,
                            lines: LineLook::Pixels(1.8),
                            point_radius: None,
                        },
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
        if let Some(dataset) = heads.dataset() {
            snapshot = snapshot
                .with_layer(
                    Arc::new(dataset),
                    Style {
                        paint,
                        opacity: 1.0,
                        lines: LineLook::Pixels(1.0),
                        point_radius: Some(HEAD_RADIUS * radius),
                    },
                )
                .map_err(|error| error.to_string())?;
        }
        Ok(snapshot)
    }
}

impl Particles {
    pub fn trace(
        steps: &[TimeStep],
        association: Association,
        velocity: &str,
        cancelled: impl Fn() -> bool + Copy,
    ) -> Result<Self, String> {
        let seeds = Seeds::Inlet {
            samples: [SEEDS, SEEDS],
        };
        let options = TraceOptions {
            direction: TraceDirection::Forward,
            max_steps: 20_000,
            ..TraceOptions::default()
        };
        let traces = match steps {
            [] => return Err("there is no time step to follow".into()),
            [(_, dataset)] => {
                streamlines(dataset, association, velocity, seeds, options, cancelled)
                    .map(|(_, traces)| traces)
            }
            [(start, _), .., (end, _)] => {
                let frames: Vec<_> = steps
                    .iter()
                    .map(|(time, dataset)| FlowFrame {
                        time: *time,
                        dataset,
                    })
                    .collect();
                TemporalFlow::new(&frames, association, velocity, cancelled)
                    .and_then(|flow| flow.pathlines(seeds, *start, *end, options, cancelled))
            }
        }
        .map_err(|error| error.to_string())?;
        Self::new(&traces, steps.len() == 1)
            .ok_or_else(|| "no particle moves through the model from its inlet".into())
    }

    pub fn new(traces: &[Trace], is_steady: bool) -> Option<Self> {
        let traces: Vec<_> = traces
            .iter()
            .filter(|trace| trace.points.len() > 1)
            .map(|trace| {
                let mut points = trace.points.clone();
                points.sort_by(|a, b| a.time.total_cmp(&b.time));
                points
            })
            .collect();
        let start = traces.iter().map(|points| points[0].time);
        let start = start.fold(f64::INFINITY, f64::min);
        let mut ends: Vec<f64> = traces
            .iter()
            .map(|points| points[points.len() - 1].time)
            .collect();
        ends.sort_by(f64::total_cmp);
        let end = *ends.get(ends.len().checked_sub(1)?)?;
        let usual = ends[ends.len() * 3 / 4];
        let end = if is_steady { usual } else { end };
        let mut low = f64::INFINITY;
        let mut high = f64::NEG_INFINITY;
        let mut count = 0;
        let mut finite = 0;
        for point in traces.iter().flatten() {
            count += 1;
            if point.speed.is_finite() {
                finite += 1;
                low = low.min(point.speed);
                high = high.max(point.speed);
            }
        }
        (end > start && finite > 0).then_some(Self {
            traces,
            span: [start, end],
            is_steady,
            speed: FieldStats {
                field_name: PARTICLE_FIELD.into(),
                association: Association::Point,
                dtype: isogaze_core::VtkDtype::Float64,
                components: 1,
                tuple_count: count,
                finite_count: finite,
                non_finite_count: count - finite,
                min: low,
                max: high,
                is_constant: low == high,
            },
        })
    }

    pub fn speed_range(&self) -> [f64; 2] {
        [self.speed.min, self.speed.max]
    }

    pub fn span(&self) -> [f64; 2] {
        self.span
    }

    pub fn time(&self, frame: usize, frames: usize) -> f64 {
        let intervals = if self.is_steady {
            frames.saturating_mul(RELEASES)
        } else {
            frames.saturating_sub(1)
        };
        let share = frame as f64 / intervals.max(1) as f64;
        self.span[0] + share * (self.span[1] - self.span[0])
    }

    fn release_times(&self, time: f64, trace: usize) -> impl Iterator<Item = f64> {
        let [start, end] = self.span;
        let length = end - start;
        let releases = if self.is_steady { RELEASES } else { 1 };
        (0..releases).map(move |release| {
            let offset = if self.is_steady {
                (trace as f64 * RELEASE_OFFSET).fract()
            } else {
                0.0
            };
            let late = time - start + length * (release as f64 + offset) / releases as f64;
            start
                + if self.is_steady {
                    late.rem_euclid(length)
                } else {
                    late
                }
        })
    }

    fn geometry(
        &self,
        time: f64,
        radius: f64,
    ) -> (ParticleGeometry, [ParticleGeometry; TRAIL_OPACITY.len()]) {
        let mut heads = ParticleGeometry::default();
        let mut trails = std::array::from_fn(|_| ParticleGeometry::default());
        let spacing_squared = (3.0 * radius * HEAD_RADIUS).powi(2);
        let width = TRAIL * (self.span[1] - self.span[0]) / trails.len() as f64;
        for (index, trace) in self.traces.iter().enumerate() {
            for now in self.release_times(time, index) {
                let Some(head) = between(trace, now) else {
                    continue;
                };
                if heads.points.iter().any(|point| {
                    (0..3)
                        .map(|axis| (point[axis] - head.0[axis]).powi(2))
                        .sum::<f64>()
                        < spacing_squared
                }) {
                    continue;
                }
                heads.add(1, [head]);
                for (band, trail) in trails.iter_mut().enumerate() {
                    let finish = now - width * band as f64;
                    let start = (finish - width).max(trace[0].time);
                    if finish <= start {
                        break;
                    }
                    let (Some(a), Some(b)) = (between(trace, start), between(trace, finish)) else {
                        break;
                    };
                    let first = trace.partition_point(|point| point.time <= start);
                    let last = trace.partition_point(|point| point.time < finish);
                    trail.add(
                        4,
                        std::iter::once(a)
                            .chain(trace[first..last].iter().map(|p| (p.position, p.speed)))
                            .chain(std::iter::once(b)),
                    );
                }
            }
        }
        (heads, trails)
    }

    pub fn at(&self, time: f64) -> Option<Dataset> {
        let length = self.span[1] - self.span[0];
        let mut geometry = ParticleGeometry::default();
        for (index, trace) in self.traces.iter().enumerate() {
            for now in self.release_times(time, index) {
                let Some(head) = between(trace, now) else {
                    continue;
                };
                geometry.add(1, [head]);
                let from = (now - TRAIL * length).max(trace[0].time);
                if from < now
                    && let Some(tail) = between(trace, from)
                {
                    let first = trace.partition_point(|point| point.time <= from);
                    let last = trace.partition_point(|point| point.time < now);
                    geometry.add(
                        4,
                        std::iter::once(tail)
                            .chain(trace[first..last].iter().map(|p| (p.position, p.speed)))
                            .chain(std::iter::once(head)),
                    );
                }
            }
        }
        geometry.dataset()
    }
}

#[derive(Default)]
struct ParticleGeometry {
    points: Vec<[f64; 3]>,
    speeds: Vec<f64>,
    cells: CellParts,
}

impl ParticleGeometry {
    fn add(&mut self, kind: u8, points: impl IntoIterator<Item = ([f64; 3], f64)>) {
        let first = self.points.len() as u64;
        for (position, speed) in points {
            self.points.push(position);
            self.speeds.push(speed);
        }
        self.cells.add(kind, first..self.points.len() as u64);
    }

    fn dataset(self) -> Option<Dataset> {
        if self.points.is_empty() {
            return None;
        }
        Dataset::new(
            1,
            self.points,
            CellBlock {
                types: self.cells.types.into(),
                offsets: self.cells.offsets.into(),
                connectivity: self.cells.connectivity.into(),
            },
            vec![Field {
                name: PARTICLE_FIELD.into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(self.speeds.into()),
            }],
        )
        .ok()
    }
}

#[derive(Default)]
struct CellParts {
    types: Vec<u8>,
    offsets: Vec<u64>,
    connectivity: Vec<u64>,
}

impl CellParts {
    fn add(&mut self, kind: u8, corners: std::ops::Range<u64>) {
        self.types.push(kind);
        self.connectivity.extend(corners);
        self.offsets.push(self.connectivity.len() as u64);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trace(offset: f64, scale: f64) -> Trace {
        let points = (0..=10)
            .map(|step| TracePoint {
                position: [scale * f64::from(step), offset * scale, 0.0],
                time: f64::from(step) / 10.0,
                speed: 10.0 * scale,
            })
            .collect();
        Trace {
            seed: [0.0, offset * scale, 0.0],
            points,
            backward_stop: None,
            forward_stop: None,
        }
    }

    #[test]
    fn a_particle_is_where_its_path_says_at_every_size() {
        for scale in [1e-6, 1.0, 1e3] {
            let traces = [trace(0.0, scale), trace(1.0, scale)];
            let moving = Particles::new(&traces, false).unwrap();
            for frame in 0..=20 {
                let time = moving.time(frame, 21);
                let dataset = moving.at(time).unwrap();
                let heads: Vec<_> = (0..dataset.cells.types.len())
                    .filter(|&cell| dataset.cells.types[cell] == 1)
                    .collect();
                assert_eq!(heads.len(), 2);
                let head = dataset.points[0];
                assert!((head[0] - 10.0 * time * scale).abs() < 1e-9 * scale);
            }
            assert_eq!(moving.time(20, 21), 1.0);
        }
    }

    #[test]
    fn overlapping_heads_are_reduced_and_trails_cover_contiguous_path_intervals() {
        let particles = Particles::new(
            &[trace(0.0, 1.0), trace(0.0001, 1.0), trace(1.0, 1.0)],
            false,
        )
        .unwrap();
        let (heads, tails) = particles.geometry(0.65, 5.0);
        assert_eq!(heads.points.len(), 2);
        assert_eq!(heads.speeds, [10.0, 10.0]);
        assert!(tails.iter().all(|tail| tail.cells.types == [4, 4]));
        for pair in tails.windows(2) {
            let end = (pair[1].cells.offsets[0] - 1) as usize;
            assert!((pair[0].points[0][0] - pair[1].points[end][0]).abs() < 1e-12);
        }
        assert!(TRAIL_OPACITY.windows(2).all(|pair| pair[0] > pair[1]));
    }

    #[test]
    fn particles_use_the_active_palette_and_legend_range() {
        let first = trace(0.0, 1.0);
        let second = trace(1.0, 2.0);
        let particles = Particles::new(&[first, second], false).unwrap();
        let mesh = crate::outer_faces::tests::box_of_hexahedra([1, 1, 1], 20.0);
        let snapshot = RenderSnapshot::build(
            Arc::new(mesh),
            None,
            1,
            crate::RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            crate::ColorMap::Magma,
            false,
        );
        let snapshot = snapshot.with_particles(&particles, 0.5).unwrap();
        let legend = snapshot.field_stats.as_ref().unwrap();
        assert_eq!(legend.field_name, "speed_m_s");
        assert_eq!(snapshot.color_domain.range, [10.0, 20.0]);
        let heads = snapshot.layers.len() as u32;
        let colors: std::collections::BTreeSet<_> = snapshot
            .triangles
            .iter()
            .filter(|triangle| triangle.layer == heads)
            .map(|triangle| triangle.color)
            .collect();
        assert_eq!(
            colors,
            [snapshot.scalar_color(10.0), snapshot.scalar_color(20.0)].into()
        );
    }

    #[test]
    fn a_steady_flow_repeats_without_a_jump() {
        let steady = Particles::new(&[trace(0.0, 1.0)], true).unwrap();
        let places = |time: f64| {
            let dataset = steady.at(time).unwrap();
            let mut heads: Vec<i64> = (0..dataset.cells.types.len())
                .filter(|&cell| dataset.cells.types[cell] == 1)
                .map(|cell| {
                    let end = dataset.cells.offsets[cell] as usize;
                    let point = dataset.cells.connectivity[end - 1] as usize;
                    (dataset.points[point][0] * 1e6).round() as i64
                })
                .collect();
            heads.sort_unstable();
            heads
        };
        let [start, end] = steady.span();
        assert_eq!(places(start), places(end));
        assert_eq!(places(start), places(steady.time(150, 150)));
        assert_ne!(places(start), places(steady.time(149, 150)));
        assert_eq!(places(start).len(), RELEASES);
        assert_eq!(steady.time(0, 30), start);
        assert!(steady.time(29, 30) < end);
    }
}
