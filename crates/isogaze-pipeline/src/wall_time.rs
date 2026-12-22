use crate::SolveError;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u64", into = "u64")]
pub struct WallTime(u64);

impl WallTime {
    pub const MINIMUM_SECONDS: u64 = 1;
    pub const MAXIMUM_SECONDS: u64 = 3600;
    pub const DEFAULT: Self = Self(120);

    pub fn from_seconds(seconds: u64) -> Result<Self, SolveError> {
        if (Self::MINIMUM_SECONDS..=Self::MAXIMUM_SECONDS).contains(&seconds) {
            Ok(Self(seconds))
        } else {
            Err(SolveError::InvalidCase(format!(
                "a wall time of {seconds} s is outside {} s to {} s",
                Self::MINIMUM_SECONDS,
                Self::MAXIMUM_SECONDS
            )))
        }
    }

    pub const fn duration(self) -> Duration {
        Duration::from_secs(self.0)
    }
}

impl Default for WallTime {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl TryFrom<u64> for WallTime {
    type Error = SolveError;

    fn try_from(seconds: u64) -> Result<Self, SolveError> {
        Self::from_seconds(seconds)
    }
}

impl From<WallTime> for u64 {
    fn from(wall_time: WallTime) -> Self {
        wall_time.0
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SolveLimits {
    pub wall_time: Duration,
}

impl From<WallTime> for SolveLimits {
    fn from(wall_time: WallTime) -> Self {
        Self {
            wall_time: wall_time.duration(),
        }
    }
}

impl Default for SolveLimits {
    fn default() -> Self {
        WallTime::DEFAULT.into()
    }
}

impl SolveLimits {
    pub(crate) fn exceeded(&self) -> SolveError {
        SolveError::Budget(format!(
            "the run reached its wall time limit of {} s and was stopped. Raise the limit, up to {} s, or reduce the problem",
            self.wall_time.as_secs_f64(),
            WallTime::MAXIMUM_SECONDS
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wall_time_is_bounded_when_built_and_when_read() {
        assert_eq!(WallTime::default().duration(), Duration::from_secs(120));
        for seconds in [1, 3600] {
            let parsed: WallTime = serde_json::from_str(&seconds.to_string()).unwrap();
            assert_eq!(parsed, WallTime::from_seconds(seconds).unwrap());
        }
        for text in ["0", "3601", "-1", "1.5", "\"120\""] {
            assert!(serde_json::from_str::<WallTime>(text).is_err(), "{text}");
        }
    }
}
