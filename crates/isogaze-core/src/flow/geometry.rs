use crate::{CellBlock, DataError, Dataset};

use super::{Point, Trace};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TraceDisplay {
    #[default]
    Particles,
    Pathlines,
    Streaklines,
}

#[derive(Default)]
struct Geometry {
    points: Vec<Point>,
    types: Vec<u8>,
    offsets: Vec<u64>,
}

impl Geometry {
    fn vertex(&mut self, point: Point) {
        self.points.push(point);
        self.types.push(1);
        self.offsets.push(self.points.len() as u64);
    }

    fn line(&mut self, points: &[Point]) {
        match points {
            [] => {}
            &[point] => self.vertex(point),
            _ => {
                self.points.extend(points);
                self.types.push(4);
                self.offsets.push(self.points.len() as u64);
            }
        }
    }
}

pub fn trace_geometry_at(
    source_generation: u64,
    releases: &[Vec<Trace>],
    time: f64,
    display: TraceDisplay,
) -> Result<Dataset, DataError> {
    let mut geometry = Geometry::default();
    if let Some(first) = releases.first().filter(|_| time.is_finite()) {
        match display {
            TraceDisplay::Particles => {
                for point in first.iter().filter_map(|trace| trace.position_at(time)) {
                    geometry.vertex(point);
                }
            }
            TraceDisplay::Pathlines => {
                for trace in first {
                    let Some(start) = trace.points.first() else {
                        continue;
                    };
                    let forward = trace
                        .points
                        .last()
                        .is_some_and(|end| end.time >= start.time);
                    let mut path: Vec<_> = trace
                        .points
                        .iter()
                        .take_while(|point| {
                            if forward {
                                point.time <= time
                            } else {
                                point.time >= time
                            }
                        })
                        .map(|point| point.position)
                        .collect();
                    let head = trace.position_at(time);
                    if let Some(point) = head
                        && path.last() != Some(&point)
                    {
                        path.push(point);
                    }
                    geometry.line(&path);
                    if let Some(point) = head.filter(|_| path.len() > 1) {
                        geometry.vertex(point);
                    }
                }
            }
            TraceDisplay::Streaklines => {
                for seed in 0..first.len() {
                    let mut line = Vec::new();
                    for release in releases {
                        if let Some(point) =
                            release.get(seed).and_then(|trace| trace.position_at(time))
                        {
                            line.push(point);
                        } else {
                            geometry.line(&line);
                            line.clear();
                        }
                    }
                    geometry.line(&line);
                }
            }
        }
    }
    let connectivity = (0..geometry.points.len() as u64).collect();
    Dataset::new(
        source_generation,
        geometry.points,
        CellBlock {
            types: geometry.types.into(),
            offsets: geometry.offsets.into(),
            connectivity,
        },
        Vec::new(),
    )
}
