use crate::{SolveError, SolveLimits};
use isogaze_core::resources::process_cpu_time;
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const WALL_TIME_PER_PROCESSOR_TIME: u32 = 5;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum B29Clock {
    #[default]
    Wall,
    Processor,
}

pub(super) struct Meter {
    clock: B29Clock,
    limits: SolveLimits,
    started: Instant,
    host: Option<Duration>,
    containers: Cell<Option<Duration>>,
}

pub(super) struct Budget {
    pub limits: SolveLimits,
    pub processor_time: Option<Duration>,
}

impl Meter {
    pub(super) fn start(clock: B29Clock, limits: SolveLimits) -> Self {
        Self {
            clock,
            limits,
            started: Instant::now(),
            host: process_cpu_time().ok(),
            containers: Cell::new(Some(Duration::ZERO)),
        }
    }

    pub(super) fn add(&self, container: Option<Duration>) {
        let sum = self.containers.get().zip(container).map(|(a, b)| a + b);
        self.containers.set(sum);
    }

    pub(super) fn processor_time(&self) -> Option<Duration> {
        let host = process_cpu_time().ok()?.checked_sub(self.host?)?;
        Some(self.containers.get()? + host)
    }

    fn used(&self) -> Result<Duration, SolveError> {
        match self.clock {
            B29Clock::Wall => Ok(self.started.elapsed()),
            B29Clock::Processor => self.processor_time().ok_or_else(|| {
                SolveError::Unsupported("the processor time could not be measured".into())
            }),
        }
    }

    pub(super) fn is_over(&self) -> bool {
        self.used().is_ok_and(|used| used >= self.limits.wall_time)
    }

    pub(super) fn budget(&self) -> Result<Budget, SolveError> {
        let left = self
            .limits
            .wall_time
            .checked_sub(self.used()?)
            .filter(|time| !time.is_zero())
            .ok_or(SolveError::WallTimeExceeded {
                seconds: self.limits.wall_time.as_secs_f64(),
            })?;
        let (wall_time, processor_time) = match self.clock {
            B29Clock::Wall => (left, None),
            B29Clock::Processor => (left * WALL_TIME_PER_PROCESSOR_TIME, Some(left)),
        };
        Ok(Budget {
            limits: SolveLimits {
                wall_time,
                ..self.limits
            },
            processor_time,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WallTime;

    fn meter(clock: B29Clock) -> Meter {
        Meter::start(clock, WallTime::from_seconds(30).unwrap().into())
    }

    #[test]
    fn a_container_uses_up_processor_time_but_not_wall_time() {
        for (clock, is_over) in [(B29Clock::Wall, false), (B29Clock::Processor, cfg!(unix))] {
            let meter = meter(clock);
            meter.add(Some(Duration::from_secs(31)));
            assert_eq!(meter.is_over(), is_over);
        }
    }

    #[test]
    #[cfg(unix)]
    fn an_unmeasured_container_is_refused_on_the_processor_clock() {
        let meter = meter(B29Clock::Processor);
        meter.add(None);
        assert!(meter.budget().is_err());
    }
}
