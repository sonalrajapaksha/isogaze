use crate::{
    Association, Dataset,
    confinement::FilesystemConfinement,
    graph::CancellationToken,
    resources::{
        Budget, ContainmentPolicy, ResourceError, Resources, SupervisedExit,
        supervise_adapter_measured, supervise_filesystem_process,
    },
    vtk_series::{SeriesError, SourceGeneration},
    vtk_xml::{VtkXmlError, read_vtu_ascii_reader},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{BufReader, Read, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use thiserror::Error;

const MAX_REQUEST_BYTES: u64 = 64 * 1024;
const MAX_RESPONSE_BYTES: u64 = 64 * 1024;
pub const DEFAULT_ADAPTER_OUTPUT_LIMIT: u64 = 128 * 1024 * 1024;
pub const DEFAULT_ADAPTER_MEMORY_RESERVATION: u64 = 512 * 1024 * 1024;
pub const ENV_WORKER_MEMORY_LIMIT: &str = "ISOGAZE_WORKER_MEMORY_BYTES";
static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterFormat {
    Compatibility(crate::formats::Format),
    OpenFoam,
    OpenFoamDecomposed,
    VtkHdf,
    Exodus,
}

impl AdapterFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenFoam => "openfoam",
            Self::OpenFoamDecomposed => "openfoam_decomposed",
            Self::VtkHdf => "vtkhdf",
            Self::Exodus => "exodus",
            Self::Compatibility(format) => format.adapter_name().unwrap_or("unsupported"),
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "openfoam" => Some(Self::OpenFoam),
            "openfoam_decomposed" => Some(Self::OpenFoamDecomposed),
            "vtkhdf" => Some(Self::VtkHdf),
            "exodus" => Some(Self::Exodus),
            _ => crate::formats::FORMATS
                .iter()
                .find_map(|&(format, _, _, _)| {
                    (format.adapter_name() == Some(raw)).then_some(Self::Compatibility(format))
                }),
        }
    }

    pub fn source_root(self, path: &Path) -> std::io::Result<PathBuf> {
        use crate::formats::Format;
        let source = path.canonicalize()?;
        if matches!(
            self,
            Self::OpenFoam
                | Self::OpenFoamDecomposed
                | Self::Compatibility(
                    Format::Ensight
                        | Format::Xdmf
                        | Format::Fluent
                        | Format::Vtpd
                        | Format::Vtpc
                        | Format::Gltf
                )
        ) {
            return source
                .parent()
                .map(Path::to_path_buf)
                .ok_or_else(|| std::io::Error::other("source requires a containing directory"));
        }
        Ok(source)
    }

    pub fn detect_from_path(path: &Path) -> Option<Self> {
        use crate::formats::Format;
        match Format::detect(path)? {
            Format::OpenFoam => {
                let decomposed = path
                    .parent()
                    .is_some_and(|dir| dir.join("processor0").is_dir());
                Some(if decomposed {
                    Self::OpenFoamDecomposed
                } else {
                    Self::OpenFoam
                })
            }
            Format::VtkHdf => Some(Self::VtkHdf),
            Format::Exodus => Some(Self::Exodus),
            format => format.adapter_name().map(|_| Self::Compatibility(format)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct AdapterCatalog {
    pub format: String,
    pub backend: String,
    pub version: String,
    pub times: Vec<f64>,
    pub point_arrays: Vec<String>,
    pub cell_arrays: Vec<String>,
    pub blocks: Vec<String>,
    pub default_block: Option<String>,
    pub raw_metadata: Value,
    pub peak_footprint: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct AdapterConfig {
    pub interpreter: PathBuf,
    pub worker: PathBuf,
    pub temporary_root: PathBuf,
    pub output_limit: u64,
    pub memory_reservation: u64,
    pub readable_roots: Option<Vec<PathBuf>>,
}

impl AdapterConfig {
    pub fn discover_default() -> Result<Self, AdapterError> {
        let interpreter = std::env::var_os("ISOGAZE_VTK_PYTHON")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("python3"));
        let worker = find_worker_script()?;
        let memory_reservation = match std::env::var(ENV_WORKER_MEMORY_LIMIT) {
            Ok(raw) => raw
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|v| *v > 0)
                .ok_or_else(|| {
                    AdapterError::InvalidRequest(format!(
                        "{ENV_WORKER_MEMORY_LIMIT} must be a positive byte count, got '{raw}'"
                    ))
                })?,
            Err(_) => DEFAULT_ADAPTER_MEMORY_RESERVATION,
        };
        Ok(Self {
            interpreter,
            worker,
            temporary_root: std::env::temp_dir(),
            output_limit: DEFAULT_ADAPTER_OUTPUT_LIMIT,
            memory_reservation,
            readable_roots: None,
        })
    }
}

fn find_worker_script() -> Result<PathBuf, AdapterError> {
    if let Some(explicit) = std::env::var_os("ISOGAZE_VTK_WORKER").filter(|v| !v.is_empty()) {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
        return Err(AdapterError::Unavailable(format!(
            "ISOGAZE_VTK_WORKER points to missing file {}",
            path.display()
        )));
    }
    let rel = Path::new("tools/vtk-adapter/worker.py");
    let mut roots = Vec::new();
    if let Ok(exe) = std::env::current_exe().and_then(std::fs::canonicalize) {
        let mut cur = exe.parent();
        for _ in 0..5 {
            if let Some(dir) = cur {
                roots.push(dir.to_path_buf());
                cur = dir.parent();
            }
        }
    }
    for root in roots {
        let candidate = root.join(rel);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(AdapterError::Unavailable(
        "VTK adapter worker tools/vtk-adapter/worker.py was not found; set ISOGAZE_VTK_WORKER and ISOGAZE_VTK_PYTHON".into(),
    ))
}
#[derive(Debug, Clone)]
pub struct AdapterRequest {
    pub format: String,
    pub source: PathBuf,
    pub block: Option<String>,
    pub object_kind: Option<String>,
    pub time: Option<f64>,
    pub fields: Option<Vec<(Association, String)>>,
    pub extent: Option<[i64; 6]>,
}
pub struct AdapterResult {
    pub dataset: Dataset,
    pub metadata: Value,
    pub output_bytes: u64,
    pub decoded_sha256: String,
    pub peak_footprint: Option<u64>,
}
impl std::fmt::Debug for AdapterResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AdapterResult")
            .field("points", &self.dataset.points.len())
            .field("cells", &self.dataset.cells.types.len())
            .field("output_bytes", &self.output_bytes)
            .finish_non_exhaustive()
    }
}
#[derive(Debug, Error)]
pub enum AdapterError {
    #[error(
        "adapter worker exceeded its {limit}-byte memory limit (peak sampled {peak} bytes) and was killed"
    )]
    WorkerMemory { limit: u64, peak: u64 },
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
        let root = root.canonicalize()?;
        for _ in 0..100 {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let serial = NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("isogaze-vtk-{}-{now}-{serial}", std::process::id()));
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = fs::DirBuilder::new();
                builder.mode(0o700);
                builder
            };
            #[cfg(not(unix))]
            let builder = fs::DirBuilder::new();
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

fn compatibility_config(
    config: &AdapterConfig,
    format: &str,
    source: &Path,
) -> Result<Option<AdapterConfig>, AdapterError> {
    if config.readable_roots.is_some() {
        return Ok(None);
    }
    let Some(format @ AdapterFormat::Compatibility(_)) = AdapterFormat::parse(format) else {
        return Ok(None);
    };
    let root = format.source_root(source)?;
    let mut config = config.clone();
    config.readable_roots = Some(vec![root]);
    Ok(Some(config))
}

pub fn inspect_adapter(
    config: &AdapterConfig,
    format: &str,
    source: &Path,
    cancellation: &CancellationToken,
) -> Result<AdapterCatalog, AdapterError> {
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    if config.output_limit == 0 {
        return Err(AdapterError::InvalidRequest(
            "output limit must be positive".into(),
        ));
    }
    require_runnable(config)?;
    if !source.is_file() {
        return Err(AdapterError::Io(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("source file does not exist: {}", source.display()),
        )));
    }
    let confined = compatibility_config(config, format, source)?;
    let config = confined.as_ref().unwrap_or(config);
    let canonical;
    let source = if config.readable_roots.is_some() {
        canonical = source.canonicalize()?;
        &canonical
    } else {
        source
    };
    let source_str = source
        .to_str()
        .ok_or_else(|| AdapterError::InvalidRequest("source path must be valid UTF-8".into()))?;
    let directory = PrivateDirectory::create(&config.temporary_root)?;
    let input_path = directory.0.join("request.json");
    let response_path = directory.0.join("response.json");
    let value = json!({
        "format": format,
        "source": source_str,
        "inspect_only": true,
        "confined": config.readable_roots.is_some(),
    });
    let serialized =
        serde_json::to_vec(&value).map_err(|e| AdapterError::InvalidRequest(e.to_string()))?;
    File::create(&input_path)?.write_all(&serialized)?;
    let exit = run_worker(
        config,
        &directory.0,
        &input_path,
        &response_path,
        config.output_limit.min(MAX_RESPONSE_BYTES * 4),
        cancellation,
    )?;
    check_worker_memory(&exit, config.memory_reservation)?;
    let peak_footprint = exit.peak_footprint;
    let status = exit.status.ok_or(ResourceError::Cancelled)?;
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    let response = read_response(&response_path).map_err(|e| {
        AdapterError::Worker(format!(
            "worker exited {status} without a valid response: {e}; ensure the interpreter has VTK installed"
        ))
    })?;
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
    let string_list = |val: Option<&Value>| -> Vec<String> {
        val.and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    };
    let times = response
        .get("times")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_f64).collect())
        .unwrap_or_default();
    let available = response.get("available_arrays");
    Ok(AdapterCatalog {
        format: response
            .get("format")
            .and_then(Value::as_str)
            .unwrap_or(format)
            .to_string(),
        backend: response
            .get("backend")
            .and_then(Value::as_str)
            .unwrap_or("VTK")
            .to_string(),
        version: response
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string(),
        times,
        point_arrays: string_list(available.and_then(|v| v.get("point"))),
        cell_arrays: string_list(available.and_then(|v| v.get("cell"))),
        blocks: string_list(response.get("blocks")),
        default_block: response
            .get("default_block")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned),
        raw_metadata: response,
        peak_footprint,
    })
}

fn check_worker_memory(exit: &SupervisedExit, limit: u64) -> Result<(), AdapterError> {
    if exit.over_limit {
        return Err(AdapterError::WorkerMemory {
            limit,
            peak: exit.peak_footprint.unwrap_or(0),
        });
    }
    Ok(())
}

pub fn read_adapter(
    config: &AdapterConfig,
    request: &AdapterRequest,
    budget: &Budget,
    cancellation: &CancellationToken,
    authority: &SourceGeneration,
    generation: u64,
) -> Result<AdapterResult, AdapterError> {
    read_adapter_with_results(
        config,
        request,
        budget,
        cancellation,
        authority,
        generation,
        false,
    )
}

pub(crate) fn read_adapter_with_results(
    config: &AdapterConfig,
    request: &AdapterRequest,
    budget: &Budget,
    cancellation: &CancellationToken,
    authority: &SourceGeneration,
    generation: u64,
    exodus_results: bool,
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
    require_runnable(config)?;
    if request.time.is_some_and(|value| !value.is_finite()) {
        return Err(AdapterError::InvalidRequest("time must be finite".into()));
    }
    let confined = compatibility_config(config, &request.format, &request.source)?;
    let config = confined.as_ref().unwrap_or(config);
    let disk = config
        .output_limit
        .checked_mul(2)
        .and_then(|x| x.checked_add(MAX_REQUEST_BYTES))
        .ok_or(ResourceError::TooLarge)?;
    let lease = budget.try_reserve(Resources {
        memory: config.memory_reservation,
        disk,
        ..Resources::default()
    })?;
    let directory = PrivateDirectory::create(&config.temporary_root)?;
    let input_path = directory.0.join("request.json");
    let response_path = directory.0.join("response.json");
    let output_path = directory.0.join("data.vtu");
    let canonical;
    let source = if config.readable_roots.is_some() {
        canonical = request.source.canonicalize()?;
        &canonical
    } else {
        &request.source
    };
    let source = source
        .to_str()
        .ok_or_else(|| AdapterError::InvalidRequest("source path must be valid UTF-8".into()))?;
    let output = output_path
        .to_str()
        .ok_or_else(|| AdapterError::InvalidRequest("temporary path must be valid UTF-8".into()))?;
    let mut value = json!({"format": request.format, "source": source, "output": output, "confined": config.readable_roots.is_some()});
    if exodus_results {
        value["exodus_results"] = json!(true);
    }
    if let Some(block) = &request.block {
        value["block"] = json!(block);
    }
    if let Some(kind) = &request.object_kind {
        value["object_kind"] = json!(kind);
    }
    if let Some(time) = request.time {
        value["time"] = json!(time);
    }
    if let Some(extent) = request.extent {
        if request.format != "vtkhdf"
            || extent.iter().any(|v| *v < 0)
            || extent[0] > extent[1]
            || extent[2] > extent[3]
            || extent[4] > extent[5]
        {
            return Err(AdapterError::InvalidRequest(
                "extent must be a non-negative, ordered VTKHDF image-data point extent".into(),
            ));
        }
        value["extent"] = json!(extent);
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
    let exit = run_worker(
        config,
        &directory.0,
        &input_path,
        &response_path,
        config.output_limit,
        cancellation,
    )?;
    check_worker_memory(&exit, config.memory_reservation)?;
    let peak_footprint = exit.peak_footprint;
    let status = exit.status.ok_or(ResourceError::Cancelled)?;
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    let output = open_worker_file(&output_path);
    let output_bytes = output
        .as_ref()
        .ok()
        .and_then(|file| file.metadata().ok())
        .map_or(0, |m| m.len());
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
    let mut output = output?;
    let decoded_sha256 = crate::project::sha256_reader((&mut output).take(output_bytes))?;
    output.rewind()?;
    let dataset = read_vtu_ascii_reader(BufReader::new(output), generation)?;
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    authority.require_current(generation)?;
    drop(directory);
    drop(lease);
    Ok(AdapterResult {
        dataset,
        metadata: response,
        output_bytes,
        decoded_sha256,
        peak_footprint,
    })
}
fn run_worker(
    config: &AdapterConfig,
    staging: &Path,
    request: &Path,
    response: &Path,
    file_limit: u64,
    cancellation: &CancellationToken,
) -> Result<SupervisedExit, AdapterError> {
    let worker = if config.readable_roots.is_some() {
        config.worker.canonicalize()?
    } else {
        config.worker.clone()
    };
    let configure = |command: &mut Command| {
        command
            .arg(&worker)
            .arg("--request")
            .arg(request)
            .arg("--response")
            .arg(response);
        set_file_limit(command, file_limit)
    };
    let memory = Some(config.memory_reservation);
    let exit = if let Some(readable) = &config.readable_roots {
        let interpreter = resolve_interpreter(&config.interpreter)?;
        let staging = staging.canonicalize()?;
        let filesystem = FilesystemConfinement {
            readable: readable.clone(),
            runtime: python_runtime(&interpreter, &worker, &staging, memory, cancellation)?,
            staging,
        };
        supervise_filesystem_process(
            &interpreter,
            &filesystem,
            cancellation,
            ContainmentPolicy::default(),
            memory,
            |command| {
                command
                    .env_clear()
                    .env("HOME", &filesystem.staging)
                    .env("TMPDIR", &filesystem.staging)
                    .args(["-I", "-B"]);
                configure(command)
            },
        )
    } else {
        let mut command = Command::new(&config.interpreter);
        configure(&mut command).map_err(|error| {
            if error.kind() == std::io::ErrorKind::Unsupported {
                AdapterError::Unavailable(error.to_string())
            } else {
                AdapterError::Io(error)
            }
        })?;
        supervise_adapter_measured(&mut command, cancellation, memory)
    };
    exit.map_err(|error| {
        AdapterError::Unavailable(format!(
            "cannot start or supervise {}: {error}",
            config.interpreter.display()
        ))
    })
}

fn python_runtime(
    interpreter: &Path,
    worker: &Path,
    staging: &Path,
    memory_limit: Option<u64>,
    cancellation: &CancellationToken,
) -> Result<Vec<PathBuf>, AdapterError> {
    let response = staging.join("python-runtime.json");
    let venv_configs: Vec<_> = interpreter
        .ancestors()
        .skip(1)
        .take(2)
        .map(|directory| directory.join("pyvenv.cfg"))
        .filter(|path| path.is_file())
        .collect();
    let mut probe = Command::new(interpreter);
    probe.env_clear().current_dir(staging).args([
        "-I", "-S", "-B", "-c",
        r#"import json, os, site, sys, sysconfig
paths = sys.path + site.getsitepackages()
scheme = 'venv' if 'venv' in sysconfig.get_scheme_names() else 'posix_prefix'
for config in sys.argv[2:]:
    prefix = os.path.dirname(config)
    libraries = sysconfig.get_paths(scheme, vars={'base': prefix, 'platbase': prefix})
    paths.extend([libraries['purelib'], libraries['platlib']])
with open(sys.argv[1], 'x') as response:
    json.dump(sorted({os.path.realpath(path) for path in paths if path and os.path.isdir(path)}), response)
"#,
    ]).arg(&response).args(&venv_configs);
    set_file_limit(&mut probe, MAX_RESPONSE_BYTES)?;
    let exit = supervise_adapter_measured(&mut probe, cancellation, memory_limit)?;
    if let Some(limit) = memory_limit {
        check_worker_memory(&exit, limit)?;
    }
    if !exit.status.ok_or(ResourceError::Cancelled)?.success() {
        return Err(AdapterError::Unavailable(
            "cannot locate Python runtime libraries".into(),
        ));
    }
    let mut runtime: Vec<PathBuf> =
        serde_json::from_value(read_response(&response).map_err(AdapterError::Unavailable)?)
            .map_err(|error| AdapterError::Unavailable(error.to_string()))?;
    fs::remove_file(response)?;
    runtime.push(interpreter.canonicalize()?);
    runtime.push(worker.to_path_buf());
    for config in venv_configs {
        runtime.push(config.canonicalize()?);
    }
    #[cfg(target_os = "macos")]
    if let Some(framework) = interpreter
        .canonicalize()?
        .ancestors()
        .find(|path| {
            path.parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "Versions")
                && path
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == "Python.framework")
        })
        .map(Path::to_path_buf)
    {
        runtime.push(framework.join("Python"));
    }
    Ok(runtime)
}

fn resolve_interpreter(program: &Path) -> Result<PathBuf, AdapterError> {
    if program.components().count() > 1 {
        return Ok(std::env::current_dir()?.join(program));
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|path| path.is_absolute())
        .map(|path| path.join(program))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            AdapterError::Unavailable(format!("interpreter {} is missing", program.display()))
        })
}

fn open_worker_file(path: &Path) -> std::io::Result<File> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "worker output must be a regular file",
        ));
    }
    Ok(file)
}

fn require_runnable(config: &AdapterConfig) -> Result<(), AdapterError> {
    if !config.worker.is_file() {
        return Err(AdapterError::Unavailable(format!(
            "worker {} is missing",
            config.worker.display()
        )));
    }
    let names_a_path = config.interpreter.components().count() > 1;
    if names_a_path && !config.interpreter.is_file() {
        return Err(AdapterError::Unavailable(format!(
            "interpreter {} is missing",
            config.interpreter.display()
        )));
    }
    Ok(())
}
fn read_response(path: &Path) -> Result<Value, String> {
    let mut bytes = Vec::new();
    open_worker_file(path)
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
pub fn set_file_limit(command: &mut Command, limit: u64) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let limit = libc::rlim_t::try_from(limit)
        .map_err(|_| std::io::Error::other("file limit out of range"))?;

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
pub fn set_file_limit(_command: &mut Command, _limit: u64) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "adapter output file limits are unavailable on this platform",
    ))
}
