use super::{
    Association, Dataset, FlowError, Point, Seeds, StopReason, Trace, TraceOptions, Velocity, add,
    integrate, scale, seed_points, sub,
};

#[derive(Clone, Copy)]
pub struct FlowFrame<'a> {
    pub time: f64,
    pub dataset: &'a Dataset,
}

pub struct TemporalFlow<'a> {
    times: Vec<f64>,
    velocities: Vec<Velocity<'a>>,
    size: f64,
}

impl<'a> TemporalFlow<'a> {
    pub fn new(
        frames: &[FlowFrame<'a>],
        association: Association,
        field: &str,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self, FlowError> {
        if frames.len() < 2
            || frames.iter().any(|frame| !frame.time.is_finite())
            || frames.windows(2).any(|pair| {
                pair[0].time >= pair[1].time || !(pair[1].time - pair[0].time).is_finite()
            })
        {
            return Err(FlowError::InvalidFrameTimes);
        }
        let velocities = frames
            .iter()
            .map(|frame| {
                let field = frame
                    .dataset
                    .field(association, field)
                    .ok_or(FlowError::InvalidVelocityField)?;
                Velocity::new(frame.dataset, field, &cancelled)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let size = velocities
            .iter()
            .map(|v| v.size)
            .fold(f64::INFINITY, f64::min);
        Ok(Self {
            times: frames.iter().map(|frame| frame.time).collect(),
            velocities,
            size,
        })
    }

    fn bracket(&self, time: f64) -> Result<(usize, usize), FlowError> {
        if !time.is_finite() || time < self.times[0] || time > self.times[self.times.len() - 1] {
            return Err(FlowError::OutsideTimeRange);
        }
        let upper = self.times.partition_point(|&value| value < time);
        let lower = if self.times[upper] == time {
            upper
        } else {
            upper - 1
        };
        Ok((lower, upper))
    }

    fn at(&self, point: Point, time: f64) -> Result<Point, StopReason> {
        let (lo, hi) = self.bracket(time).map_err(|_| StopReason::TooLong)?;
        let first = self.velocities[lo].at(point)?;
        if lo == hi {
            return Ok(first);
        }
        let last = self.velocities[hi].at(point)?;
        let fraction = (time - self.times[lo]) / (self.times[hi] - self.times[lo]);
        Ok(add(first, scale(sub(last, first), fraction)))
    }

    pub fn seeds_at(
        &self,
        seeds: Seeds,
        time: f64,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Point>, FlowError> {
        let (frame, _) = self.bracket(time)?;
        seed_points(seeds, &self.velocities[frame], &cancelled)
    }

    pub fn pathlines(
        &self,
        seeds: Seeds,
        release: f64,
        observation: f64,
        mut options: TraceOptions,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Trace>, FlowError> {
        options.validate()?;
        options.min_speed = -1.0;
        let (frame, _) = self.bracket(release)?;
        self.bracket(observation)?;
        options.max_step = self
            .times
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .fold(options.max_step, f64::min);
        let end = if observation >= release {
            observation.min(release + options.max_time)
        } else {
            observation.max(release - options.max_time)
        };
        let seeds = seed_points(seeds, &self.velocities[frame], &cancelled)?;
        seeds
            .into_iter()
            .map(|seed| {
                let (points, reason) = integrate(
                    |p, t| self.at(p, t),
                    seed,
                    release,
                    end,
                    options,
                    self.size,
                    &cancelled,
                );
                if cancelled() {
                    return Err(FlowError::Cancelled);
                }
                Ok(Trace {
                    seed,
                    points,
                    backward_stop: (observation < release).then_some(reason),
                    forward_stop: (observation >= release).then_some(reason),
                })
            })
            .collect()
    }

    pub fn positions_at(
        &self,
        seeds: Seeds,
        release: f64,
        observation: f64,
        options: TraceOptions,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Option<Point>>, FlowError> {
        Ok(self
            .pathlines(seeds, release, observation, options, cancelled)?
            .into_iter()
            .map(|trace| {
                trace
                    .points
                    .last()
                    .filter(|point| point.time == observation)
                    .map(|point| point.position)
            })
            .collect())
    }

    pub fn streaklines(
        &self,
        seeds: Seeds,
        releases: &[f64],
        observation: f64,
        options: TraceOptions,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<Vec<Option<Point>>>, FlowError> {
        options.validate()?;
        self.bracket(observation)?;
        if releases.windows(2).any(|pair| pair[0] >= pair[1]) || releases.len() > 4096 {
            return Err(FlowError::InvalidSeeds);
        }
        if releases
            .iter()
            .any(|&release| release > observation || self.bracket(release).is_err())
        {
            return Err(FlowError::OutsideTimeRange);
        }
        let Some(&first_release) = releases.first() else {
            return Ok(Vec::new());
        };
        let (frame, _) = self.bracket(first_release)?;
        let points = seed_points(seeds, &self.velocities[frame], &cancelled)?;
        points
            .into_iter()
            .map(|point| {
                releases
                    .iter()
                    .map(|&time| {
                        Ok(self.positions_at(
                            Seeds::Point(point),
                            time,
                            observation,
                            options,
                            &cancelled,
                        )?[0])
                    })
                    .collect()
            })
            .collect()
    }
}
