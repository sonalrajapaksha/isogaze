use crate::{
    EngineDigest, PreparedCase, Progress, Provenance, SolveError, SolveLimits, docker::platform,
};
use isogaze_core::sidecar::open_regular;
use serde::Deserialize;
use std::{fs::OpenOptions, io::Read, path::Path};

const PREFIX_BYTES: u64 = 1024 * 1024;
const KEY: &[u8] = b"\"provenance\":";

pub fn read_solve_provenance(path: &Path) -> Result<Provenance, SolveError> {
    let mut bytes = Vec::new();
    open_regular(OpenOptions::new().read(true), path)?
        .take(PREFIX_BYTES)
        .read_to_end(&mut bytes)?;
    let value = bytes
        .get(0..bytes.len().min(128))
        .and_then(|prefix| prefix.windows(KEY.len()).position(|slice| slice == KEY))
        .and_then(|index| bytes.get(index + KEY.len()..))
        .ok_or_else(|| {
            SolveError::InvalidCase("the result has no readable solver provenance".into())
        })?;
    Provenance::deserialize(&mut serde_json::Deserializer::from_slice(value)).map_err(|error| {
        SolveError::InvalidCase(format!(
            "the result has incomplete solver provenance ({error})"
        ))
    })
}

pub fn solve_estimate(
    case: &PreparedCase,
    limits: SolveLimits,
    from: Option<&Path>,
    engine: Option<&EngineDigest>,
) -> Progress {
    let solver = case.solver();
    let historical = from
        .and_then(|path| read_solve_provenance(path).ok())
        .filter(|previous| {
            let same_route = match engine {
                Some(engine) => {
                    previous.engine_sha256.as_ref() == Some(engine)
                        && previous.platform
                            == format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
                }
                None => {
                    previous.engine_sha256.is_none()
                        && previous.image == solver.image()
                        && previous.platform == platform(solver)
                }
            };
            previous.exit_code == 0
                && previous.version == solver.version()
                && previous.continuation.is_none()
                && same_route
                && previous.host_os == std::env::consts::OS
                && serde_json::to_value(&previous.case).is_ok_and(|value| {
                    serde_json::to_value(case.document()).is_ok_and(|current| value == current)
                })
                && previous.mesh_sha256.as_deref() == case.mesh_sha256()
                && previous.cpu_cores == limits.cores.get()
                && previous.container_memory_limit_bytes == limits.memory_bytes.get()
                && previous.staging_limit_bytes == limits.disk_bytes.get()
        });
    match historical {
        Some(previous) => Progress::Estimate {
            expected_memory_bytes: previous.container_peak_bytes,
            expected_wall_ms: Some(
                previous
                    .solver_wall_ms
                    .saturating_add(previous.connector_wall_ms),
            ),
            reason: if previous.container_peak_bytes.is_some() {
                "Previous matching run on this operating system"
            } else {
                "Previous matching run has wall time only. It did not record peak memory"
            }
            .into(),
        },
        None => Progress::Estimate {
            expected_memory_bytes: None,
            expected_wall_ms: None,
            reason: "No comparable measurement for this case, engine and resource grant".into(),
        },
    }
}
