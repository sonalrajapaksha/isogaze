use std::{
    fs::{self, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    adapter::AdapterFormat,
    formats::{Format, INPUT_LIMIT},
    graph::CancellationToken,
    project::{ManifestExtensions, PreviewProject, ProjectError, Sha256, SourceKind},
    vtk_multiblock::{BlockEntry, MultiblockCatalog},
};

pub const IMPORTED_PROJECT_VERSION: u32 = 2;
pub const SOURCE_SELECTION: &str = "source_selection";

const MAX_CASE_ENTRIES: usize = 32_768;
const MAX_CASE_BYTES: u64 = 4 * 1024 * 1024 * 1024;
const MAX_CASE_DEPTH: usize = 32;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reader", rename_all = "snake_case", deny_unknown_fields)]
pub enum SourceSelection {
    Native {
        format: String,
    },
    Adapter {
        format: String,
        block: Option<AdapterBlock>,
        time: Option<f64>,
        decoded_sha256: Option<String>,
    },
    Multiblock {
        indices: Vec<usize>,
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leaf_file: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdapterBlock {
    pub name: String,
    pub index: Option<usize>,
}

impl SourceSelection {
    pub fn native(format: Format) -> Self {
        Self::Native {
            format: format.extension().into(),
        }
    }

    pub fn multiblock(block: BlockEntry) -> Self {
        Self::Multiblock {
            indices: block.indices,
            name: block.name,
            leaf_file: Some(block.file),
        }
    }

    pub(crate) fn resolve_multiblock(&self, catalog: &MultiblockCatalog) -> io::Result<BlockEntry> {
        let Self::Multiblock {
            indices,
            name,
            leaf_file,
        } = self
        else {
            return Err(io::Error::other("a multiblock selection is required"));
        };
        let matches = |block: &BlockEntry| {
            block.name == *name && leaf_file.as_ref().is_none_or(|file| block.file == *file)
        };
        if let Some(block) = catalog.lookup_block(indices).filter(matches) {
            return Ok(block);
        }
        if leaf_file.is_some() {
            let mut matching = catalog.blocks().filter(matches);
            if let Some(block) = matching.next()
                && matching.next().is_none()
            {
                return Ok(block);
            }
        }
        Err(io::Error::other(
            "the recorded multiblock leaf is missing or ambiguous. Open the multiblock file and choose a block",
        ))
    }

    pub fn from_project(project: &PreviewProject) -> Result<Option<Self>, ProjectError> {
        let raw = project.extensions.get(SOURCE_SELECTION);
        if project.source_kind != SourceKind::Imported {
            return Ok(None);
        }
        let raw = raw.ok_or(ProjectError::MissingField(SOURCE_SELECTION))?;
        serde_json::from_str(&raw)
            .map(Some)
            .map_err(|error| invalid(error.to_string()))
    }

    pub(crate) fn set(&self, extensions: &mut ManifestExtensions) -> Result<(), ProjectError> {
        let json = serde_json::to_string(self).map_err(|error| invalid(error.to_string()))?;
        extensions.insert(SOURCE_SELECTION, &json)
    }

    pub(crate) fn validate(&self, path: &Path) -> Result<(), ProjectError> {
        let detected = Format::detect(path);
        match self {
            Self::Native { format }
                if detected.is_some_and(|value| {
                    value.extension() == format
                        && !matches!(value, Format::Json | Format::Vtm | Format::Pvd)
                        && AdapterFormat::detect_from_path(path).is_none()
                }) =>
            {
                Ok(())
            }
            Self::Adapter {
                format,
                block,
                time,
                decoded_sha256,
            } if AdapterFormat::parse(format).is_some_and(|adapter| {
                matches!(
                    adapter,
                    AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed
                ) && detected == Some(Format::OpenFoam)
                    || AdapterFormat::detect_from_path(path) == Some(adapter)
            }) && time.is_none_or(f64::is_finite)
                && decoded_sha256.as_ref().is_none_or(|sha| {
                    sha.len() == 64
                        && sha
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                })
                && block.as_ref().is_none_or(|block| good_name(&block.name)) =>
            {
                Ok(())
            }
            Self::Multiblock {
                indices,
                name,
                leaf_file,
            } if detected == Some(Format::Vtm)
                && (1..=64).contains(&indices.len())
                && name
                    .as_ref()
                    .is_none_or(|name| name.is_empty() || good_name(name))
                && leaf_file.as_deref().is_none_or(good_name) =>
            {
                Ok(())
            }
            _ => Err(invalid(
                "the saved reader, selection or filename extension does not match",
            )),
        }
    }

    pub fn fingerprint(&self, path: &Path) -> Result<String, ProjectError> {
        self.fingerprint_cancellable(path, &CancellationToken::default())
    }

    pub(crate) fn fingerprint_cancellable(
        &self,
        path: &Path,
        cancellation: &CancellationToken,
    ) -> Result<String, ProjectError> {
        self.validate(path)?;
        let value = self.fingerprint_inner(path, cancellation);
        value.map_err(|source| ProjectError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn is_openfoam(&self) -> bool {
        match self {
            Self::Adapter { format, .. } => {
                matches!(format.as_str(), "openfoam" | "openfoam_decomposed")
            }
            _ => false,
        }
    }

    pub fn dependency_paths(&self, path: &Path) -> io::Result<Vec<PathBuf>> {
        let path = path.canonicalize()?;
        match self {
            _ if self.is_openfoam() => case_inputs(&path),
            Self::Multiblock { .. } => {
                let catalog = MultiblockCatalog::open(&path).map_err(io::Error::other)?;
                let block = self.resolve_multiblock(&catalog)?;
                let parent = path
                    .parent()
                    .ok_or_else(|| io::Error::other("multiblock has no containing directory"))?;
                let leaf = parent.join(block.file).canonicalize()?;
                if !leaf.starts_with(parent) {
                    return Err(io::Error::other(
                        "multiblock leaf escapes the containing directory",
                    ));
                }
                Ok(vec![leaf])
            }
            Self::Native { .. } => {
                crate::formats::parallel_piece_paths(&path).map_err(io::Error::other)
            }
            _ => Ok(Vec::new()),
        }
    }

    fn fingerprint_inner(
        &self,
        path: &Path,
        cancellation: &CancellationToken,
    ) -> io::Result<String> {
        let path = path.canonicalize()?;
        let mut hasher = Sha256::new();
        hasher.update(b"isogaze-import-v2\0");
        let mut remaining = match self {
            Self::Native { format }
                if !matches!(format.as_str(), "vtu" | "vtk" | "frd" | "stl" | "ply") =>
            {
                INPUT_LIMIT as u64
            }
            _ => MAX_CASE_BYTES,
        };
        add_file(&mut hasher, &path, &mut remaining, cancellation)?;
        for file in self.dependency_paths(&path)? {
            if self.is_openfoam() {
                let relative = file
                    .strip_prefix(
                        path.parent()
                            .ok_or_else(|| io::Error::other("OpenFOAM needs a case directory"))?,
                    )
                    .map_err(io::Error::other)?;
                let name = relative
                    .to_str()
                    .ok_or_else(|| io::Error::other("case filenames must be UTF-8"))?;
                hasher.update(name.replace(std::path::MAIN_SEPARATOR, "/").as_bytes());
                hasher.update(b"\0");
            }
            add_file(&mut hasher, &file, &mut remaining, cancellation)?;
        }
        Ok(hasher.finalize_hex())
    }
}

fn invalid(reason: impl Into<String>) -> ProjectError {
    ProjectError::InvalidField {
        field: SOURCE_SELECTION,
        reason: reason.into(),
    }
}

fn good_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 4_096 && !name.chars().any(char::is_control)
}

fn case_inputs(path: &Path) -> io::Result<Vec<PathBuf>> {
    let root = path
        .parent()
        .ok_or_else(|| io::Error::other("OpenFOAM needs a case directory"))?;
    let mut files = Vec::new();
    let mut entries = MAX_CASE_ENTRIES;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        count(&mut entries)?;
        if case_directory(&entry.file_name().to_string_lossy()) {
            let kind = entry.file_type()?;
            if kind.is_dir() {
                collect_case_files(entry.path(), 1, &mut entries, &mut files)?;
            } else if kind.is_symlink() {
                return Err(linked_case_input());
            }
        }
    }
    files.sort_unstable();
    Ok(files)
}

fn case_directory(name: &str) -> bool {
    matches!(name, "system" | "constant")
        || name.parse::<f64>().is_ok_and(f64::is_finite)
        || name.strip_prefix("processor").is_some_and(decimal)
        || name.strip_prefix("processors").is_some_and(|name| {
            name.split_once('_').map_or_else(
                || decimal(name),
                |(total, range)| {
                    decimal(total)
                        && range
                            .split_once('-')
                            .is_some_and(|(first, last)| decimal(first) && decimal(last))
                },
            )
        })
}

fn decimal(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit())
}

fn linked_case_input() -> io::Error {
    io::Error::other("saving an OpenFOAM case requires regular case inputs without symbolic links")
}

fn count(remaining: &mut usize) -> io::Result<()> {
    *remaining = remaining
        .checked_sub(1)
        .ok_or_else(|| io::Error::other("OpenFOAM fingerprint exceeds the case entry limit"))?;
    Ok(())
}

fn collect_case_files(
    path: PathBuf,
    depth: usize,
    entries: &mut usize,
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    if depth > MAX_CASE_DEPTH {
        return Err(io::Error::other(
            "OpenFOAM fingerprint exceeds the case directory depth limit",
        ));
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        count(entries)?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect_case_files(entry.path(), depth + 1, entries, files)?;
        } else if kind.is_file() {
            files.push(entry.path());
        } else if kind.is_symlink() {
            return Err(linked_case_input());
        }
    }
    Ok(())
}

fn add_file(
    hasher: &mut Sha256,
    path: &Path,
    remaining: &mut u64,
    cancellation: &CancellationToken,
) -> io::Result<()> {
    let input = crate::sidecar::open_regular(OpenOptions::new().read(true), path)?;
    let metadata = input.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(io::Error::other(
            "fingerprinted inputs must be regular files",
        ));
    }
    let len = metadata.len();
    *remaining = remaining
        .checked_sub(len)
        .ok_or_else(|| io::Error::other("fingerprinted inputs exceed the reader's size limit"))?;
    hasher.update(&len.to_le_bytes());
    let mut file = input.take(len.saturating_add(1));
    let mut buffer = [0; 64 * 1024];
    let mut read = 0;
    loop {
        if cancellation.is_cancelled() {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "source read cancelled",
            ));
        }
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        read += n as u64;
        hasher.update(&buffer[..n]);
    }
    if read != len || metadata.modified()? != fs::metadata(path)?.modified()? {
        return Err(io::Error::other(
            "input changed while its fingerprint was read",
        ));
    }
    Ok(())
}
