use isogaze_core::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    flow::{Trace, TracePoint},
};

const RELEASES: usize = 6;
const TRAIL: f64 = 0.06;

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
}

pub const PARTICLE_FIELD: &str = "speed";

impl Particles {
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
        (end > start).then_some(Self {
            traces,
            span: [start, end],
            is_steady,
        })
    }

    pub fn span(&self) -> [f64; 2] {
        self.span
    }

    pub fn time(&self, frame: usize, frames: usize) -> f64 {
        let last = if self.is_steady {
            frames
        } else {
            frames.saturating_sub(1)
        };
        let share = frame as f64 / last.max(1) as f64;
        self.span[0] + share * (self.span[1] - self.span[0])
    }

    pub fn speeds(&self) -> [f64; 2] {
        self.traces
            .iter()
            .flatten()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], point| {
                [low.min(point.speed), high.max(point.speed)]
            })
    }

    pub fn at(&self, time: f64) -> Option<Dataset> {
        let [start, end] = self.span;
        let length = end - start;
        let releases = if self.is_steady { RELEASES } else { 1 };
        let times = (0..releases).map(|release| {
            let late = time - start + length * release as f64 / releases as f64;
            start
                + if self.is_steady {
                    late.rem_euclid(length)
                } else {
                    late
                }
        });
        let mut points = Vec::new();
        let mut speeds = Vec::new();
        let mut cells = CellParts::default();
        for now in times {
            for trace in &self.traces {
                let Some((head, speed)) = between(trace, now) else {
                    continue;
                };
                let from = now - TRAIL * length;
                let first = points.len() as u64;
                points.push(head);
                speeds.push(speed);
                cells.add(1, first..first + 1);
                if let Some((tail, speed)) = between(trace, from.max(trace[0].time)) {
                    points.push(tail);
                    speeds.push(speed);
                }
                for point in trace
                    .iter()
                    .filter(|point| point.time > from && point.time < now)
                {
                    points.push(point.position);
                    speeds.push(point.speed);
                }
                points.push(head);
                speeds.push(speed);
                let last = points.len() as u64;
                if last - first > 2 {
                    cells.add(4, first + 1..last);
                }
            }
        }
        if points.is_empty() {
            return None;
        }
        Dataset::new(
            1,
            points,
            CellBlock {
                types: cells.types.into(),
                offsets: cells.offsets.into(),
                connectivity: cells.connectivity.into(),
            },
            vec![Field {
                name: PARTICLE_FIELD.into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(speeds.into()),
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
        assert_eq!(places(start).len(), RELEASES);
        assert_eq!(steady.time(0, 30), start);
        assert!(steady.time(29, 30) < end);
    }
}
