use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use isogaze_core::{
    adapter::set_file_limit,
    confinement::FilesystemConfinement,
    formats::{DECODE_RESERVATION, Format, INPUT_LIMIT, read_mesh_bytes, write_dataset},
    graph::CancellationToken,
    project::sha256_bytes,
    resources::{ContainmentPolicy, Resources, supervise_filesystem_process_with_io},
    sidecar::{read_regular, write_atomic},
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CliError, file_formats::format_error, product_budgets};

const MANIFEST_LIMIT: u64 = 64 * 1024;
const PROGRAM_LIMIT: u64 = 32 * 1024 * 1024;
const HELP: &str = "usage: isogaze plugin install <manifest> | enable <name> | disable <name> | run <name> <input> <output> [parameters.json]";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    name: String,
    executable: String,
    kind: Kind,
    parameters: BTreeMap<String, Parameter>,
    memory_mib: u64,
    timeout_ms: u64,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Reader,
    Filter,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Parameter {
    Boolean,
    Integer,
    Number,
    String,
}

fn invalid(error: impl std::fmt::Display) -> CliError {
    CliError::invalid(error.to_string())
}

fn slug(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

fn required(path: &Path, limit: u64) -> Result<Vec<u8>, CliError> {
    read_regular(path, limit)
        .map_err(invalid)?
        .ok_or_else(|| invalid(format!("missing {}", path.display())))
}

fn root() -> Result<PathBuf, CliError> {
    let directory = std::env::var_os("ISOGAZE_PLUGIN_ROOT")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".isogaze").join("plugins")))
        .ok_or_else(|| invalid("set ISOGAZE_PLUGIN_ROOT to a plugin registry directory"))?;
    fs::create_dir_all(&directory).map_err(invalid)?;
    directory.canonicalize().map_err(invalid)
}

fn directory(name: &str) -> Result<PathBuf, CliError> {
    if !slug(name) {
        return Err(invalid("invalid plugin name"));
    }
    let path = root()?.join(name);
    if !fs::symlink_metadata(&path).map_err(invalid)?.is_dir() {
        return Err(invalid("plugin directory must be a regular directory"));
    }
    Ok(path)
}

fn manifest(bytes: &[u8]) -> Result<Manifest, CliError> {
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(invalid)?;
    if manifest.version != 1
        || !slug(&manifest.name)
        || !slug(&manifest.executable)
        || !(16..=1024).contains(&manifest.memory_mib)
        || !(10..=60_000).contains(&manifest.timeout_ms)
        || manifest.parameters.len() > 64
        || !manifest.parameters.keys().all(|key| slug(key))
    {
        return Err(invalid("invalid plugin manifest or limits"));
    }
    Ok(manifest)
}

fn install(path: &Path) -> Result<String, CliError> {
    let bytes = required(path, MANIFEST_LIMIT)?;
    let info = manifest(&bytes)?;
    let program = required(&path.with_file_name(&info.executable), PROGRAM_LIMIT)?;
    let registry = root()?;
    let temporary = tempfile::tempdir_in(&registry).map_err(invalid)?;
    fs::write(temporary.path().join("manifest.json"), bytes).map_err(invalid)?;
    let executable = temporary.path().join("program");
    fs::write(&executable, program).map_err(invalid)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o500)).map_err(invalid)?;
    }
    let destination = registry.join(&info.name);
    if destination.symlink_metadata().is_ok() {
        return Err(invalid("a plugin with this name is already installed"));
    }
    fs::rename(temporary.path(), destination).map_err(invalid)?;
    Ok(info.name)
}

fn digest(path: &Path) -> Result<String, CliError> {
    let metadata = required(&path.join("manifest.json"), MANIFEST_LIMIT)?;
    let program = required(&path.join("program"), PROGRAM_LIMIT)?;
    Ok(format!(
        "{}\n{}\n",
        sha256_bytes(&metadata),
        sha256_bytes(&program)
    ))
}

fn parameters(info: &Manifest, path: Option<&Path>) -> Result<BTreeMap<String, Value>, CliError> {
    let values: BTreeMap<String, Value> = if let Some(path) = path {
        serde_json::from_slice(&required(path, MANIFEST_LIMIT)?).map_err(invalid)?
    } else {
        BTreeMap::new()
    };
    if values.len() != info.parameters.len() {
        return Err(invalid("supply exactly the plugin's declared parameters"));
    }
    for (name, kind) in &info.parameters {
        let value = values
            .get(name)
            .ok_or_else(|| invalid(format!("missing plugin parameter {name}")))?;
        let valid = match kind {
            Parameter::Boolean => value.is_boolean(),
            Parameter::Integer => value.as_i64().is_some() || value.as_u64().is_some(),
            Parameter::Number => value.as_f64().is_some(),
            Parameter::String => value.as_str().is_some_and(|v| v.len() <= 4096),
        };
        if !valid {
            return Err(invalid(format!(
                "invalid type or size for plugin parameter {name}"
            )));
        }
    }
    Ok(values)
}

fn execute(
    name: &str,
    input: &Path,
    output: &Path,
    params: Option<&Path>,
    token: CancellationToken,
) -> Result<(), CliError> {
    let directory = directory(name)?;
    let enabled = read_regular(&directory.join("enabled"), 1024).map_err(invalid)?;
    if enabled.as_deref() != Some(digest(&directory)?.as_bytes()) {
        return Err(invalid(
            "plugin must be enabled by name and match the approved files",
        ));
    }
    let info = manifest(&required(&directory.join("manifest.json"), MANIFEST_LIMIT)?)?;
    if info.name != name {
        return Err(invalid("installed plugin name mismatch"));
    }
    let params = parameters(&info, params)?;
    let input = input.canonicalize().map_err(invalid)?;
    if !input.is_file() {
        return Err(invalid("plugin input must be a regular file"));
    }
    if matches!(info.kind, Kind::Filter) && Format::detect(&input) != Some(Format::Vtu) {
        return Err(invalid("filter plugins require a VTU input"));
    }
    let format = Format::detect(output).ok_or_else(|| invalid("unknown plugin output format"))?;
    let program = directory.join("program");
    let memory = info.memory_mib * 1024 * 1024;
    let budgets = product_budgets()?;
    let _lease = budgets
        .reserve(
            Resources {
                memory: memory + DECODE_RESERVATION,
                disk: INPUT_LIMIT as u64 * 2,
                ..Resources::default()
            },
            name,
        )
        .map_err(CliError::from_admission)?;
    let staging = tempfile::tempdir().map_err(invalid)?;
    let staging_root = staging.path().canonicalize().map_err(invalid)?;
    let produced = staging_root.join("result.vtu");
    let filesystem = FilesystemConfinement {
        readable: vec![input.clone()],
        runtime: vec![program.clone()],
        staging: staging_root,
    };
    let request_path = filesystem.staging.join("request.json");
    let request = json!({"version": 1, "kind": if matches!(info.kind, Kind::Reader) { "reader" } else { "filter" }, "input": input, "output": produced, "parameters": params});
    let mut request_file = File::create(&request_path).map_err(invalid)?;
    serde_json::to_writer(&mut request_file, &request).map_err(invalid)?;
    writeln!(request_file).map_err(invalid)?;
    drop(request_file);
    let input_channel = File::open(request_path).map_err(invalid)?;
    let (result, timed_out) = std::thread::scope(|scope| {
        let (stop, timer) = std::sync::mpsc::channel();
        let cancellation = token.clone();
        let timeout = scope.spawn(move || {
            let expired = matches!(
                timer.recv_timeout(Duration::from_millis(info.timeout_ms)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            );
            if expired {
                cancellation.cancel();
            }
            expired
        });
        let result = supervise_filesystem_process_with_io(
            &program,
            &filesystem,
            &token,
            ContainmentPolicy {
                grace_period: Duration::ZERO,
                ..ContainmentPolicy::default()
            },
            Some(memory),
            |command| {
                command
                    .env_clear()
                    .env("HOME", &filesystem.staging)
                    .env("TMPDIR", &filesystem.staging);
                set_file_limit(command, INPUT_LIMIT as u64)
            },
            |command| {
                command
                    .stdin(input_channel)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
            },
        );
        let _ = stop.send(());
        (result, timeout.join().unwrap_or_default())
    });
    let result = result.map_err(invalid)?;
    if result.over_limit {
        return Err(invalid("plugin exceeded its memory limit"));
    }
    if timed_out {
        return Err(invalid("plugin exceeded its time limit"));
    }
    if token.is_cancelled() {
        return Err(invalid("plugin coordinator disconnected"));
    }
    if !result.status.is_some_and(|status| status.success()) {
        return Err(invalid("plugin failed inside filesystem confinement"));
    }
    let bytes = required(&produced, INPUT_LIMIT as u64)?;
    let dataset = read_mesh_bytes(&bytes, Format::Vtu, 1).map_err(format_error)?;
    write_dataset(output, format, &dataset).map_err(format_error)
}

pub(super) fn run(args: &[String]) -> Result<(), CliError> {
    let result = match args {
        [command, file] if command == "install" => json!({"installed": install(Path::new(file))?}),
        [command, name] if command == "enable" => {
            let path = directory(name)?;
            let approval = digest(&path)?;
            write_atomic(&path.join("enabled"), approval.as_bytes()).map_err(invalid)?;
            json!({"enabled": name})
        }
        [command, name] if command == "disable" => {
            let path = directory(name)?.join("enabled");
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(invalid(error)),
            }
            json!({"disabled": name})
        }
        [command, _, _, output, rest @ ..] if command == "run" && rest.len() <= 1 => {
            let mut child = std::process::Command::new(std::env::current_exe().map_err(invalid)?)
                .arg("plugin-worker")
                .args(&args[1..])
                .stdin(Stdio::piped())
                .spawn()
                .map_err(invalid)?;
            let lifeline = child.stdin.take();
            let status = child.wait().map_err(invalid)?;
            drop(lifeline);
            if !status.success() {
                return Err(invalid("plugin worker did not complete"));
            }
            json!({"output": output})
        }
        _ => return Err(invalid(HELP)),
    };
    println!("{result}");
    Ok(())
}

pub(super) fn worker(args: &[String]) -> Result<(), CliError> {
    let [name, source, output, rest @ ..] = args else {
        return Err(invalid(HELP));
    };
    if rest.len() > 1 {
        return Err(invalid(HELP));
    }
    let cancellation = CancellationToken::default();
    let parent = cancellation.clone();
    crate::parent_lifetime::on_input_end(move || parent.cancel());
    execute(
        name,
        Path::new(source),
        Path::new(output),
        rest.first().map(Path::new),
        cancellation,
    )
}
