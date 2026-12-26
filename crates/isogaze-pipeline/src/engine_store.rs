use crate::{SolveError, Solver};
use isogaze_core::{
    project::{sha256_bytes, sha256_file},
    sidecar::{open_regular, read_regular},
};
use serde::{Deserialize, Deserializer, Serialize, de};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
};
use tempfile::TempDir;

const MAX_RECEIPT_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct EngineDigest(String);

impl EngineDigest {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn new(digest: String) -> Result<Self, SolveError> {
        if digest.len() != 64
            || !digest
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err(SolveError::InvalidCase(
                "engine_sha256 must contain 64 lowercase hex digits".into(),
            ));
        }
        Ok(Self(digest))
    }
}

impl<'de> Deserialize<'de> for EngineDigest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(String::deserialize(deserializer)?).map_err(de::Error::custom)
    }
}

#[derive(Deserialize)]
struct Receipt {
    format: u32,
    solver: String,
    version: String,
    platform: String,
    files: BTreeMap<String, String>,
    #[serde(default)]
    build_container: Option<String>,
}

pub(crate) struct StoredEngine {
    pub(crate) digest: EngineDigest,
    pub(crate) platform: String,
    pub(crate) solver: Solver,
    pub(crate) containerized: bool,
    entry: PathBuf,
    files: BTreeMap<String, String>,
}

impl StoredEngine {
    pub(crate) fn open(digest: &EngineDigest, solver: Solver) -> Result<Self, SolveError> {
        let installed = Self::metadata(digest, solver)?;
        let mut remaining = installed.files.clone();
        remaining.insert("receipt.json".into(), digest.as_str().into());
        verify_tree(&installed.entry, &installed.entry, &mut remaining)?;
        if let Some(missing) = remaining.keys().next() {
            return Err(changed(&installed.entry.join(missing)));
        }
        Ok(installed)
    }

    pub(crate) fn metadata(digest: &EngineDigest, solver: Solver) -> Result<Self, SolveError> {
        let store = store()?;
        let entries = directory(&store, "entries")?;
        let entry = directory(&entries, digest.as_str())?;
        let file = entry.join("receipt.json");
        let content = read_regular(&file, MAX_RECEIPT_BYTES)?.ok_or_else(|| {
            SolveError::Unavailable(format!("missing engine receipt for {}", digest.as_str()))
        })?;
        if sha256_bytes(&content) != digest.as_str() {
            return Err(changed(&file));
        }
        let receipt: Receipt = serde_json::from_slice(&content)
            .map_err(|error| SolveError::Unsupported(format!("engine receipt: {error}")))?;
        let installed = match receipt.solver.as_str() {
            "calculix" => Solver::Calculix,
            "open_foam" => Solver::OpenFoam,
            "elmer" => Solver::Elmer,
            "code_aster" => Solver::CodeAster,
            _ => {
                return Err(SolveError::Unsupported(
                    "unknown engine family in the receipt".into(),
                ));
            }
        };
        let containerized = matches!(installed, Solver::Elmer | Solver::CodeAster)
            || (installed == Solver::OpenFoam && receipt.build_container.is_some());
        let platform = if containerized {
            if receipt.build_container.as_deref() != Some(installed.image()) {
                return Err(SolveError::Unsupported(
                    "the stored engine needs the pinned runtime image".into(),
                ));
            }
            if installed == Solver::CodeAster {
                "linux-x86_64".to_owned()
            } else {
                format!("linux-{}", env::consts::ARCH)
            }
        } else {
            format!("{}-{}", env::consts::OS, env::consts::ARCH)
        };
        if receipt.format != 1
            || (installed != solver
                && installed != Solver::Elmer
                && !(installed == Solver::CodeAster && solver == Solver::Calculix))
            || receipt.version != installed.version()
            || receipt.platform != platform
        {
            return Err(SolveError::Unsupported(format!(
                "engine receipt does not match the requested solver and platform {platform}",
            )));
        }
        Ok(Self {
            digest: digest.clone(),
            platform: receipt.platform,
            solver: installed,
            entry,
            files: receipt.files,
            containerized,
        })
    }

    pub(crate) fn snapshot(&self, staging: &crate::docker::Staging) -> Result<TempDir, SolveError> {
        let runtime = tempfile::Builder::new()
            .prefix("isogaze-engine-")
            .tempdir_in(staging.runtime_root())?;
        for (name, expected) in &self.files {
            let path = Path::new(name);
            if !matches!(
                path.components().next(),
                Some(Component::Normal(segment))
                    if matches!(segment.to_str(), Some("bin" | "lib" | "share" | "etc"))
            ) {
                continue;
            }
            let from = self.entry.join(path);
            let to = runtime.path().join(path);
            fs::create_dir_all(to.parent().expect("snapshot files have a parent"))?;
            let mut original = open_regular(OpenOptions::new().read(true), &from)?;
            let mut copy = OpenOptions::new().create_new(true).write(true).open(&to)?;
            io::copy(&mut original, &mut copy)?;
            if sha256_file(&to)? != *expected {
                return Err(changed(&from));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if name.starts_with("bin/") {
                    0o500
                } else {
                    0o400
                };
                copy.set_permissions(fs::Permissions::from_mode(mode))?;
            }
        }
        Ok(runtime)
    }
}

pub(crate) fn store() -> Result<PathBuf, SolveError> {
    let root = match env::var_os("ISOGAZE_ENGINE_STORE") {
        Some(value) => PathBuf::from(value),
        None => {
            let data = match env::consts::OS {
                "macos" => env::home_dir().map(|home| home.join("Library/Application Support")),
                "windows" => env::var_os("LOCALAPPDATA").map(PathBuf::from),
                _ => env::var_os("XDG_DATA_HOME")
                    .map(PathBuf::from)
                    .or_else(|| env::home_dir().map(|home| home.join(".local/share"))),
            }
            .ok_or_else(|| {
                SolveError::Unavailable("local engine data directory is unknown".into())
            })?;
            data.join("isogaze/engines")
        }
    };
    if !root.is_absolute() {
        return Err(SolveError::Unsupported(
            "ISOGAZE_ENGINE_STORE must be an absolute path".into(),
        ));
    }
    root.canonicalize().map_err(|error| {
        SolveError::Unavailable(format!("engine store {}: {error}", root.display()))
    })
}

pub(crate) fn directory(parent: &Path, name: &str) -> Result<PathBuf, SolveError> {
    let path = parent.join(name);
    if !fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(SolveError::Unavailable(format!(
            "expected a local engine directory at {}",
            path.display()
        )));
    }
    Ok(path)
}

fn verify_tree(
    root: &Path,
    directory: &Path,
    remaining: &mut BTreeMap<String, String>,
) -> Result<(), SolveError> {
    for item in fs::read_dir(directory)? {
        let item = item?;
        let path = item.path();
        let kind = item.file_type()?;
        if kind.is_dir() {
            verify_tree(root, &path, remaining)?;
        } else if kind.is_file() {
            let name = path.strip_prefix(root).expect("entry is under its root");
            let name = name
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let Some(expected) = remaining.remove(&name) else {
                return Err(changed(&path));
            };
            if sha256_file(&path)? != expected {
                return Err(changed(&path));
            }
        } else {
            return Err(changed(&path));
        }
    }
    Ok(())
}

fn changed(path: &Path) -> SolveError {
    SolveError::Unsupported(format!("engine file changed: {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_engine_snapshot_is_removed_with_its_solve() {
        let run = tempfile::tempdir().unwrap();
        let engine = StoredEngine {
            digest: EngineDigest::new("a".repeat(64)).unwrap(),
            platform: "linux-aarch64".into(),
            solver: Solver::Elmer,
            containerized: true,
            entry: run.path().to_owned(),
            files: BTreeMap::new(),
        };
        let solve = crate::docker::Staging::new(run.path(), "isogaze-solve-").unwrap();
        let snapshot = engine.snapshot(&solve).unwrap().keep();
        assert!(snapshot.starts_with(run.path().canonicalize().unwrap().join(solve.name())));
        drop(solve);
        assert!(!snapshot.exists());
        assert_eq!(fs::read_dir(run.path()).unwrap().count(), 0);
    }
}
