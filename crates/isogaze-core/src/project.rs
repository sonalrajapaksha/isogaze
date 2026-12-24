//! Minimal Phase 03 durable project manifest (`schema_version = 1`), safe-open validation,
//! atomic save, portable relative source paths, and FIPS 180-4 SHA-256 fingerprinting.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use thiserror::Error;

use crate::Association;
use crate::project_source::{IMPORTED_PROJECT_VERSION, SourceSelection};
use crate::sidecar::{was_replaced, write_atomic};
use crate::vtk_series::{SeriesError, catalog_vtu_series};

/// Current Phase 03 minimal project manifest schema version.
pub const PROJECT_SCHEMA_VERSION: u32 = 1;

/// Execution / display quality label preserved explicitly in project state and exports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityMode {
    Exact,
    Preview,
}

impl QualityMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Preview => "preview",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "exact" => Some(Self::Exact),
            "preview" => Some(Self::Preview),
            _ => None,
        }
    }
}

/// Supported Phase 03 VTK source kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Vtu,
    Pvd,
    Imported,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vtu => "vtu",
            Self::Pvd => "pvd",
            Self::Imported => "imported",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "vtu" => Some(Self::Vtu),
            "pvd" => Some(Self::Pvd),
            "imported" => Some(Self::Imported),
            _ => None,
        }
    }

    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        if ext.eq_ignore_ascii_case("vtu") {
            Some(Self::Vtu)
        } else if ext.eq_ignore_ascii_case("pvd") {
            Some(Self::Pvd)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SliceSpec {
    pub field: String,
    pub normal: [f64; 3],
    pub offset: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContourSpec {
    pub field: String,
    pub isovalue: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ThresholdSpec {
    pub field: String,
    pub minimum: f64,
    pub maximum: f64,
}

/// Versioned Phase 03 minimal project manifest shared by desktop save/reopen and headless CLI.
#[derive(Debug, Clone, PartialEq)]
pub struct PreviewProject {
    pub schema_version: u32,
    pub name: String,
    pub source_path: String,
    pub source_kind: SourceKind,
    pub source_sha256: String,
    pub selected_frame_index: usize,
    pub selected_time: Option<f64>,
    pub display_field: String,
    pub display_association: Association,
    pub quality: QualityMode,
    pub slice: SliceSpec,
    pub contour: ContourSpec,
    pub threshold: ThresholdSpec,
    pub probe_point: [f64; 3],
    pub history_field: String,
    pub extensions: ManifestExtensions,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ManifestExtensions {
    fields: BTreeMap<String, JsonValue>,
    changed: BTreeSet<String>,
    loaded_from: Option<PathBuf>,
}

pub const VERIFICATION_REPORT_EXTENSION: &str = "verification_report";
pub const SOLVE_VERIFICATION_EXTENSION: &str = "latest_solve_verification";
pub const PRODUCT_MODEL_EXTENSION: &str = "product_model";
pub const PRODUCT_PROJECT_VERSION: u32 = 3;
const PROGRAM_EXTENSIONS: [&str; 3] = [
    VERIFICATION_REPORT_EXTENSION,
    SOLVE_VERIFICATION_EXTENSION,
    PRODUCT_MODEL_EXTENSION,
];

impl ManifestExtensions {
    pub fn get(&self, key: &str) -> Option<String> {
        let value = self.fields.get(key)?;
        let mut json = String::new();
        value.write_json(&mut json, 0);
        Some(json)
    }

    pub fn insert(&mut self, key: &str, json: &str) -> Result<(), ProjectError> {
        self.fields.insert(key.to_owned(), parse_json(json)?);
        self.changed.insert(key.to_owned());
        Ok(())
    }
}

/// Result of safe-opening a project manifest, including resolved source path and fingerprint status.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedProject {
    pub project_path: PathBuf,
    pub resolved_source_path: PathBuf,
    pub observed_source_sha256: String,
    pub source_fingerprint_matches: bool,
    pub project: PreviewProject,
}

/// Typed errors returned while validating, saving, or safe-opening a [`PreviewProject`].
#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("failed to read or write project path {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{0}")]
    ReplacedNotSynced(std::io::Error),
    #[error("malformed project JSON at byte {offset}: {reason}")]
    JsonSyntax { offset: usize, reason: String },
    #[error("unsupported project schema version {actual}; expected {expected}")]
    UnsupportedSchemaVersion { actual: u32, expected: u32 },
    #[error("missing required project field '{0}'")]
    MissingField(&'static str),
    #[error("invalid project field '{field}': {reason}")]
    InvalidField { field: &'static str, reason: String },
    #[error("unsafe source path '{value}': {reason}")]
    UnsafeSourcePath { value: String, reason: &'static str },
    #[error("source file referenced by project does not exist: {path}")]
    MissingSourceFile { path: PathBuf },
    #[error("source fingerprint changed for {path}: expected {expected}, observed {observed}")]
    SourceFingerprintMismatch {
        path: PathBuf,
        expected: String,
        observed: String,
    },
    #[error("failed to fingerprint PVD series: {0}")]
    Series(#[from] SeriesError),
}

impl PreviewProject {
    pub fn fingerprint_at(&self, path: &Path) -> Result<String, ProjectError> {
        match SourceSelection::from_project(self)? {
            Some(selection) => selection.fingerprint(path),
            None => source_fingerprint(path),
        }
    }

    /// Validates all schema invariants, finite parameters, and portable path constraints without
    /// touching the filesystem or launching any operators.
    pub fn validate(&self) -> Result<(), ProjectError> {
        if !matches!(
            self.schema_version,
            PROJECT_SCHEMA_VERSION | IMPORTED_PROJECT_VERSION | PRODUCT_PROJECT_VERSION
        ) {
            return Err(ProjectError::UnsupportedSchemaVersion {
                actual: self.schema_version,
                expected: PROJECT_SCHEMA_VERSION,
            });
        }
        if self.name.trim().is_empty() {
            return Err(ProjectError::InvalidField {
                field: "name",
                reason: "project name must not be empty".to_string(),
            });
        }
        validate_source_path(&self.source_path, self.source_kind)?;
        if self.schema_version != PRODUCT_PROJECT_VERSION
            && (self.schema_version == IMPORTED_PROJECT_VERSION)
                != (self.source_kind == SourceKind::Imported)
        {
            return Err(ProjectError::InvalidField {
                field: "source_kind",
                reason:
                    "imported sources require project schema 2, and VTU and PVD require schema 1"
                        .into(),
            });
        }
        if let Some(selection) = SourceSelection::from_project(self)? {
            selection.validate(Path::new(&self.source_path))?;
        }
        if !is_valid_sha256_hex(&self.source_sha256) {
            return Err(ProjectError::InvalidField {
                field: "source_sha256",
                reason: "must be a 64-character lowercase hexadecimal SHA-256 digest".to_string(),
            });
        }
        if let Some(time) = self.selected_time
            && !time.is_finite()
        {
            return Err(ProjectError::InvalidField {
                field: "selected_time",
                reason: "physical time must be finite".to_string(),
            });
        }
        if self.display_field.trim().is_empty() {
            return Err(ProjectError::InvalidField {
                field: "display_field",
                reason: "field name must not be empty".to_string(),
            });
        }
        if self.slice.normal.iter().any(|v| !v.is_finite())
            || self.slice.normal.iter().all(|v| *v == 0.0)
        {
            return Err(ProjectError::InvalidField {
                field: "slice.normal",
                reason: "plane normal must be finite and non-zero".to_string(),
            });
        }
        if !self.slice.offset.is_finite() {
            return Err(ProjectError::InvalidField {
                field: "slice.offset",
                reason: "plane offset must be finite".to_string(),
            });
        }
        if self.contour.field.trim().is_empty() || !self.contour.isovalue.is_finite() {
            return Err(ProjectError::InvalidField {
                field: "contour",
                reason: "contour field must be non-empty and isovalue must be finite".to_string(),
            });
        }
        if self.threshold.field.trim().is_empty()
            || !self.threshold.minimum.is_finite()
            || !self.threshold.maximum.is_finite()
            || self.threshold.minimum > self.threshold.maximum
        {
            return Err(ProjectError::InvalidField {
                field: "threshold",
                reason: "threshold field must be non-empty with finite minimum <= maximum"
                    .to_string(),
            });
        }
        if self.probe_point.iter().any(|v| !v.is_finite()) {
            return Err(ProjectError::InvalidField {
                field: "probe_point",
                reason: "probe coordinates must be finite".to_string(),
            });
        }
        if self.history_field.trim().is_empty() {
            return Err(ProjectError::InvalidField {
                field: "history_field",
                reason: "history field name must not be empty".to_string(),
            });
        }
        Ok(())
    }

    /// Serializes this validated project to deterministic formatted JSON.
    pub fn to_json(&self) -> Result<String, ProjectError> {
        let owned = self.to_core_json()?;
        if self.extensions.fields.is_empty() {
            return Ok(owned);
        }
        merge_manifest(JsonValue::Object(self.extensions.fields.clone()), &owned)
    }

    pub fn to_core_json(&self) -> Result<String, ProjectError> {
        self.validate()?;
        let assoc = match self.display_association {
            Association::Point => "point",
            Association::Cell => "cell",
        };
        let selected_time = self
            .selected_time
            .map_or_else(|| "null".to_string(), format_json_f64);
        Ok(format!(
            concat!(
                "{{\n",
                "  \"schema_version\": {},\n",
                "  \"name\": \"{}\",\n",
                "  \"source_path\": \"{}\",\n",
                "  \"source_kind\": \"{}\",\n",
                "  \"source_sha256\": \"{}\",\n",
                "  \"selected_frame_index\": {},\n",
                "  \"selected_time\": {},\n",
                "  \"display_field\": \"{}\",\n",
                "  \"display_association\": \"{}\",\n",
                "  \"quality\": \"{}\",\n",
                "  \"slice\": {{\n",
                "    \"field\": \"{}\",\n",
                "    \"normal\": [{}, {}, {}],\n",
                "    \"offset\": {}\n",
                "  }},\n",
                "  \"contour\": {{\n",
                "    \"field\": \"{}\",\n",
                "    \"isovalue\": {}\n",
                "  }},\n",
                "  \"threshold\": {{\n",
                "    \"field\": \"{}\",\n",
                "    \"minimum\": {},\n",
                "    \"maximum\": {}\n",
                "  }},\n",
                "  \"probe_point\": [{}, {}, {}],\n",
                "  \"history_field\": \"{}\"\n",
                "}}\n"
            ),
            self.schema_version,
            json_escape(&self.name),
            json_escape(&self.source_path),
            self.source_kind.as_str(),
            self.source_sha256,
            self.selected_frame_index,
            selected_time,
            json_escape(&self.display_field),
            assoc,
            self.quality.as_str(),
            json_escape(&self.slice.field),
            format_json_f64(self.slice.normal[0]),
            format_json_f64(self.slice.normal[1]),
            format_json_f64(self.slice.normal[2]),
            format_json_f64(self.slice.offset),
            json_escape(&self.contour.field),
            format_json_f64(self.contour.isovalue),
            json_escape(&self.threshold.field),
            format_json_f64(self.threshold.minimum),
            format_json_f64(self.threshold.maximum),
            format_json_f64(self.probe_point[0]),
            format_json_f64(self.probe_point[1]),
            format_json_f64(self.probe_point[2]),
            json_escape(&self.history_field),
        ))
    }

    /// Parses and validates a project manifest from JSON text without touching disk or running ops.
    pub fn from_json(raw: &str) -> Result<Self, ProjectError> {
        let value = parse_json(raw)?;
        let root = value.as_object().ok_or(ProjectError::InvalidField {
            field: "root",
            reason: "project manifest must be a JSON object".to_string(),
        })?;

        let schema_version = require_u32(root, "schema_version")?;
        if !matches!(
            schema_version,
            PROJECT_SCHEMA_VERSION | IMPORTED_PROJECT_VERSION | PRODUCT_PROJECT_VERSION
        ) {
            return Err(ProjectError::UnsupportedSchemaVersion {
                actual: schema_version,
                expected: PROJECT_SCHEMA_VERSION,
            });
        }
        if schema_version == PRODUCT_PROJECT_VERSION && !root.contains_key(PRODUCT_MODEL_EXTENSION)
        {
            return Err(ProjectError::MissingField(PRODUCT_MODEL_EXTENSION));
        }
        let name = require_string(root, "name")?;
        let source_path = require_string(root, "source_path")?;
        let source_kind_str = require_string(root, "source_kind")?;
        let source_kind =
            SourceKind::parse(&source_kind_str).ok_or_else(|| ProjectError::InvalidField {
                field: "source_kind",
                reason: format!("unsupported source_kind '{source_kind_str}'"),
            })?;
        let source_sha256 = require_string(root, "source_sha256")?;
        let selected_frame_index = require_usize(root, "selected_frame_index")?;
        let selected_time = optional_f64(root, "selected_time")?;
        let display_field = require_string(root, "display_field")?;
        let display_assoc_str = require_string(root, "display_association")?;
        let display_association = match display_assoc_str.as_str() {
            "point" => Association::Point,
            "cell" => Association::Cell,
            _ => {
                return Err(ProjectError::InvalidField {
                    field: "display_association",
                    reason: format!("expected 'point' or 'cell', got '{display_assoc_str}'"),
                });
            }
        };
        let quality_str = require_string(root, "quality")?;
        let quality =
            QualityMode::parse(&quality_str).ok_or_else(|| ProjectError::InvalidField {
                field: "quality",
                reason: format!("expected 'exact' or 'preview', got '{quality_str}'"),
            })?;

        let slice_obj = require_object(root, "slice")?;
        let slice = SliceSpec {
            field: if slice_obj.contains_key("field") {
                require_string(slice_obj, "field")?
            } else {
                String::new()
            },
            normal: require_vec3(slice_obj, "normal")?,
            offset: require_f64(slice_obj, "offset")?,
        };
        let contour_obj = require_object(root, "contour")?;
        let contour = ContourSpec {
            field: require_string(contour_obj, "field")?,
            isovalue: require_f64(contour_obj, "isovalue")?,
        };
        let threshold_obj = require_object(root, "threshold")?;
        let threshold = ThresholdSpec {
            field: require_string(threshold_obj, "field")?,
            minimum: require_f64(threshold_obj, "minimum")?,
            maximum: require_f64(threshold_obj, "maximum")?,
        };
        let probe_point = require_vec3(root, "probe_point")?;
        let history_field = require_string(root, "history_field")?;

        let mut project = Self {
            schema_version,
            name,
            source_path,
            source_kind,
            source_sha256,
            selected_frame_index,
            selected_time,
            display_field,
            display_association,
            quality,
            slice,
            contour,
            threshold,
            probe_point,
            history_field,
            extensions: ManifestExtensions::default(),
        };
        if project.source_kind == SourceKind::Imported
            && let Some(selection) = root.get(crate::project_source::SOURCE_SELECTION)
        {
            let mut json = String::new();
            selection.write_json(&mut json, 0);
            project
                .extensions
                .insert(crate::project_source::SOURCE_SELECTION, &json)?;
        }
        let owned = parse_json(&project.to_core_json()?)?;
        let mut extensions = root.clone();
        retain_extensions(
            &mut extensions,
            owned.as_object().expect("core manifest is an object"),
        );
        project.extensions.fields = extensions;
        Ok(project)
    }

    /// Writes the validated project manifest atomically (sibling temp file -> sync -> rename),
    /// leaving any prior project file intact if serialization or I/O fails.
    pub fn save_atomic(&self, path: impl AsRef<Path>) -> Result<(), ProjectError> {
        let dest = path.as_ref();
        let extensions = self.extensions_to_save(dest)?;
        let owned = if extensions.contains_key(PRODUCT_MODEL_EXTENSION) {
            Self {
                schema_version: PRODUCT_PROJECT_VERSION,
                ..self.clone()
            }
            .to_core_json()?
        } else {
            self.to_core_json()?
        };
        let json = merge_manifest(JsonValue::Object(extensions), &owned)?;
        write_atomic(dest, json.as_bytes()).map_err(|source| {
            if was_replaced(&source) {
                ProjectError::ReplacedNotSynced(source)
            } else {
                ProjectError::Io {
                    path: dest.to_path_buf(),
                    source,
                }
            }
        })
    }

    fn extensions_to_save(&self, dest: &Path) -> Result<BTreeMap<String, JsonValue>, ProjectError> {
        let memory = &self.extensions;
        let mut disk = match fs::read(dest) {
            Ok(existing) => match std::str::from_utf8(&existing).map(parse_json) {
                Ok(Ok(JsonValue::Object(fields))) => fields,
                _ => BTreeMap::new(),
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(source) => {
                return Err(ProjectError::Io {
                    path: dest.to_path_buf(),
                    source,
                });
            }
        };
        let same_manifest =
            memory.loaded_from.is_some() && memory.loaded_from == manifest_location(dest);
        let same_project = same_manifest
            || disk.get("source_path") == Some(&JsonValue::String(self.source_path.clone()));
        let reports = PROGRAM_EXTENSIONS.map(|key| {
            let on_disk = disk.remove(key);
            let report = if memory.changed.contains(key) || !same_project {
                memory.fields.get(key).cloned()
            } else if same_manifest && key != PRODUCT_MODEL_EXTENSION {
                on_disk
            } else {
                on_disk.or_else(|| memory.fields.get(key).cloned())
            };
            (key, report)
        });
        let mut extensions = if same_manifest {
            disk.remove("agent_scope");
            disk.remove(crate::filters::FILTERS_EXTENSION);
            disk
        } else {
            BTreeMap::new()
        };
        merge_fields(&mut extensions, memory.fields.clone());
        for (key, report) in reports {
            match report {
                Some(report) => extensions.insert(key.to_owned(), report),
                None => extensions.remove(key),
            };
        }
        Ok(extensions)
    }

    /// Safe-opens a project manifest from disk: validates JSON schema and invariants first,
    /// resolves the portable source reference relative to the project directory, and checks the
    /// live SHA-256 fingerprint of the referenced source without executing any operators.
    pub fn load_safe(path: impl AsRef<Path>) -> Result<LoadedProject, ProjectError> {
        let project_path = path.as_ref().to_path_buf();
        let raw = fs::read_to_string(&project_path).map_err(|source| ProjectError::Io {
            path: project_path.clone(),
            source,
        })?;
        let mut project = Self::from_json(&raw)?;
        project.extensions.loaded_from = manifest_location(&project_path);

        let project_dir = project_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let resolved_source_path = project_dir.join(&project.source_path);
        match fs::metadata(&resolved_source_path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(ProjectError::UnsafeSourcePath {
                    value: project.source_path.clone(),
                    reason: "resolved source path does not refer to a regular file",
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(ProjectError::MissingSourceFile {
                    path: resolved_source_path,
                });
            }
            Err(source) => {
                return Err(ProjectError::Io {
                    path: resolved_source_path,
                    source,
                });
            }
        }

        let observed_source_sha256 = project.fingerprint_at(&resolved_source_path)?;
        let source_fingerprint_matches = observed_source_sha256 == project.source_sha256;

        Ok(LoadedProject {
            project_path,
            resolved_source_path,
            observed_source_sha256,
            source_fingerprint_matches,
            project,
        })
    }
}

impl LoadedProject {
    pub fn with_opened_source(mut self, sha256: &str) -> Self {
        self.observed_source_sha256 = sha256.to_owned();
        self.source_fingerprint_matches = sha256 == self.project.source_sha256;
        self
    }

    /// Enforces that the resolved source still matches the SHA-256 recorded in the project.
    pub fn verify_source_fingerprint(&self) -> Result<(), ProjectError> {
        if self.source_fingerprint_matches {
            Ok(())
        } else {
            Err(ProjectError::SourceFingerprintMismatch {
                path: self.resolved_source_path.clone(),
                expected: self.project.source_sha256.clone(),
                observed: self.observed_source_sha256.clone(),
            })
        }
    }
}

/// Computes a portable POSIX relative path from `project_path`'s parent directory to `source_path`.
pub fn portable_relative_source_path(
    project_path: impl AsRef<Path>,
    source_path: impl AsRef<Path>,
) -> Result<String, ProjectError> {
    let project_path = project_path.as_ref();
    let source_path = source_path.as_ref();
    let project_dir = project_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let abs_project_dir = if project_dir.exists() {
        fs::canonicalize(project_dir).map_err(|source| ProjectError::Io {
            path: project_dir.to_path_buf(),
            source,
        })?
    } else {
        let cwd = std::env::current_dir().map_err(|source| ProjectError::Io {
            path: project_dir.to_path_buf(),
            source,
        })?;
        normalize_lexical(&cwd.join(project_dir))
    };
    let abs_source = fs::canonicalize(source_path).map_err(|source| ProjectError::Io {
        path: source_path.to_path_buf(),
        source,
    })?;

    let base_parts: Vec<_> = abs_project_dir.components().collect();
    let target_parts: Vec<_> = abs_source.components().collect();
    let common = base_parts
        .iter()
        .zip(target_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();

    if cfg!(windows) && common == 0 {
        return Err(ProjectError::UnsafeSourcePath {
            value: source_path.display().to_string(),
            reason: "save the project on the same drive or network share as its source",
        });
    }

    let mut segments = Vec::new();
    for _ in common..base_parts.len() {
        segments.push("..".to_string());
    }
    for part in &target_parts[common..] {
        if let Component::Normal(s) = part {
            segments.push(s.to_string_lossy().into_owned());
        }
    }
    if segments.is_empty() {
        return Err(ProjectError::UnsafeSourcePath {
            value: source_path.display().to_string(),
            reason: "cannot derive relative source path",
        });
    }
    Ok(segments.join("/"))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Computes a deterministic SHA-256 fingerprint for a `.vtu` file or a `.pvd` series (including
/// all referenced `.vtu` frame files so any edited frame invalidates the fingerprint).
pub fn source_fingerprint(path: impl AsRef<Path>) -> Result<String, ProjectError> {
    let path = path.as_ref();
    let kind = SourceKind::from_path(path).ok_or_else(|| ProjectError::UnsafeSourcePath {
        value: path.display().to_string(),
        reason: "only .vtu and .pvd sources are supported",
    })?;
    match kind {
        SourceKind::Imported => unreachable!(),
        SourceKind::Vtu => sha256_file(path).map_err(|source| ProjectError::Io {
            path: path.to_path_buf(),
            source,
        }),
        SourceKind::Pvd => {
            let catalog = catalog_vtu_series(path)?;
            let pvd_bytes = fs::read(path).map_err(|source| ProjectError::Io {
                path: path.to_path_buf(),
                source,
            })?;
            let mut hasher = Sha256::new();
            hasher.update(b"isogaze-pvd-v1\0");
            hasher.update(&pvd_bytes);
            for frame in &catalog.frames {
                let frame_digest =
                    sha256_file(&frame.resolved_path).map_err(|source| ProjectError::Io {
                        path: frame.resolved_path.clone(),
                        source,
                    })?;
                hasher.update(b"\0frame\0");
                hasher.update(frame.file.as_bytes());
                hasher.update(b"\0");
                hasher.update(frame_digest.as_bytes());
            }
            Ok(hasher.finalize_hex())
        }
    }
}

fn validate_source_path(raw: &str, expected_kind: SourceKind) -> Result<(), ProjectError> {
    if raw.trim().is_empty() || raw != raw.trim() {
        return Err(ProjectError::UnsafeSourcePath {
            value: raw.to_string(),
            reason: "source path must be non-empty without surrounding whitespace",
        });
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(ProjectError::UnsafeSourcePath {
            value: raw.to_string(),
            reason: "source path contains control characters",
        });
    }
    if raw.contains("://") || raw.contains(':') {
        return Err(ProjectError::UnsafeSourcePath {
            value: raw.to_string(),
            reason: "URI schemes and drive prefixes are disallowed in portable project paths",
        });
    }
    if raw.starts_with('/') || raw.contains('\\') {
        return Err(ProjectError::UnsafeSourcePath {
            value: raw.to_string(),
            reason: "use portable POSIX relative paths without leading '/' or backslashes",
        });
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(ProjectError::UnsafeSourcePath {
            value: raw.to_string(),
            reason: "absolute paths are disallowed in portable project manifests",
        });
    }
    if expected_kind == SourceKind::Imported {
        return Ok(());
    }
    let Some(actual_kind) = SourceKind::from_path(path) else {
        return Err(ProjectError::UnsafeSourcePath {
            value: raw.to_string(),
            reason: "source path must end with .vtu or .pvd",
        });
    };
    if actual_kind != expected_kind {
        return Err(ProjectError::InvalidField {
            field: "source_kind",
            reason: format!(
                "source_kind '{}' does not match source_path extension '{}'",
                expected_kind.as_str(),
                raw
            ),
        });
    }
    Ok(())
}

fn is_valid_sha256_hex(raw: &str) -> bool {
    raw.len() == 64 && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Escapes a string for RFC 8259 JSON string literals.
pub fn json_escape(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => escaped.push_str("\\\""),
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            ch if ch.is_control() => escaped.push_str(&format!("\\u{:04x}", ch as u32)),
            ch => escaped.push(ch),
        }
    }
    escaped
}

fn format_json_f64(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

/// Computes the lowercase hex FIPS 180-4 SHA-256 digest of a byte slice.
pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

/// Computes the lowercase hex FIPS 180-4 SHA-256 digest of a file using streaming reads.
pub fn sha256_file(path: impl AsRef<Path>) -> Result<String, std::io::Error> {
    sha256_reader(File::open(path)?)
}

pub(crate) fn sha256_reader(mut file: impl Read) -> Result<String, std::io::Error> {
    let mut hasher = Sha256::new();
    let mut buf = [0_u8; 8192];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher.finalize_hex())
}

// Pure-stdlib FIPS 180-4 SHA-256 implementation (verified against NIST test vectors and shasum).
pub(crate) struct Sha256 {
    state: [u32; 8],
    block: [u8; 64],
    block_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    pub(crate) fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            block: [0; 64],
            block_len: 0,
            total_bits: 0,
        }
    }

    pub(crate) fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self
            .total_bits
            .wrapping_add((data.len() as u64).wrapping_mul(8));
        if self.block_len > 0 {
            let need = 64 - self.block_len;
            let take = data.len().min(need);
            self.block[self.block_len..self.block_len + take].copy_from_slice(&data[..take]);
            self.block_len += take;
            data = &data[take..];
            if self.block_len == 64 {
                let block = self.block;
                self.compress(&block);
                self.block_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut block = [0_u8; 64];
            block.copy_from_slice(&data[..64]);
            self.compress(&block);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.block[..data.len()].copy_from_slice(data);
            self.block_len = data.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0_u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for (&k_i, &w_i) in Self::K.iter().zip(w.iter()) {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(k_i)
                .wrapping_add(w_i);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let delta = [a, b, c, d, e, f, g, h];
        for (slot, val) in self.state.iter_mut().zip(delta) {
            *slot = slot.wrapping_add(val);
        }
    }

    pub(crate) fn finalize_hex(mut self) -> String {
        let total_bits = self.total_bits;
        self.block[self.block_len] = 0x80;
        self.block_len += 1;
        if self.block_len > 56 {
            self.block[self.block_len..64].fill(0);
            let block = self.block;
            self.compress(&block);
            self.block_len = 0;
        }
        self.block[self.block_len..56].fill(0);
        self.block[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.block;
        self.compress(&block);

        let mut hex = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(hex, "{word:08x}");
        }
        hex
    }
}

// Strict, minimal RFC 8259 JSON parser (stdlib only, no dependencies).
#[derive(Debug, Clone, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    fn as_object(&self) -> Option<&BTreeMap<String, JsonValue>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    fn as_finite_number(&self) -> Option<f64> {
        match self {
            Self::Number(raw) => raw.parse::<f64>().ok().filter(|number| number.is_finite()),
            _ => None,
        }
    }

    fn write_json(&self, out: &mut String, depth: usize) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Self::Number(raw) => out.push_str(raw),
            Self::String(value) => {
                out.push('"');
                out.push_str(&json_escape(value));
                out.push('"');
            }
            Self::Array(values) => {
                out.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        out.push_str(", ");
                    }
                    value.write_json(out, depth);
                }
                out.push(']');
            }
            Self::Object(fields) => {
                out.push('{');
                for (index, (key, value)) in fields.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push('\n');
                    out.extend(std::iter::repeat_n(' ', (depth + 1) * 2));
                    out.push('"');
                    out.push_str(&json_escape(key));
                    out.push_str("\": ");
                    value.write_json(out, depth + 1);
                }
                if !fields.is_empty() {
                    out.push('\n');
                    out.extend(std::iter::repeat_n(' ', depth * 2));
                }
                out.push('}');
            }
        }
    }
}

fn retain_extensions(
    fields: &mut BTreeMap<String, JsonValue>,
    owned: &BTreeMap<String, JsonValue>,
) {
    fields.retain(|key, value| match (value, owned.get(key)) {
        (_, None) => true,
        (JsonValue::Object(fields), Some(JsonValue::Object(owned))) => {
            retain_extensions(fields, owned);
            !fields.is_empty()
        }
        _ => false,
    });
}

fn manifest_location(path: &Path) -> Option<PathBuf> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    Some(parent.canonicalize().ok()?.join(path.file_name()?))
}

fn merge_manifest(mut existing: JsonValue, owned: &str) -> Result<String, ProjectError> {
    let JsonValue::Object(fields) = &mut existing else {
        return Err(ProjectError::InvalidField {
            field: "root",
            reason: "project manifest must be a JSON object".into(),
        });
    };
    let JsonValue::Object(owned_fields) = parse_json(owned)? else {
        unreachable!("core manifest is an object");
    };
    retain_extensions(fields, &owned_fields);
    if fields.is_empty() {
        return Ok(owned.to_owned());
    }
    merge_fields(fields, owned_fields);
    let mut out = String::new();
    existing.write_json(&mut out, 0);
    out.push('\n');
    Ok(out)
}

fn merge_fields(fields: &mut BTreeMap<String, JsonValue>, owned: BTreeMap<String, JsonValue>) {
    for (key, value) in owned {
        match (fields.get_mut(&key), value) {
            (Some(JsonValue::Object(fields)), JsonValue::Object(owned)) => {
                merge_fields(fields, owned)
            }
            (_, value) => {
                fields.insert(key, value);
            }
        }
    }
}

fn parse_json(raw: &str) -> Result<JsonValue, ProjectError> {
    let mut parser = JsonParser {
        bytes: raw.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(ProjectError::JsonSyntax {
            offset: parser.pos,
            reason: "unexpected trailing tokens".to_string(),
        });
    }
    Ok(value)
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\n' | b'\r' | b'\t')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, ProjectError> {
        if depth > 32 {
            return Err(ProjectError::JsonSyntax {
                offset: self.pos,
                reason: "JSON nesting depth exceeded".to_string(),
            });
        }
        self.skip_ws();
        let Some(ch) = self.peek() else {
            return Err(ProjectError::JsonSyntax {
                offset: self.pos,
                reason: "unexpected end of input".to_string(),
            });
        };
        match ch {
            b'{' => self.parse_object(depth + 1),
            b'[' => self.parse_array(depth + 1),
            b'"' => self.parse_string().map(JsonValue::String),
            b't' => self.expect_literal(b"true", JsonValue::Bool(true)),
            b'f' => self.expect_literal(b"false", JsonValue::Bool(false)),
            b'n' => self.expect_literal(b"null", JsonValue::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => Err(ProjectError::JsonSyntax {
                offset: self.pos,
                reason: format!("unexpected byte 0x{other:02x}"),
            }),
        }
    }

    fn expect_literal(&mut self, lit: &[u8], value: JsonValue) -> Result<JsonValue, ProjectError> {
        if self.bytes.get(self.pos..self.pos + lit.len()) == Some(lit) {
            self.pos += lit.len();
            Ok(value)
        } else {
            Err(ProjectError::JsonSyntax {
                offset: self.pos,
                reason: format!("expected literal '{}'", String::from_utf8_lossy(lit)),
            })
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, ProjectError> {
        self.pos += 1; // '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(map));
        }
        loop {
            self.skip_ws();
            let key_offset = self.pos;
            if self.peek() != Some(b'"') {
                return Err(ProjectError::JsonSyntax {
                    offset: self.pos,
                    reason: "expected object key string".to_string(),
                });
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(ProjectError::JsonSyntax {
                    offset: self.pos,
                    reason: "expected ':' after object key".to_string(),
                });
            }
            self.pos += 1;
            let val = self.parse_value(depth)?;
            if map.insert(key, val).is_some() {
                return Err(ProjectError::JsonSyntax {
                    offset: key_offset,
                    reason: "duplicate object key".to_string(),
                });
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(ProjectError::JsonSyntax {
                        offset: self.pos,
                        reason: "expected ',' or '}' in object".to_string(),
                    });
                }
            }
        }
        Ok(JsonValue::Object(map))
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, ProjectError> {
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    break;
                }
                _ => {
                    return Err(ProjectError::JsonSyntax {
                        offset: self.pos,
                        reason: "expected ',' or ']' in array".to_string(),
                    });
                }
            }
        }
        Ok(JsonValue::Array(items))
    }

    fn parse_string(&mut self) -> Result<String, ProjectError> {
        self.pos += 1; // '"'
        let mut out = String::new();
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            match b {
                b'"' => {
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.pos += 1;
                    let Some(esc) = self.peek() else {
                        return Err(ProjectError::JsonSyntax {
                            offset: self.pos,
                            reason: "unterminated escape sequence".to_string(),
                        });
                    };
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{0008}'),
                        b'f' => out.push('\u{000c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let Some(hex_slice) = self.bytes.get(self.pos..self.pos + 4) else {
                                return Err(ProjectError::JsonSyntax {
                                    offset: self.pos,
                                    reason: "incomplete \\u escape".to_string(),
                                });
                            };
                            let hex_str = std::str::from_utf8(hex_slice).map_err(|_| {
                                ProjectError::JsonSyntax {
                                    offset: self.pos,
                                    reason: "invalid UTF-8 in \\u escape".to_string(),
                                }
                            })?;
                            let code = u32::from_str_radix(hex_str, 16).map_err(|_| {
                                ProjectError::JsonSyntax {
                                    offset: self.pos,
                                    reason: "invalid hex in \\u escape".to_string(),
                                }
                            })?;
                            let ch = char::from_u32(code).ok_or(ProjectError::JsonSyntax {
                                offset: self.pos,
                                reason: "unsupported Unicode code point in \\u escape".to_string(),
                            })?;
                            out.push(ch);
                            self.pos += 4;
                        }
                        _ => {
                            return Err(ProjectError::JsonSyntax {
                                offset: self.pos - 1,
                                reason: "invalid JSON escape character".to_string(),
                            });
                        }
                    }
                }
                0x00..=0x1f => {
                    return Err(ProjectError::JsonSyntax {
                        offset: self.pos,
                        reason: "unescaped control character in string".to_string(),
                    });
                }
                _ => {
                    let rest = std::str::from_utf8(&self.bytes[self.pos..]).map_err(|_| {
                        ProjectError::JsonSyntax {
                            offset: self.pos,
                            reason: "invalid UTF-8 in string".to_string(),
                        }
                    })?;
                    let ch = rest.chars().next().expect("non-empty UTF-8");
                    out.push(ch);
                    self.pos += ch.len_utf8();
                }
            }
        }
        Err(ProjectError::JsonSyntax {
            offset: self.pos,
            reason: "unterminated JSON string".to_string(),
        })
    }

    fn parse_number(&mut self) -> Result<JsonValue, ProjectError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => {
                return Err(ProjectError::JsonSyntax {
                    offset: self.pos,
                    reason: "invalid JSON number".to_string(),
                });
            }
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(ProjectError::JsonSyntax {
                    offset: self.pos,
                    reason: "expected digit after decimal point".to_string(),
                });
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(ProjectError::JsonSyntax {
                    offset: self.pos,
                    reason: "expected digit in exponent".to_string(),
                });
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|_| {
            ProjectError::JsonSyntax {
                offset: start,
                reason: "invalid UTF-8 in number".to_string(),
            }
        })?;
        Ok(JsonValue::Number(slice.to_owned()))
    }
}

fn require_string(
    obj: &BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<String, ProjectError> {
    match obj.get(field) {
        Some(JsonValue::String(s)) => Ok(s.clone()),
        Some(_) => Err(ProjectError::InvalidField {
            field,
            reason: "expected string".to_string(),
        }),
        None => Err(ProjectError::MissingField(field)),
    }
}

fn require_object<'a>(
    obj: &'a BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<&'a BTreeMap<String, JsonValue>, ProjectError> {
    match obj.get(field) {
        Some(JsonValue::Object(map)) => Ok(map),
        Some(_) => Err(ProjectError::InvalidField {
            field,
            reason: "expected object".to_string(),
        }),
        None => Err(ProjectError::MissingField(field)),
    }
}

fn require_f64(
    obj: &BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<f64, ProjectError> {
    obj.get(field)
        .and_then(JsonValue::as_finite_number)
        .ok_or_else(|| {
            if obj.contains_key(field) {
                ProjectError::InvalidField {
                    field,
                    reason: "expected finite number".into(),
                }
            } else {
                ProjectError::MissingField(field)
            }
        })
}

fn optional_f64(
    obj: &BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<Option<f64>, ProjectError> {
    match obj.get(field) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(value) if let Some(number) = value.as_finite_number() => Ok(Some(number)),
        Some(_) => Err(ProjectError::InvalidField {
            field,
            reason: "expected finite number or null".to_string(),
        }),
    }
}

fn require_u32(
    obj: &BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<u32, ProjectError> {
    let value = require_f64(obj, field)?;
    if value < 0.0 || value.fract() != 0.0 || value > u32::MAX as f64 {
        return Err(ProjectError::InvalidField {
            field,
            reason: "expected unsigned 32-bit integer".to_string(),
        });
    }
    Ok(value as u32)
}

fn require_usize(
    obj: &BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<usize, ProjectError> {
    let value = require_f64(obj, field)?;
    if value < 0.0 || value.fract() != 0.0 || value > (1_u64 << 53) as f64 {
        return Err(ProjectError::InvalidField {
            field,
            reason: "expected non-negative integer".to_string(),
        });
    }
    Ok(value as usize)
}

fn require_vec3(
    obj: &BTreeMap<String, JsonValue>,
    field: &'static str,
) -> Result<[f64; 3], ProjectError> {
    match obj.get(field) {
        Some(JsonValue::Array(items)) if items.len() == 3 => {
            let mut out = [0.0; 3];
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                *slot = item
                    .as_finite_number()
                    .ok_or_else(|| ProjectError::InvalidField {
                        field,
                        reason: "expected 3 finite numbers".into(),
                    })?;
            }
            Ok(out)
        }
        Some(_) => Err(ProjectError::InvalidField {
            field,
            reason: "expected 3-element numeric array".to_string(),
        }),
        None => Err(ProjectError::MissingField(field)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors_and_phase02_fixture() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let f_cube_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join("fixtures/phase-02/f-cube.vtu");
        assert_eq!(
            sha256_file(&f_cube_path).unwrap(),
            "6da9d13e2cc7bfcb15476cf3cc5f90c8c84c220bce5813ac239f1d6d2f01cf99"
        );
    }

    #[test]
    fn round_trips_valid_project_json_and_rejects_bad_schema_or_paths() {
        let project = PreviewProject {
            schema_version: PROJECT_SCHEMA_VERSION,
            name: "openfoam-channel-preview".into(),
            source_path: "channel.pvd".into(),
            source_kind: SourceKind::Pvd,
            source_sha256: "a".repeat(64),
            selected_frame_index: 2,
            selected_time: Some(0.75),
            display_field: "p".into(),
            display_association: Association::Point,
            quality: QualityMode::Exact,
            slice: SliceSpec {
                field: "p".into(),
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            },
            contour: ContourSpec {
                field: "p".into(),
                isovalue: 128.0,
            },
            threshold: ThresholdSpec {
                field: "p".into(),
                minimum: 120.0,
                maximum: 140.0,
            },
            probe_point: [2.0, 0.5, 0.5],
            history_field: "p".into(),
            extensions: ManifestExtensions::default(),
        };
        let json = project.to_json().unwrap();
        let parsed = PreviewProject::from_json(&json).unwrap();
        assert_eq!(parsed, project);

        let bad_schema = json.replace("\"schema_version\": 1", "\"schema_version\": 9");
        assert!(matches!(
            PreviewProject::from_json(&bad_schema),
            Err(ProjectError::UnsupportedSchemaVersion {
                actual: 9,
                expected: 1
            })
        ));

        let abs_path = json.replace("\"channel.pvd\"", "\"/etc/passwd.pvd\"");
        assert!(matches!(
            PreviewProject::from_json(&abs_path),
            Err(ProjectError::UnsafeSourcePath { .. })
        ));
    }

    #[test]
    fn saving_keeps_reports_written_to_the_manifest_by_others() {
        let root = std::env::temp_dir().join(format!("isogaze-report-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let f_cube =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(f_cube, root.join("f-cube.vtu")).unwrap();
        let source = crate::workflow::open_source(root.join("f-cube.vtu")).unwrap();
        let write_report = |path: &Path, verdict: &str| {
            let mut project = PreviewProject::load_safe(path).unwrap().project;
            project
                .extensions
                .insert(
                    VERIFICATION_REPORT_EXTENSION,
                    &format!(r#"{{"verdict":"{verdict}"}}"#),
                )
                .unwrap();
            project.save_atomic(path).unwrap();
        };
        let assert_fail_survives = |project: &PreviewProject, path: &Path| {
            write_report(path, "fail");
            project.save_atomic(path).unwrap();
            let saved = PreviewProject::load_safe(path).unwrap().project.extensions;
            let report = saved.get(VERIFICATION_REPORT_EXTENSION).unwrap();
            assert!(report.contains("fail"), "{report}");
        };

        let first = root.join("first.json");
        let never_loaded = crate::workflow::default_project_for_source(&source, &first).unwrap();
        never_loaded.save_atomic(&first).unwrap();
        assert_fail_survives(&never_loaded, &first);

        write_report(&first, "pass");
        let opened_elsewhere = PreviewProject::load_safe(&first).unwrap().project;
        let second = root.join("second.json");
        opened_elsewhere.save_atomic(&second).unwrap();
        assert_fail_survives(&opened_elsewhere, &second);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_product_model_missing_from_the_replaced_file_is_saved_again() {
        let root = std::env::temp_dir().join(format!("isogaze-model-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let f_cube =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/f-cube.vtu");
        fs::copy(f_cube, root.join("f-cube.vtu")).unwrap();
        let source = crate::workflow::open_source(root.join("f-cube.vtu")).unwrap();
        let path = root.join("part.json");
        let mut project = crate::workflow::default_project_for_source(&source, &path).unwrap();
        project.save_atomic(&path).unwrap();
        let old = fs::read(&path).unwrap();
        project
            .extensions
            .insert(PRODUCT_MODEL_EXTENSION, r#"{"entries":[]}"#)
            .unwrap();
        project.save_atomic(&path).unwrap();
        let opened = PreviewProject::load_safe(&path).unwrap().project;
        assert_eq!(opened.schema_version, PRODUCT_PROJECT_VERSION);

        let replacements: [&dyn Fn(); 3] = [
            &|| fs::remove_file(&path).unwrap(),
            &|| fs::write(&path, "damaged").unwrap(),
            &|| fs::write(&path, &old).unwrap(),
        ];
        for replace in replacements {
            replace();
            opened.save_atomic(&path).unwrap();
            let saved = PreviewProject::load_safe(&path).unwrap().project;
            assert_eq!(
                saved.extensions.get(PRODUCT_MODEL_EXTENSION),
                opened.extensions.get(PRODUCT_MODEL_EXTENSION)
            );
        }
        fs::remove_dir_all(root).unwrap();
    }
}
