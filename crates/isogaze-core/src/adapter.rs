//! Supervised access to the optional VTK compatibility worker.
use crate::{
    Association, Dataset,
    graph::CancellationToken,
    resources::{Budget, Lease, ResourceError, Resources, supervise_adapter},
    vtk_series::{SeriesError, SourceGeneration},
    vtk_xml::{VtkXmlError, read_vtu_ascii},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use thiserror::Error;

const MAX_REQUEST_BYTES: u64 = 64 * 1024;
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub struct AdapterConfig {
    pub interpreter: PathBuf,
    pub worker: PathBuf,
    pub temporary_root: PathBuf,
    /// The operating system limits each worker-created file to this size.
    pub output_limit: u64,
    /// Reservation held for the lifetime of the decoded result; not an OS memory limit.
    pub memory_reservation: u64,
}
#[derive(Debug, Clone)]
pub struct AdapterRequest {
    pub format: String,
    pub source: PathBuf,
    pub block: Option<String>,
    pub object_kind: Option<String>,
    pub time: Option<f64>,
    /// None requests all arrays; an empty vector requests no arrays.
    pub fields: Option<Vec<(Association, String)>>,
}
pub struct AdapterResult {
    pub dataset: Dataset,
    pub metadata: Value,
    pub output_bytes: u64,
    _lease: Lease,
}
#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("VTK adapter is unavailable: {0}")]
    Unavailable(String),
    #[error("VTK adapter request is unsupported: {0}")]
    Unsupported(String),
    #[error("VTK adapter failed: {0}")]
    Worker(String),
    #[error("VTK adapter exceeded the output file limit of {0} bytes")]
    OutputLimit(u64),
    #[error("invalid adapter request: {0}")]
    InvalidRequest(String),
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error(transparent)]
    Generation(#[from] SeriesError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Vtu(#[from] VtkXmlError),
}
struct PrivateDirectory(PathBuf);
impl PrivateDirectory {
    fn create(root: &Path) -> std::io::Result<Self> {
        for _ in 0..100 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let serial = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("isogaze-vtk-{}-{now}-{serial}", std::process::id()));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "cannot create unique adapter directory",
        ))
    }
}
impl Drop for PrivateDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Decode one adapter result. The caller must check generation and cancellation again at publication.
pub fn read_adapter(
    config: &AdapterConfig,
    request: &AdapterRequest,
    budget: &Budget,
    cancellation: &CancellationToken,
    authority: &SourceGeneration,
    generation: u64,
) -> Result<AdapterResult, AdapterError> {
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    authority.require_current(generation)?;
    if config.output_limit == 0 || config.memory_reservation == 0 {
        return Err(AdapterError::InvalidRequest(
            "output limit and memory reservation must be positive".into(),
        ));
    }
    if !config.worker.is_file() {
        return Err(AdapterError::Unavailable(format!(
            "worker {} is missing",
            config.worker.display()
        )));
    }
    if request.time.is_some_and(|value| !value.is_finite()) {
        return Err(AdapterError::InvalidRequest("time must be finite".into()));
    }
    let disk = config
        .output_limit
        .checked_mul(2)
        .and_then(|x| x.checked_add(MAX_REQUEST_BYTES))
        .ok_or(ResourceError::TooLarge)?;
    let lease = budget.try_reserve(Resources {
        memory: config.memory_reservation,
        disk,
    })?;
    let directory = PrivateDirectory::create(&config.temporary_root)?;
    let input_path = directory.0.join("request.json");
    let response_path = directory.0.join("response.json");
    let output_path = directory.0.join("data.vtu");
    let source = request
        .source
        .to_str()
        .ok_or_else(|| AdapterError::InvalidRequest("source path must be valid UTF-8".into()))?;
    let output = output_path
        .to_str()
        .ok_or_else(|| AdapterError::InvalidRequest("temporary path must be valid UTF-8".into()))?;
    let mut value = json!({"format": request.format, "source": source, "output": output});
    if let Some(block) = &request.block {
        value["block"] = json!(block);
    }
    if let Some(kind) = &request.object_kind {
        value["object_kind"] = json!(kind);
    }
    if let Some(time) = request.time {
        value["time"] = json!(time);
    }
    if let Some(fields) = &request.fields {
        for (association, key) in [
            (Association::Point, "point_arrays"),
            (Association::Cell, "cell_arrays"),
        ] {
            value[key] = json!(
                fields
                    .iter()
                    .filter(|(a, _)| *a == association)
                    .map(|(_, name)| name)
                    .collect::<Vec<_>>()
            );
        }
    }
    let serialized =
        serde_json::to_vec(&value).map_err(|e| AdapterError::InvalidRequest(e.to_string()))?;
    if serialized.len() as u64 > MAX_REQUEST_BYTES {
        return Err(AdapterError::InvalidRequest(
            "request exceeds 64 KiB".into(),
        ));
    }
    File::create(&input_path)?.write_all(&serialized)?;
    let mut command = Command::new(&config.interpreter);
    command
        .arg(&config.worker)
        .arg("--request")
        .arg(&input_path)
        .arg("--response")
        .arg(&response_path);
    set_file_limit(&mut command, config.output_limit).map_err(|error| {
        if error.kind() == std::io::ErrorKind::Unsupported {
            AdapterError::Unavailable(error.to_string())
        } else {
            AdapterError::Io(error)
        }
    })?;
    let status = supervise_adapter(&mut command, cancellation).map_err(|e| {
        AdapterError::Unavailable(format!(
            "cannot start or supervise {}: {e}",
            config.interpreter.display()
        ))
    })?;
    let status = status.ok_or(ResourceError::Cancelled)?;
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    let output_bytes = fs::metadata(&output_path).map(|m| m.len()).unwrap_or(0);
    if output_bytes > config.output_limit
        || (!status.success() && output_bytes == config.output_limit)
    {
        return Err(AdapterError::OutputLimit(config.output_limit));
    }
    let response = read_response(&response_path).map_err(|e| AdapterError::Worker(format!("worker exited {status} without a valid response: {e}; ensure the interpreter has VTK installed")))?;
    let description = response
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("unspecified error");
    match response.get("status").and_then(Value::as_str) {
        Some("unsupported") => return Err(AdapterError::Unsupported(description.into())),
        Some("failed") if description.contains("No module named 'vtkmodules'") => {
            return Err(AdapterError::Unavailable(format!(
                "VTK is not installed for {}",
                config.interpreter.display()
            )));
        }
        Some("failed") => return Err(AdapterError::Worker(description.into())),
        Some("ok") if status.success() => {}
        _ => {
            return Err(AdapterError::Worker(format!(
                "inconsistent worker status: {status}"
            )));
        }
    }
    if output_bytes == 0 {
        return Err(AdapterError::Worker("worker produced no VTU output".into()));
    }
    authority.require_current(generation)?;
    let dataset = read_vtu_ascii(&output_path, generation)?;
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    authority.require_current(generation)?;
    Ok(AdapterResult {
        dataset,
        metadata: response,
        output_bytes,
        _lease: lease,
    })
}
fn read_response(path: &Path) -> Result<Value, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("response exceeds 64 KiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
#[cfg(unix)]
fn set_file_limit(command: &mut Command, limit: u64) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let limit = libc::rlim_t::try_from(limit)
        .map_err(|_| std::io::Error::other("file limit out of range"))?;
    // Only async-signal-safe setrlimit runs in the child between fork and exec.
    unsafe {
        command.pre_exec(move || {
            let value = libc::rlimit {
                rlim_cur: limit,
                rlim_max: limit,
            };
            if libc::setrlimit(libc::RLIMIT_FSIZE, &value) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    Ok(())
}
#[cfg(not(unix))]
fn set_file_limit(_command: &mut Command, _limit: u64) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "adapter output file limits are unavailable on this platform",
    ))
}
