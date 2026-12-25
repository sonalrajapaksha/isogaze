use crate::{DISK_BYTES, MEMORY_BYTES, SolveError, WallTime};
use isogaze_core::resources::{Resources, available_disk_bytes, host_memory_snapshot};
use serde::{Deserialize, Serialize};
use std::{
    num::{NonZeroU32, NonZeroU64},
    path::Path,
    thread::available_parallelism,
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SolveGrant {
    pub cores: NonZeroU32,
    pub memory_bytes: NonZeroU64,
    pub disk_bytes: NonZeroU64,
}

impl Default for SolveGrant {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl SolveGrant {
    pub const DEFAULT: Self = Self {
        cores: NonZeroU32::MIN,
        memory_bytes: NonZeroU64::new(MEMORY_BYTES).unwrap(),
        disk_bytes: NonZeroU64::new(DISK_BYTES).unwrap(),
    };

    pub const fn limits(self, wall_time: WallTime) -> SolveLimits {
        SolveLimits {
            wall_time: wall_time.duration(),
            cores: self.cores,
            memory_bytes: self.memory_bytes,
            disk_bytes: self.disk_bytes,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SolveLimits {
    pub wall_time: Duration,
    pub cores: NonZeroU32,
    pub memory_bytes: NonZeroU64,
    pub disk_bytes: NonZeroU64,
}

impl From<WallTime> for SolveLimits {
    fn from(wall_time: WallTime) -> Self {
        SolveGrant::default().limits(wall_time)
    }
}

impl Default for SolveLimits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl SolveLimits {
    pub const DEFAULT: Self = SolveGrant::DEFAULT.limits(WallTime::DEFAULT);

    pub fn resources(self, staging_copies: u64) -> Resources {
        Resources {
            memory: self.memory_bytes.get().saturating_add(MEMORY_BYTES),
            disk: self.disk_bytes.get().saturating_mul(staging_copies),
            shared: 0,
        }
    }

    pub fn validate_host(self, staging_root: &Path) -> Result<(), SolveError> {
        let cores = available_parallelism().map_or(1, |cores| cores.get());
        if self.cores.get() as usize > cores {
            return Err(SolveError::Budget(format!(
                "the solve requests {} cores but the host has {cores} available",
                self.cores
            )));
        }
        match host_memory_snapshot() {
            Ok(host) if self.memory_bytes.get() > host.available_bytes => {
                return Err(SolveError::Budget(format!(
                    "the solve requests {} bytes of memory but the host has {} bytes available",
                    self.memory_bytes, host.available_bytes
                )));
            }
            Err(error) if self.memory_bytes.get() > MEMORY_BYTES => {
                return Err(SolveError::Budget(format!(
                    "cannot confirm host memory for the requested {} bytes ({error})",
                    self.memory_bytes
                )));
            }
            _ => {}
        }
        match available_disk_bytes(staging_root) {
            Ok(free) if self.disk_bytes.get() > free => {
                return Err(SolveError::Budget(format!(
                    "the solve requests {} staging bytes but {free} bytes are free",
                    self.disk_bytes
                )));
            }
            Err(error) if self.disk_bytes.get() > DISK_BYTES => {
                return Err(SolveError::Budget(format!(
                    "cannot confirm staging space for the requested {} bytes ({error})",
                    self.disk_bytes
                )));
            }
            _ => {}
        }
        if self.wall_time.is_zero() || self.wall_time.as_millis() > u64::MAX as u128 {
            return Err(SolveError::InvalidCase(
                "solve wall time is outside the supported range".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn exceeded(self) -> SolveError {
        SolveError::WallTimeExceeded {
            seconds: self.wall_time.as_secs_f64(),
        }
    }
}

impl crate::Solver {
    pub fn capability_grant(self) -> SolveGrant {
        if self != Self::CodeAster {
            return SolveGrant::DEFAULT;
        }
        static MINIMUM: std::sync::LazyLock<SolveGrant> = std::sync::LazyLock::new(|| {
            let catalog: serde_json::Value =
                serde_json::from_str(include_str!("../../../engines/catalog.json"))
                    .expect("the built-in engine catalogue is valid JSON");
            serde_json::from_value(catalog["code-aster-18.2.1"]["minimum_grant"].clone())
                .expect("the pinned Code_Aster recipe declares its minimum resources")
        });
        *MINIMUM
    }
}

impl SolveLimits {
    pub(crate) fn require_engine_minimum(self, solver: crate::Solver) -> Result<(), SolveError> {
        if solver == crate::Solver::CodeAster {
            let grant = solver.capability_grant();
            if self.memory_bytes < grant.memory_bytes || self.disk_bytes < grant.disk_bytes {
                return Err(SolveError::Budget(format!(
                    "Code_Aster requires at least {} MiB of memory and {} MiB of staging disk. Select a grant with both amounts or use CalculiX.",
                    grant.memory_bytes.get() >> 20,
                    grant.disk_bytes.get() >> 20
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod aster_limits {
    use super::*;
    use crate::Solver;

    #[test]
    fn a_smaller_explicit_grant_is_refused_before_launch() {
        let required = Solver::CodeAster
            .capability_grant()
            .limits(WallTime::default());
        for limited in [
            SolveLimits {
                memory_bytes: SolveLimits::DEFAULT.memory_bytes,
                ..required
            },
            SolveLimits {
                disk_bytes: SolveLimits::DEFAULT.disk_bytes,
                ..required
            },
        ] {
            assert!(
                matches!(limited.require_engine_minimum(Solver::CodeAster),Err(SolveError::Budget(message)) if message.contains("1500 MiB") && message.contains("384 MiB"))
            );
        }
        assert!(required.require_engine_minimum(Solver::CodeAster).is_ok());
        for solver in [Solver::Elmer, Solver::Calculix, Solver::OpenFoam] {
            assert_eq!(solver.capability_grant(), SolveGrant::DEFAULT);
        }
    }
}
