use crate::{Association, CellBlock, DataError, Dataset, Field};

use super::Point;

pub struct SteadyParticleTrack<'a> {
    geometry: &'a Dataset,
    time: &'a Field,
    interval: [f64; 2],
}

impl<'a> SteadyParticleTrack<'a> {
    pub fn new(geometry: &'a Dataset) -> Option<Self> {
        let time = geometry.fields.iter().rev().find(|field| {
            field.association == Association::Point
                && field.components == 1
                && field.name.ends_with("trace_time_s")
        })?;
        let mut interval = [f64::INFINITY, f64::NEG_INFINITY];
        let mut start = 0;
        for (&end, &kind) in geometry
            .cells
            .offsets
            .iter()
            .zip(geometry.cells.types.iter())
        {
            let end = end as usize;
            let from = std::mem::replace(&mut start, end);
            if !matches!(kind, 3 | 4) {
                continue;
            }
            if let (Some(first), Some(last)) = (
                time.values
                    .value_f64(geometry.cells.connectivity[from] as usize),
                time.values
                    .value_f64(geometry.cells.connectivity[end - 1] as usize),
            ) && first.is_finite()
                && last.is_finite()
                && first <= last
            {
                interval[0] = interval[0].min(first);
                interval[1] = interval[1].max(last);
            }
        }
        if interval[0] >= interval[1] {
            return None;
        }
        Some(Self {
            geometry,
            time,
            interval,
        })
    }

    pub fn interval(&self) -> [f64; 2] {
        self.interval
    }

    pub fn positions(&self, time: f64) -> Vec<Point> {
        if !time.is_finite() {
            return Vec::new();
        }
        let mesh = self.geometry;
        let value_at = |point: u64| self.time.values.value_f64(point as usize);
        let mut start = 0;
        mesh.cells
            .offsets
            .iter()
            .zip(mesh.cells.types.iter())
            .filter_map(|(&end, &kind)| {
                let end = end as usize;
                let points = &mesh.cells.connectivity[std::mem::replace(&mut start, end)..end];
                if !matches!(kind, 3 | 4) {
                    return None;
                }
                let first = value_at(*points.first()?)?;
                let last = value_at(*points.last()?)?;
                if !(first..=last).contains(&time) {
                    return None;
                }
                let right =
                    points.partition_point(|&point| value_at(point).is_some_and(|t| t < time));
                let next = *points.get(right)?;
                let upper = value_at(next)?;
                let position = mesh.points[next as usize];
                if upper == time {
                    return Some(position);
                }
                let previous = *points.get(right.checked_sub(1)?)?;
                let lower = value_at(previous)?;
                let fraction = (time - lower) / (upper - lower);
                let previous = mesh.points[previous as usize];
                Some(std::array::from_fn(|axis| {
                    previous[axis] * (1.0 - fraction) + position[axis] * fraction
                }))
            })
            .collect()
    }

    pub fn geometry_at(&self, time: f64) -> Result<Dataset, DataError> {
        let points = self.positions(time);
        let count = points.len() as u64;
        Dataset::new(
            self.geometry.source_generation,
            points,
            CellBlock {
                types: vec![1; count as usize].into(),
                offsets: (1..=count).collect(),
                connectivity: (0..count).collect(),
            },
            Vec::new(),
        )
    }
}
