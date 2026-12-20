//! Minimal Phase 02 ParaView Collection (`.pvd`) temporal source reader and point-scalar history.
//!
//! # Supported subset
//! - Serial `<VTKFile type="Collection">` documents containing a single `<Collection>` element
//!   with one or more `<DataSet>` entries.
//! - Each `<DataSet>` must specify a finite physical `timestep` in strictly ascending order (no
//!   duplicates), a local relative `.vtu` `file` path, an omitted or empty `group=""`, and an
//!   omitted or single-part `part="0"`.
//! - Each frame is loaded via [`crate::vtk_xml::read_vtu_ascii`] with a deterministic positive
//!   `source_generation` and checked for cross-frame compatibility in `schema_version`, point
//!   count, cell topology/connectivity, and field schema `(association, name, dtype, components)`.
//!   Point coordinates and field values may vary across frames.
//!
//! # Explicit rejections
//! Absolute paths, URI schemes, parent-directory traversal (`..`) or symlink escapes outside the
//! collection directory, non-`.vtu` frame extensions, missing files, malformed XML/attributes,
//! XML `DOCTYPE`/entity declarations, empty collections, non-ascending or duplicate timesteps,
//! non-empty `group`, unsupported `part`, and cross-frame schema or topology mismatches all return
//! typed [`SeriesError`] values.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Component, Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use quick_xml::Reader;
use quick_xml::encoding::Decoder;
use quick_xml::events::{BytesStart, Event};
use thiserror::Error;

use crate::catalog::{VtuCatalog, catalog_vtu_ascii};
use crate::graph::CancellationToken;
use crate::operators::{OperatorError, probe_point_scalar};
use crate::resources::{Budget, Lease, ResourceError, Resources};
use crate::vtk_xml::{
    VtkXmlError, read_vtu_ascii, read_vtu_ascii_projected_reader, with_parse_cancellation,
};
use crate::{Association, Dataset, VtkDtype};

/// One temporal dataset frame paired with its physical timestep.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub time: f64,
    pub dataset: Dataset,
}

/// Ordered sequence of validated temporal frames sharing a compatible topology and field schema.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeSeries {
    pub frames: Vec<Frame>,
}

/// One sampled point-scalar value at a physical timestep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScalarHistorySample {
    pub time: f64,
    pub source_generation: u64,
    pub value: f64,
}

/// Time history of a trilinearly probed point scalar field at a fixed xyz location.
#[derive(Debug, Clone, PartialEq)]
pub struct PointScalarHistory {
    pub field_name: String,
    pub point: [f64; 3],
    pub source_association: Association,
    pub source_dtype: VtkDtype,
    pub samples: Vec<ScalarHistorySample>,
}

/// Metadata entry for one frame in a ParaView Collection (`.pvd`) without decoding numeric arrays.
#[derive(Debug, Clone, PartialEq)]
pub struct PvdFrameCatalog {
    pub frame_index: usize,
    pub time: f64,
    pub file: String,
    pub resolved_path: PathBuf,
}

/// Metadata-only catalog for a `.pvd` time series (parses timestamps/paths and catalogs frame 0
/// metadata via [`catalog_vtu_ascii`] without decoding numeric payloads).
#[derive(Debug, Clone, PartialEq)]
pub struct PvdCatalog {
    pub frames: Vec<PvdFrameCatalog>,
    pub reference_frame: VtuCatalog,
}

/// A single requested frame and the source I/O needed to produce it.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectedFrame {
    pub frame_index: usize,
    pub frame: Frame,
    /// Bytes read from the collection manifest, including buffered reads.
    pub manifest_bytes_read: u64,
    /// Bytes read from the selected frame, including buffered reads.
    pub frame_bytes_read: u64,
    pub frame_files_opened: usize,
}

/// An explicit revision authority for a source monitored by its owner.
/// The owner must invalidate it when the collection or any referenced source changes.
#[derive(Debug, Clone)]
pub struct SourceGeneration(Arc<AtomicU64>);

impl Default for SourceGeneration {
    fn default() -> Self {
        Self(Arc::new(AtomicU64::new(1)))
    }
}

impl SourceGeneration {
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }

    pub fn invalidate(&self) -> Result<u64, SeriesError> {
        self.0
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |current| {
                current.checked_add(1)
            })
            .map(|previous| previous + 1)
            .map_err(|_| SeriesError::GenerationExhausted)
    }

    pub fn read_frame(
        &self,
        path: impl AsRef<Path>,
        frame_index: usize,
        expected_generation: u64,
        projection: Option<&[(Association, String)]>,
    ) -> Result<SelectedFrame, SeriesError> {
        self.require_current(expected_generation)?;
        let result =
            read_selected_vtu_frame_projected(path, frame_index, expected_generation, projection)?;
        self.require_current(expected_generation)?;
        Ok(result)
    }

    pub fn require_current(&self, expected: u64) -> Result<(), SeriesError> {
        let current = self.current();
        if expected != current {
            return Err(SeriesError::StaleSourceGeneration { expected, current });
        }
        Ok(())
    }
}

pub(crate) struct CountingReader<'a, R> {
    pub(crate) inner: R,
    pub(crate) bytes: u64,
    pub(crate) cancellation: Option<&'a CancellationToken>,
    /// Receives the running byte total after every read, so another thread can see an active read.
    pub(crate) observer: Option<&'a std::sync::atomic::AtomicU64>,
}

impl<R: Read> Read for CountingReader<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self
            .cancellation
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Err(std::io::Error::other("request cancelled"));
        }
        let count = self.inner.read(buf)?;
        self.bytes = self.bytes.saturating_add(count as u64);
        if let Some(observer) = self.observer {
            observer.store(self.bytes, std::sync::atomic::Ordering::Release);
        }
        Ok(count)
    }
}

impl PointScalarHistory {
    /// Physical timesteps of all samples in ascending order.
    pub fn times(&self) -> Vec<f64> {
        self.samples.iter().map(|sample| sample.time).collect()
    }

    /// Trilinearly sampled scalar values aligned with [`Self::times`].
    pub fn values(&self) -> Vec<f64> {
        self.samples.iter().map(|sample| sample.value).collect()
    }

    /// Minimum and maximum finite sample values across the history.
    pub fn value_range(&self) -> Option<(f64, f64)> {
        let first = self.samples.first()?.value;
        let (min, max) = self
            .samples
            .iter()
            .skip(1)
            .fold((first, first), |(lo, hi), s| {
                (lo.min(s.value), hi.max(s.value))
            });
        Some((min, max))
    }

    /// First and last physical timestamps `(t_start, t_end)`.
    pub fn time_span(&self) -> Option<(f64, f64)> {
        let first = self.samples.first()?.time;
        let last = self.samples.last()?.time;
        Some((first, last))
    }

    /// Unweighted arithmetic mean across all samples (distinct from physical-time-weighted mean).
    pub fn sample_mean(&self) -> Option<f64> {
        if self.samples.is_empty() {
            return None;
        }
        let sum: f64 = self.samples.iter().map(|s| s.value).sum();
        Some(sum / self.samples.len() as f64)
    }

    /// Exact trapezoidal integral over irregular physical time intervals `sum 0.5*(v_i+v_{i+1})*dt`.
    pub fn trapezoidal_time_integral(&self) -> Option<f64> {
        if self.samples.len() < 2 {
            return None;
        }
        let mut integral = 0.0;
        for pair in self.samples.windows(2) {
            let dt = pair[1].time - pair[0].time;
            integral += 0.5 * (pair[0].value + pair[1].value) * dt;
        }
        Some(integral)
    }

    /// Exact trapezoidal physical-time-weighted mean `integral / (t_last - t_first)`.
    pub fn time_weighted_mean(&self) -> Option<f64> {
        let (t0, t1) = self.time_span()?;
        let duration = t1 - t0;
        if duration <= 0.0 {
            return None;
        }
        Some(self.trapezoidal_time_integral()? / duration)
    }
}

/// Typed errors returned while reading, validating, or sampling a `.pvd` temporal series.
#[derive(Debug, Error)]
pub enum SeriesError {
    #[error(transparent)]
    Resource(#[from] ResourceError),
    #[error("failed to read PVD file {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("XML syntax error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("XML attribute error: {0}")]
    XmlAttribute(#[from] quick_xml::events::attributes::AttrError),
    #[error("UTF-8 decoding error: {0}")]
    Encoding(#[from] quick_xml::encoding::EncodingError),
    #[error("unexpected end of XML document while reading {context}")]
    UnexpectedEof { context: &'static str },
    #[error("missing required XML element <{0}>")]
    MissingElement(&'static str),
    #[error("duplicate XML element <{0}>")]
    DuplicateElement(&'static str),
    #[error("unexpected XML element <{element}> inside {context}")]
    UnexpectedElement {
        element: String,
        context: &'static str,
    },
    #[error("unexpected text content inside {context}")]
    UnexpectedText { context: &'static str },
    #[error("missing required attribute '{attribute}' on <{element}>")]
    MissingAttribute {
        element: &'static str,
        attribute: &'static str,
    },
    #[error("invalid attribute '{attribute}' on <{element}>: {value}")]
    InvalidAttribute {
        element: &'static str,
        attribute: &'static str,
        value: String,
    },
    #[error("unsupported VTKFile type '{0}'; only Collection (.pvd) is supported")]
    UnsupportedCollectionType(String),
    #[error("unsupported VTKFile compressor '{0}'; compressed collections are unsupported")]
    UnsupportedCompression(String),
    #[error("DataSet entry {frame_index} has unsupported non-empty group '{group}'")]
    UnsupportedGroup { frame_index: usize, group: String },
    #[error(
        "DataSet entry {frame_index} has unsupported part '{part}'; only single part '0' is supported"
    )]
    UnsupportedPart { frame_index: usize, part: String },
    #[error("collection contains no DataSet frames")]
    EmptyCollection,
    #[error("DataSet entry {frame_index} has invalid or non-finite timestep '{value}'")]
    InvalidTimestep { frame_index: usize, value: String },
    #[error("DataSet entry {frame_index} repeats timestep {time}")]
    DuplicateTimestep { frame_index: usize, time: f64 },
    #[error(
        "DataSet entry {frame_index} has non-ascending timestep {current} after previous timestep {previous}"
    )]
    NonAscendingTimestep {
        frame_index: usize,
        previous: f64,
        current: f64,
    },
    #[error("DataSet entry {frame_index} has invalid file attribute '{value}': {reason}")]
    InvalidFileAttribute {
        frame_index: usize,
        value: String,
        reason: &'static str,
    },
    #[error("DataSet entry {frame_index} uses unsupported URI scheme in file '{value}'")]
    UnsupportedUriScheme { frame_index: usize, value: String },
    #[error("DataSet entry {frame_index} uses disallowed absolute path '{value}'")]
    AbsolutePathNotAllowed { frame_index: usize, value: String },
    #[error("DataSet entry {frame_index} uses disallowed parent-directory traversal '{value}'")]
    ParentTraversalNotAllowed { frame_index: usize, value: String },
    #[error(
        "DataSet entry {frame_index} references unsupported frame file '{file}'; only local .vtu files are supported"
    )]
    UnsupportedFrameExtension { frame_index: usize, file: String },
    #[error("DataSet entry {frame_index} references missing frame file '{file}' ({path})")]
    MissingFrameFile {
        frame_index: usize,
        file: String,
        path: PathBuf,
    },
    #[error("failed to load frame {frame_index} ('{file}'): {source}")]
    FrameRead {
        frame_index: usize,
        file: String,
        #[source]
        source: VtkXmlError,
    },
    #[error("frame {frame_index} has invalid source generation zero or overflow")]
    InvalidSourceGeneration { frame_index: usize },
    #[error("source generation {expected} is stale; current generation is {current}")]
    StaleSourceGeneration { expected: u64, current: u64 },
    #[error("source generation counter exhausted")]
    GenerationExhausted,
    #[error("frame index {frame_index} is outside collection of {frame_count} frames")]
    FrameIndexOutOfRange {
        frame_index: usize,
        frame_count: usize,
    },
    #[error("source changed while reading: {path}")]
    SourceChanged { path: PathBuf },
    #[error(
        "frame {frame_index} schema version {actual} does not match frame 0 schema version {expected}"
    )]
    SchemaMismatch {
        frame_index: usize,
        expected: u32,
        actual: u32,
    },
    #[error(
        "frame {frame_index} point count {actual} does not match frame 0 point count {expected}"
    )]
    PointCountMismatch {
        frame_index: usize,
        expected: usize,
        actual: usize,
    },
    #[error("frame {frame_index} cell topology does not match frame 0: {reason}")]
    TopologyMismatch {
        frame_index: usize,
        reason: &'static str,
    },
    #[error("frame {frame_index} field schema does not match frame 0: {reason}")]
    FieldSchemaMismatch { frame_index: usize, reason: String },
    #[error("operator failed on frame {frame_index} (t={time}): {source}")]
    Operator {
        frame_index: usize,
        time: f64,
        #[source]
        source: OperatorError,
    },
    #[error("time-series operation cancelled")]
    Cancelled,
}

impl TimeSeries {
    /// Validates and constructs a [`TimeSeries`] from ordered frames.
    pub fn new(mut frames: Vec<Frame>) -> Result<Self, SeriesError> {
        validate_frames(&frames)?;
        let topology = frames[0].dataset.cells.clone();
        for frame in frames.iter_mut().skip(1) {
            frame.dataset.cells = topology.clone();
        }
        Ok(Self { frames })
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Physical timesteps of all frames in order.
    pub fn times(&self) -> Vec<f64> {
        self.frames.iter().map(|frame| frame.time).collect()
    }

    /// Returns the frame at `index`, if in bounds.
    pub fn frame_at(&self, index: usize) -> Option<&Frame> {
        self.frames.get(index)
    }

    /// Resolves the nearest physical timestep index for `requested_time`.
    /// Rejects non-finite requests (`None`) and breaks exact midpoint ties toward the earlier index.
    pub fn frame_index_for_time(&self, requested_time: f64) -> Option<usize> {
        if !requested_time.is_finite() || self.frames.is_empty() {
            return None;
        }
        let mut best_index = 0_usize;
        let mut best_dist = (self.frames[0].time - requested_time).abs();
        for (index, frame) in self.frames.iter().enumerate().skip(1) {
            let dist = (frame.time - requested_time).abs();
            if dist < best_dist {
                best_dist = dist;
                best_index = index;
            }
        }
        Some(best_index)
    }

    /// Samples a named scalar `Point` field at `point` across every frame using
    /// [`crate::operators::probe_point_scalar`], returning physical times and exact trilinear values.
    pub fn probe_point_scalar_history(
        &self,
        field_name: &str,
        point: [f64; 3],
    ) -> Result<PointScalarHistory, SeriesError> {
        self.probe_point_scalar_history_cancellable(
            field_name,
            point,
            &CancellationToken::default(),
        )
    }

    /// Cancellable variant of [`Self::probe_point_scalar_history`], checking `cancellation`
    /// before every frame so long temporal probes stop promptly.
    pub fn probe_point_scalar_history_cancellable(
        &self,
        field_name: &str,
        point: [f64; 3],
        cancellation: &CancellationToken,
    ) -> Result<PointScalarHistory, SeriesError> {
        if cancellation.is_cancelled() {
            return Err(SeriesError::Cancelled);
        }
        validate_frames(&self.frames)?;
        if field_name.trim().is_empty() {
            return Err(SeriesError::Operator {
                frame_index: 0,
                time: self.frames[0].time,
                source: OperatorError::EmptyFieldName,
            });
        }

        let mut samples = Vec::with_capacity(self.frames.len());
        let mut source_dtype: Option<VtkDtype> = None;

        for (frame_index, frame) in self.frames.iter().enumerate() {
            if cancellation.is_cancelled() {
                return Err(SeriesError::Cancelled);
            }
            let probe =
                probe_point_scalar(&frame.dataset, field_name, point).map_err(|source| {
                    SeriesError::Operator {
                        frame_index,
                        time: frame.time,
                        source,
                    }
                })?;
            source_dtype = Some(probe.source_dtype);
            let value = probe.interpolated_value;

            samples.push(ScalarHistorySample {
                time: frame.time,
                source_generation: frame.dataset.source_generation,
                value,
            });
        }

        if cancellation.is_cancelled() {
            return Err(SeriesError::Cancelled);
        }

        Ok(PointScalarHistory {
            field_name: field_name.to_string(),
            point,
            source_association: Association::Point,
            source_dtype: source_dtype.expect("validated non-empty frames"),
            samples,
        })
    }

    /// Samples the trilinear point-scalar `"pressure"` history at `point` across all frames
    /// using [`crate::operators::probe_point_scalar`].
    pub fn probe_pressure_history(
        &self,
        point: [f64; 3],
    ) -> Result<PointScalarHistory, SeriesError> {
        self.probe_point_scalar_history("pressure", point)
    }
}

/// Reads one frame without visiting the other frame files. The manifest is scanned in full,
/// and the selected ASCII VTU is decoded in full; no array projection is performed.
/// The caller supplies the generation associated with its source snapshot.
pub fn read_selected_vtu_frame(
    path: impl AsRef<Path>,
    frame_index: usize,
    source_generation: u64,
) -> Result<SelectedFrame, SeriesError> {
    read_selected_vtu_frame_inner(path.as_ref(), frame_index, source_generation, None, None)
}

/// Reads a selected frame and decodes only the requested point and cell arrays.
pub fn read_selected_vtu_frame_projected(
    path: impl AsRef<Path>,
    frame_index: usize,
    source_generation: u64,
    projection: Option<&[(Association, String)]>,
) -> Result<SelectedFrame, SeriesError> {
    read_selected_vtu_frame_inner(
        path.as_ref(),
        frame_index,
        source_generation,
        None,
        projection,
    )
}

/// A selected frame whose declared reservation remains held until the result is dropped.
#[derive(Debug)]
pub struct AdmittedFrame {
    pub selected: SelectedFrame,
    _lease: Lease,
}

/// The caller supplies a conservative peak estimate including parsing and returned data.
/// This is cooperative accounting, not a limit on allocator or process RSS.
pub fn read_selected_vtu_frame_admitted(
    path: impl AsRef<Path>,
    frame_index: usize,
    source_generation: u64,
    budget: &Budget,
    peak: Resources,
    cancellation: &CancellationToken,
) -> Result<AdmittedFrame, SeriesError> {
    if cancellation.is_cancelled() {
        return Err(ResourceError::Cancelled.into());
    }
    let lease = budget.try_reserve(peak)?;
    let selected = read_selected_vtu_frame_inner(
        path.as_ref(),
        frame_index,
        source_generation,
        Some(cancellation),
        None,
    )?;
    Ok(AdmittedFrame {
        selected,
        _lease: lease,
    })
}

fn read_selected_vtu_frame_inner(
    path: &Path,
    frame_index: usize,
    source_generation: u64,
    cancellation: Option<&CancellationToken>,
    projection: Option<&[(Association, String)]>,
) -> Result<SelectedFrame, SeriesError> {
    if source_generation == 0 {
        return Err(SeriesError::InvalidSourceGeneration { frame_index });
    }
    let manifest = File::open(path).map_err(|source| SeriesError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let manifest_before = manifest.metadata().map_err(|source| SeriesError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let mut counted = CountingReader {
        inner: manifest,
        bytes: 0,
        cancellation,
        observer: None,
    };
    let entries_result = parse_pvd_entries(BufReader::new(&mut counted));
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        return Err(ResourceError::Cancelled.into());
    }
    let entries = entries_result?;
    let manifest_bytes_read = counted.bytes;
    ensure_unchanged(path, &manifest_before)?;
    let frame_count = entries.len();
    let entry = entries
        .into_iter()
        .nth(frame_index)
        .ok_or(SeriesError::FrameIndexOutOfRange {
            frame_index,
            frame_count,
        })?;
    let base = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let canonical_base = std::fs::canonicalize(base).map_err(|source| SeriesError::Io {
        path: base.to_path_buf(),
        source,
    })?;
    let resolved = base.join(&entry.file);
    let canonical = std::fs::canonicalize(&resolved).map_err(|source| {
        if source.kind() == ErrorKind::NotFound {
            SeriesError::MissingFrameFile {
                frame_index,
                file: entry.file.clone(),
                path: resolved.clone(),
            }
        } else {
            SeriesError::Io {
                path: resolved.clone(),
                source,
            }
        }
    })?;
    if !canonical.starts_with(&canonical_base) {
        return Err(SeriesError::ParentTraversalNotAllowed {
            frame_index,
            value: entry.file,
        });
    }
    let file = File::open(&canonical).map_err(|source| SeriesError::Io {
        path: canonical.clone(),
        source,
    })?;
    let before = file.metadata().map_err(|source| SeriesError::Io {
        path: canonical.clone(),
        source,
    })?;
    if !before.is_file() {
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: entry.file,
            reason: "frame path does not refer to a regular file",
        });
    }
    let mut counted = CountingReader {
        inner: file,
        bytes: 0,
        cancellation,
        observer: None,
    };
    let read = |counted: &mut CountingReader<'_, File>| {
        read_vtu_ascii_projected_reader(BufReader::new(counted), source_generation, projection)
    };
    let dataset_result = match cancellation {
        Some(token) => with_parse_cancellation(token, || read(&mut counted)),
        None => read(&mut counted),
    };
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        return Err(ResourceError::Cancelled.into());
    }
    let dataset = dataset_result.map_err(|source| SeriesError::FrameRead {
        frame_index,
        file: entry.file,
        source,
    })?;
    let frame_bytes_read = counted.bytes;
    ensure_unchanged(&canonical, &before)?;
    ensure_unchanged(path, &manifest_before)?;
    if cancellation.is_some_and(CancellationToken::is_cancelled) {
        return Err(ResourceError::Cancelled.into());
    }
    Ok(SelectedFrame {
        frame_index,
        frame: Frame {
            time: entry.time,
            dataset,
        },
        manifest_bytes_read,
        frame_bytes_read,
        frame_files_opened: 1,
    })
}

fn ensure_unchanged(path: &Path, before: &std::fs::Metadata) -> Result<(), SeriesError> {
    let after = std::fs::metadata(path).map_err(|source| SeriesError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        return Err(SeriesError::SourceChanged {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

/// Discovers frame paths and catalogs frame zero without decoding numeric payloads.
pub fn catalog_vtu_series(path: impl AsRef<Path>) -> Result<PvdCatalog, SeriesError> {
    let pvd_path = path.as_ref();
    let file = File::open(pvd_path).map_err(|source| SeriesError::Io {
        path: pvd_path.to_path_buf(),
        source,
    })?;
    let entries = parse_pvd_entries(BufReader::new(file))?;

    let base_dir = pvd_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canonical_base = std::fs::canonicalize(base_dir).map_err(|source| SeriesError::Io {
        path: base_dir.to_path_buf(),
        source,
    })?;

    let mut frames = Vec::with_capacity(entries.len());
    for (frame_index, entry) in entries.into_iter().enumerate() {
        let resolved = base_dir.join(&entry.file);
        match std::fs::metadata(&resolved) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(SeriesError::InvalidFileAttribute {
                    frame_index,
                    value: entry.file,
                    reason: "frame path does not refer to a regular file",
                });
            }
            Err(source) if source.kind() == ErrorKind::NotFound => {
                return Err(SeriesError::MissingFrameFile {
                    frame_index,
                    file: entry.file,
                    path: resolved,
                });
            }
            Err(source) => {
                return Err(SeriesError::Io {
                    path: resolved,
                    source,
                });
            }
        }
        let canonical_resolved =
            std::fs::canonicalize(&resolved).map_err(|source| SeriesError::Io {
                path: resolved.clone(),
                source,
            })?;
        if !canonical_resolved.starts_with(&canonical_base) {
            return Err(SeriesError::ParentTraversalNotAllowed {
                frame_index,
                value: entry.file,
            });
        }
        frames.push(PvdFrameCatalog {
            frame_index,
            time: entry.time,
            file: entry.file,
            resolved_path: canonical_resolved,
        });
    }

    let first = frames.first().ok_or(SeriesError::EmptyCollection)?;
    let reference_frame =
        catalog_vtu_ascii(&first.resolved_path).map_err(|source| SeriesError::FrameRead {
            frame_index: 0,
            file: first.file.clone(),
            source,
        })?;
    Ok(PvdCatalog {
        frames,
        reference_frame,
    })
}

/// Reads a ParaView Collection (`.pvd`) file and loads its local relative `.vtu` frames using
/// [`read_vtu_ascii`], assigning deterministic source generations `1, 2, ...`.
pub fn read_vtu_series(path: impl AsRef<Path>) -> Result<TimeSeries, SeriesError> {
    read_vtu_series_with_base_generation(path, 1)
}

/// Reads a ParaView Collection (`.pvd`) file and loads its local relative `.vtu` frames with
/// consecutive positive source generations starting at `base_generation`.
pub fn read_vtu_series_with_base_generation(
    path: impl AsRef<Path>,
    base_generation: u64,
) -> Result<TimeSeries, SeriesError> {
    if base_generation == 0 {
        return Err(SeriesError::InvalidSourceGeneration { frame_index: 0 });
    }
    let pvd_path = path.as_ref();
    let file = File::open(pvd_path).map_err(|source| SeriesError::Io {
        path: pvd_path.to_path_buf(),
        source,
    })?;
    let entries = parse_pvd_entries(BufReader::new(file))?;

    let base_dir = pvd_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canonical_base = std::fs::canonicalize(base_dir).map_err(|source| SeriesError::Io {
        path: base_dir.to_path_buf(),
        source,
    })?;

    let mut frames = Vec::with_capacity(entries.len());
    for (frame_index, entry) in entries.into_iter().enumerate() {
        let generation = base_generation
            .checked_add(frame_index as u64)
            .ok_or(SeriesError::InvalidSourceGeneration { frame_index })?;
        let resolved = base_dir.join(&entry.file);
        match std::fs::metadata(&resolved) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(SeriesError::InvalidFileAttribute {
                    frame_index,
                    value: entry.file,
                    reason: "frame path does not refer to a regular file",
                });
            }
            Err(source) if source.kind() == ErrorKind::NotFound => {
                return Err(SeriesError::MissingFrameFile {
                    frame_index,
                    file: entry.file,
                    path: resolved,
                });
            }
            Err(source) => {
                return Err(SeriesError::Io {
                    path: resolved,
                    source,
                });
            }
        }

        let canonical_resolved =
            std::fs::canonicalize(&resolved).map_err(|source| SeriesError::Io {
                path: resolved.clone(),
                source,
            })?;
        if !canonical_resolved.starts_with(&canonical_base) {
            return Err(SeriesError::ParentTraversalNotAllowed {
                frame_index,
                value: entry.file,
            });
        }

        let dataset = read_vtu_ascii(&canonical_resolved, generation).map_err(|source| {
            SeriesError::FrameRead {
                frame_index,
                file: entry.file.clone(),
                source,
            }
        })?;
        frames.push(Frame {
            time: entry.time,
            dataset,
        });
    }

    TimeSeries::new(frames)
}

struct PvdEntry {
    time: f64,
    file: String,
}

enum ChildEvent {
    Tag {
        name: String,
        tag: BytesStart<'static>,
        is_empty: bool,
    },
    End,
}

fn parse_pvd_entries<R: BufRead>(reader: R) -> Result<Vec<PvdEntry>, SeriesError> {
    let mut xml = Reader::from_reader(reader);
    let mut buf = Vec::new();
    let mut parsed_entries: Option<Vec<PvdEntry>> = None;

    loop {
        buf.clear();
        match xml.read_event_into(&mut buf)? {
            Event::Decl(_) | Event::Comment(_) | Event::PI(_) => {}
            Event::DocType(_) => {
                return Err(SeriesError::UnexpectedElement {
                    element: "DOCTYPE".to_string(),
                    context: "document root",
                });
            }
            Event::Text(e) => {
                if !xml.decoder().decode(e.as_ref())?.trim().is_empty() {
                    return Err(SeriesError::UnexpectedText {
                        context: "document root",
                    });
                }
            }
            Event::CData(e) => {
                if !xml.decoder().decode(e.as_ref())?.trim().is_empty() {
                    return Err(SeriesError::UnexpectedText {
                        context: "document root",
                    });
                }
            }
            Event::GeneralRef(_) => {
                return Err(SeriesError::UnexpectedText {
                    context: "document root",
                });
            }
            Event::Start(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if parsed_entries.is_some() || name != "VTKFile" {
                    return Err(SeriesError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    });
                }
                validate_vtk_file_attrs(&e, xml.decoder())?;
                parsed_entries = Some(read_vtk_file(&mut xml, false)?);
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if parsed_entries.is_some() || name != "VTKFile" {
                    return Err(SeriesError::UnexpectedElement {
                        element: name,
                        context: "document root",
                    });
                }
                validate_vtk_file_attrs(&e, xml.decoder())?;
                parsed_entries = Some(read_vtk_file(&mut xml, true)?);
            }
            Event::End(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Err(SeriesError::UnexpectedElement {
                    element: name,
                    context: "document root",
                });
            }
            Event::Eof => break,
        }
    }

    let entries = parsed_entries.ok_or(SeriesError::MissingElement("VTKFile"))?;
    if entries.is_empty() {
        return Err(SeriesError::EmptyCollection);
    }
    Ok(entries)
}

fn validate_vtk_file_attrs(tag: &BytesStart<'_>, decoder: Decoder) -> Result<(), SeriesError> {
    let mut file_type: Option<String> = None;
    let mut compressor: Option<String> = None;

    for attr in tag.attributes() {
        let attr = attr?;
        let key = decode_name(attr.key.as_ref(), decoder)?;
        let value = attr.decode_and_unescape_value(decoder)?.into_owned();
        match key.as_str() {
            "type" => file_type = Some(value),
            "compressor" => compressor = Some(value),
            _ => {}
        }
    }

    let file_type = file_type.ok_or(SeriesError::MissingAttribute {
        element: "VTKFile",
        attribute: "type",
    })?;
    if file_type != "Collection" {
        return Err(SeriesError::UnsupportedCollectionType(file_type));
    }
    if let Some(comp) = compressor
        && !comp.trim().is_empty()
    {
        return Err(SeriesError::UnsupportedCompression(comp));
    }
    Ok(())
}

fn read_vtk_file<R: BufRead>(
    xml: &mut Reader<R>,
    is_empty: bool,
) -> Result<Vec<PvdEntry>, SeriesError> {
    if is_empty {
        return Err(SeriesError::MissingElement("Collection"));
    }

    let mut buf = Vec::new();
    let mut collection: Option<Vec<PvdEntry>> = None;

    while let ChildEvent::Tag { name, is_empty, .. } = next_child_element(xml, &mut buf, "VTKFile")?
    {
        if name != "Collection" {
            return Err(SeriesError::UnexpectedElement {
                element: name,
                context: "VTKFile",
            });
        }
        if collection.is_some() {
            return Err(SeriesError::DuplicateElement("Collection"));
        }
        collection = Some(read_collection(xml, is_empty)?);
    }

    collection.ok_or(SeriesError::MissingElement("Collection"))
}

fn read_collection<R: BufRead>(
    xml: &mut Reader<R>,
    is_empty: bool,
) -> Result<Vec<PvdEntry>, SeriesError> {
    if is_empty {
        return Err(SeriesError::EmptyCollection);
    }

    let mut buf = Vec::new();
    let mut entries = Vec::new();
    let mut previous_time: Option<f64> = None;

    while let ChildEvent::Tag {
        name,
        tag,
        is_empty,
    } = next_child_element(xml, &mut buf, "Collection")?
    {
        if name != "DataSet" {
            return Err(SeriesError::UnexpectedElement {
                element: name,
                context: "Collection",
            });
        }
        if !is_empty {
            expect_empty_element(xml, "DataSet")?;
        }

        let frame_index = entries.len();
        let entry = parse_dataset_entry(&tag, xml.decoder(), frame_index)?;
        if let Some(prev) = previous_time {
            if entry.time == prev {
                return Err(SeriesError::DuplicateTimestep {
                    frame_index,
                    time: entry.time,
                });
            }
            if entry.time < prev {
                return Err(SeriesError::NonAscendingTimestep {
                    frame_index,
                    previous: prev,
                    current: entry.time,
                });
            }
        }
        previous_time = Some(entry.time);
        entries.push(entry);
    }

    if entries.is_empty() {
        return Err(SeriesError::EmptyCollection);
    }
    Ok(entries)
}

fn expect_empty_element<R: BufRead>(
    xml: &mut Reader<R>,
    element: &'static str,
) -> Result<(), SeriesError> {
    let mut buf = Vec::new();
    match next_child_element(xml, &mut buf, element)? {
        ChildEvent::End => Ok(()),
        ChildEvent::Tag { name, .. } => Err(SeriesError::UnexpectedElement {
            element: name,
            context: element,
        }),
    }
}

fn parse_dataset_entry(
    tag: &BytesStart<'_>,
    decoder: Decoder,
    frame_index: usize,
) -> Result<PvdEntry, SeriesError> {
    let mut timestep: Option<String> = None;
    let mut group: Option<String> = None;
    let mut part: Option<String> = None;
    let mut file: Option<String> = None;

    for attr in tag.attributes() {
        let attr = attr?;
        let key = decode_name(attr.key.as_ref(), decoder)?;
        let value = attr.decode_and_unescape_value(decoder)?.into_owned();
        let target = match key.as_str() {
            "timestep" => Some(("timestep", &mut timestep)),
            "group" => Some(("group", &mut group)),
            "part" => Some(("part", &mut part)),
            "file" => Some(("file", &mut file)),
            _ => None,
        };
        if let Some((attribute, slot)) = target
            && slot.replace(value.clone()).is_some()
        {
            return Err(SeriesError::InvalidAttribute {
                element: "DataSet",
                attribute,
                value,
            });
        }
    }

    if let Some(group_val) = group
        && !group_val.is_empty()
    {
        return Err(SeriesError::UnsupportedGroup {
            frame_index,
            group: group_val,
        });
    }

    if let Some(part_val) = part
        && part_val != "0"
    {
        return Err(SeriesError::UnsupportedPart {
            frame_index,
            part: part_val,
        });
    }

    let raw_time = timestep.ok_or(SeriesError::MissingAttribute {
        element: "DataSet",
        attribute: "timestep",
    })?;
    let trimmed_time = raw_time.trim();
    if trimmed_time.is_empty() {
        return Err(SeriesError::InvalidTimestep {
            frame_index,
            value: raw_time,
        });
    }
    let time = trimmed_time
        .parse::<f64>()
        .ok()
        .filter(|t| t.is_finite())
        .ok_or(SeriesError::InvalidTimestep {
            frame_index,
            value: raw_time,
        })?;

    let raw_file = file.ok_or(SeriesError::MissingAttribute {
        element: "DataSet",
        attribute: "file",
    })?;
    validate_relative_vtu_path(&raw_file, frame_index)?;

    Ok(PvdEntry {
        time,
        file: raw_file,
    })
}

pub(crate) fn validate_relative_vtu_path(raw: &str, frame_index: usize) -> Result<(), SeriesError> {
    if raw.trim().is_empty() {
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: raw.to_string(),
            reason: "file attribute must not be empty",
        });
    }
    if raw != raw.trim() {
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: raw.to_string(),
            reason: "file attribute must not contain leading or trailing whitespace",
        });
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: raw.to_string(),
            reason: "file attribute contains control characters",
        });
    }
    if raw.contains("://") {
        return Err(SeriesError::UnsupportedUriScheme {
            frame_index,
            value: raw.to_string(),
        });
    }
    if let Some(colon_idx) = raw.find(':') {
        let prefix = &raw[..colon_idx];
        if prefix.len() == 1 && prefix.as_bytes()[0].is_ascii_alphabetic() {
            return Err(SeriesError::AbsolutePathNotAllowed {
                frame_index,
                value: raw.to_string(),
            });
        }
        let looks_like_scheme = !prefix.is_empty()
            && prefix.as_bytes()[0].is_ascii_alphabetic()
            && prefix
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
        if looks_like_scheme {
            return Err(SeriesError::UnsupportedUriScheme {
                frame_index,
                value: raw.to_string(),
            });
        }
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: raw.to_string(),
            reason: "file attribute must not contain ':'",
        });
    }

    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(SeriesError::AbsolutePathNotAllowed {
            frame_index,
            value: raw.to_string(),
        });
    }
    if raw.split(['/', '\\']).any(|segment| segment == "..") {
        return Err(SeriesError::ParentTraversalNotAllowed {
            frame_index,
            value: raw.to_string(),
        });
    }
    if raw.contains('\\') {
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: raw.to_string(),
            reason: "use POSIX forward slashes for relative frame paths",
        });
    }

    let path = Path::new(raw);
    if path.is_absolute() {
        return Err(SeriesError::AbsolutePathNotAllowed {
            frame_index,
            value: raw.to_string(),
        });
    }
    let mut has_normal = false;
    for component in path.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            Component::CurDir => {}
            Component::ParentDir => {
                return Err(SeriesError::ParentTraversalNotAllowed {
                    frame_index,
                    value: raw.to_string(),
                });
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(SeriesError::AbsolutePathNotAllowed {
                    frame_index,
                    value: raw.to_string(),
                });
            }
        }
    }
    if !has_normal {
        return Err(SeriesError::InvalidFileAttribute {
            frame_index,
            value: raw.to_string(),
            reason: "file attribute must identify a .vtu file",
        });
    }

    let is_vtu = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vtu"));
    if !is_vtu {
        return Err(SeriesError::UnsupportedFrameExtension {
            frame_index,
            file: raw.to_string(),
        });
    }

    Ok(())
}

fn validate_frames(frames: &[Frame]) -> Result<(), SeriesError> {
    let Some(first) = frames.first() else {
        return Err(SeriesError::EmptyCollection);
    };

    if !first.time.is_finite() {
        return Err(SeriesError::InvalidTimestep {
            frame_index: 0,
            value: first.time.to_string(),
        });
    }
    if first.dataset.source_generation == 0 {
        return Err(SeriesError::InvalidSourceGeneration { frame_index: 0 });
    }

    let reference = &first.dataset;
    let reference_fields: HashMap<(Association, &str), (VtkDtype, usize)> = reference
        .fields
        .iter()
        .map(|field| {
            (
                (field.association, field.name.as_str()),
                (field.values.dtype(), field.components),
            )
        })
        .collect();

    let mut previous_time = first.time;
    for (frame_index, frame) in frames.iter().enumerate().skip(1) {
        if !frame.time.is_finite() {
            return Err(SeriesError::InvalidTimestep {
                frame_index,
                value: frame.time.to_string(),
            });
        }
        if frame.time == previous_time {
            return Err(SeriesError::DuplicateTimestep {
                frame_index,
                time: frame.time,
            });
        }
        if frame.time < previous_time {
            return Err(SeriesError::NonAscendingTimestep {
                frame_index,
                previous: previous_time,
                current: frame.time,
            });
        }
        previous_time = frame.time;

        let ds = &frame.dataset;
        if ds.source_generation == 0 {
            return Err(SeriesError::InvalidSourceGeneration { frame_index });
        }
        if ds.schema_version != reference.schema_version {
            return Err(SeriesError::SchemaMismatch {
                frame_index,
                expected: reference.schema_version,
                actual: ds.schema_version,
            });
        }
        if ds.points.len() != reference.points.len() {
            return Err(SeriesError::PointCountMismatch {
                frame_index,
                expected: reference.points.len(),
                actual: ds.points.len(),
            });
        }
        if ds.cells.types != reference.cells.types {
            return Err(SeriesError::TopologyMismatch {
                frame_index,
                reason: "cell types differ",
            });
        }
        if ds.cells.offsets != reference.cells.offsets {
            return Err(SeriesError::TopologyMismatch {
                frame_index,
                reason: "cell offsets differ",
            });
        }
        if ds.cells.connectivity != reference.cells.connectivity {
            return Err(SeriesError::TopologyMismatch {
                frame_index,
                reason: "cell connectivity differs",
            });
        }

        if ds.fields.len() != reference_fields.len() {
            return Err(SeriesError::FieldSchemaMismatch {
                frame_index,
                reason: format!(
                    "field count {} differs from frame 0 field count {}",
                    ds.fields.len(),
                    reference_fields.len()
                ),
            });
        }
        for field in ds.fields.iter() {
            let key = (field.association, field.name.as_str());
            let Some(&(expected_dtype, expected_components)) = reference_fields.get(&key) else {
                return Err(SeriesError::FieldSchemaMismatch {
                    frame_index,
                    reason: format!(
                        "unexpected {:?} field '{}' not present in frame 0",
                        field.association, field.name
                    ),
                });
            };
            if field.values.dtype() != expected_dtype {
                return Err(SeriesError::FieldSchemaMismatch {
                    frame_index,
                    reason: format!(
                        "{:?} field '{}' dtype {:?} differs from frame 0 dtype {:?}",
                        field.association,
                        field.name,
                        field.values.dtype(),
                        expected_dtype
                    ),
                });
            }
            if field.components != expected_components {
                return Err(SeriesError::FieldSchemaMismatch {
                    frame_index,
                    reason: format!(
                        "{:?} field '{}' has {} components, expected {} from frame 0",
                        field.association, field.name, field.components, expected_components
                    ),
                });
            }
        }
    }

    Ok(())
}

fn next_child_element<R: BufRead>(
    xml: &mut Reader<R>,
    buf: &mut Vec<u8>,
    parent: &'static str,
) -> Result<ChildEvent, SeriesError> {
    loop {
        buf.clear();
        match xml.read_event_into(buf)? {
            Event::Comment(_) | Event::PI(_) => {}
            Event::Text(e) => {
                if !xml.decoder().decode(e.as_ref())?.trim().is_empty() {
                    return Err(SeriesError::UnexpectedText { context: parent });
                }
            }
            Event::CData(e) => {
                if !xml.decoder().decode(e.as_ref())?.trim().is_empty() {
                    return Err(SeriesError::UnexpectedText { context: parent });
                }
            }
            Event::GeneralRef(_) => {
                return Err(SeriesError::UnexpectedText { context: parent });
            }
            Event::Start(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Ok(ChildEvent::Tag {
                    name,
                    tag: e.into_owned(),
                    is_empty: false,
                });
            }
            Event::Empty(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                return Ok(ChildEvent::Tag {
                    name,
                    tag: e.into_owned(),
                    is_empty: true,
                });
            }
            Event::End(e) => {
                let name = decode_name(e.name().as_ref(), xml.decoder())?;
                if name == parent {
                    return Ok(ChildEvent::End);
                }
                return Err(SeriesError::UnexpectedElement {
                    element: name,
                    context: parent,
                });
            }
            Event::Eof => return Err(SeriesError::UnexpectedEof { context: parent }),
            Event::Decl(_) | Event::DocType(_) => {
                return Err(SeriesError::UnexpectedElement {
                    element: "declaration".to_string(),
                    context: parent,
                });
            }
        }
    }
}

fn decode_name(bytes: &[u8], decoder: Decoder) -> Result<String, SeriesError> {
    Ok(decoder.decode(bytes)?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::{CellBlock, Field, NumericBuffer};

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(label: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "isogaze_vtk_series_{}_{}_{}",
            std::process::id(),
            label,
            id
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    fn fixture_pvd_path() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/phase-02/time-series/f-time.pvd")
    }

    #[test]
    fn reads_f_time_series_and_computes_exact_pressure_history() {
        let series = read_vtu_series(fixture_pvd_path()).expect("F-TIME PVD should load");
        assert_eq!(series.len(), 3);
        assert_eq!(series.times(), vec![0.0, 0.5, 2.0]);
        assert_eq!(series.frames[0].dataset.source_generation, 1);
        assert_eq!(series.frames[1].dataset.source_generation, 2);
        assert_eq!(series.frames[2].dataset.source_generation, 3);

        let center = series
            .probe_pressure_history([0.5, 0.5, 0.5])
            .expect("center probe history should succeed");
        assert_eq!(center.field_name, "pressure");
        assert_eq!(center.source_association, Association::Point);
        assert_eq!(center.source_dtype, VtkDtype::Float64);
        assert_eq!(center.times(), vec![0.0, 0.5, 2.0]);
        let expected_center = [130.0, 135.0, 145.0];
        for (actual, expected) in center.values().into_iter().zip(expected_center) {
            assert!((actual - expected).abs() <= 1e-12);
        }
        assert_eq!(
            center
                .samples
                .iter()
                .map(|s| s.source_generation)
                .collect::<Vec<_>>(),
            vec![1, 2, 3]
        );

        let interior = series
            .probe_pressure_history([0.25, 0.5, 0.75])
            .expect("interior probe history should succeed");
        let expected_interior = [137.5, 142.5, 152.5];
        for (actual, expected) in interior.values().into_iter().zip(expected_interior) {
            assert!((actual - expected).abs() <= 1e-12);
        }
    }

    #[test]
    fn rejects_ordering_duplicate_non_finite_empty_and_unsupported_pvd_attrs() {
        let dir = temp_dir("ordering");
        fs::write(dir.join("a.vtu"), F_CUBE).unwrap();

        let write_pvd = |name: &str, body: &str| {
            let path = dir.join(name);
            fs::write(&path, body).unwrap();
            path
        };

        let dup = write_pvd(
            "dup.pvd",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection>
    <DataSet timestep="0.5" group="" part="0" file="a.vtu"/>
    <DataSet timestep="0.5" group="" part="0" file="a.vtu"/>
  </Collection>
</VTKFile>"#,
        );
        assert!(matches!(
            read_vtu_series(&dup),
            Err(SeriesError::DuplicateTimestep {
                frame_index: 1,
                time
            }) if time == 0.5
        ));

        let desc = write_pvd(
            "desc.pvd",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection>
    <DataSet timestep="1.0" group="" part="0" file="a.vtu"/>
    <DataSet timestep="0.5" group="" part="0" file="a.vtu"/>
  </Collection>
</VTKFile>"#,
        );
        assert!(matches!(
            read_vtu_series(&desc),
            Err(SeriesError::NonAscendingTimestep {
                frame_index: 1,
                previous,
                current
            }) if previous == 1.0 && current == 0.5
        ));

        let nan_time = write_pvd(
            "nan.pvd",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection>
    <DataSet timestep="NaN" group="" part="0" file="a.vtu"/>
  </Collection>
</VTKFile>"#,
        );
        assert!(matches!(
            read_vtu_series(&nan_time),
            Err(SeriesError::InvalidTimestep { frame_index: 0, .. })
        ));

        let empty = write_pvd(
            "empty.pvd",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection/>
</VTKFile>"#,
        );
        assert!(matches!(
            read_vtu_series(&empty),
            Err(SeriesError::EmptyCollection)
        ));

        let non_empty_group = write_pvd(
            "group.pvd",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection>
    <DataSet timestep="0.0" group="fluid" part="0" file="a.vtu"/>
  </Collection>
</VTKFile>"#,
        );
        assert!(matches!(
            read_vtu_series(&non_empty_group),
            Err(SeriesError::UnsupportedGroup { frame_index: 0, .. })
        ));

        let bad_part = write_pvd(
            "part.pvd",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection>
    <DataSet timestep="0.0" group="" part="1" file="a.vtu"/>
  </Collection>
</VTKFile>"#,
        );
        assert!(matches!(
            read_vtu_series(&bad_part),
            Err(SeriesError::UnsupportedPart { frame_index: 0, .. })
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_unsafe_invalid_and_missing_file_references() {
        let dir = temp_dir("paths");

        let check_file_attr = |name: &str, file_attr: &str| {
            let pvd = dir.join(name);
            let xml = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection>
    <DataSet timestep="0.0" group="" part="0" file="{file_attr}"/>
  </Collection>
</VTKFile>"#
            );
            fs::write(&pvd, xml).unwrap();
            read_vtu_series(&pvd)
        };

        assert!(matches!(
            check_file_attr("abs.pvd", "/tmp/evil.vtu"),
            Err(SeriesError::AbsolutePathNotAllowed { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("win_abs.pvd", "C:/evil.vtu"),
            Err(SeriesError::AbsolutePathNotAllowed { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("uri_http.pvd", "https://example.com/a.vtu"),
            Err(SeriesError::UnsupportedUriScheme { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("uri_file.pvd", "file:a.vtu"),
            Err(SeriesError::UnsupportedUriScheme { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("parent.pvd", "../f-cube.vtu"),
            Err(SeriesError::ParentTraversalNotAllowed { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("ext.pvd", "mesh.vtp"),
            Err(SeriesError::UnsupportedFrameExtension { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("empty_file.pvd", ""),
            Err(SeriesError::InvalidFileAttribute { frame_index: 0, .. })
        ));
        assert!(matches!(
            check_file_attr("missing.pvd", "does_not_exist.vtu"),
            Err(SeriesError::MissingFrameFile { frame_index: 0, .. })
        ));

        let doctype_pvd = dir.join("doctype.pvd");
        fs::write(
            &doctype_pvd,
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE VTKFile>
<VTKFile type="Collection" version="0.1" byte_order="LittleEndian">
  <Collection/>
</VTKFile>"#,
        )
        .unwrap();
        assert!(matches!(
            read_vtu_series(&doctype_pvd),
            Err(SeriesError::UnexpectedElement { .. })
        ));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enforces_cross_frame_schema_and_topology_while_allowing_moving_geometry() {
        let base = crate::vtk_xml::parse_vtu_ascii(F_CUBE, 1).unwrap();

        // Moving geometry (shifted +0.1 in x) with identical topology and field schema is allowed.
        let shifted_points: Vec<[f64; 3]> = base
            .points
            .iter()
            .map(|&[x, y, z]| [x + 0.1, y, z])
            .collect();
        let moved =
            Dataset::new(2, shifted_points, base.cells.clone(), base.fields.to_vec()).unwrap();
        let moving_series = TimeSeries::new(vec![
            Frame {
                time: 0.0,
                dataset: base.clone(),
            },
            Frame {
                time: 1.0,
                dataset: moved,
            },
        ])
        .expect("moving geometry with unchanged topology and schema should be allowed");
        let moved_probe = moving_series
            .probe_pressure_history([0.5, 0.5, 0.5])
            .expect("probe inside overlap of original and shifted cube should succeed");
        assert!((moved_probe.samples[0].value - 135.0).abs() <= 1e-12);
        // On frame 1, x=0.5 has parametric u = (0.5 - 0.1) / 1.0 = 0.4 => 100 + 10*0.4 + 20*0.5 + 40*0.5 = 134.0
        assert!((moved_probe.samples[1].value - 134.0).abs() <= 1e-12);

        // Field dtype mismatch (Float64 -> Float32 on pressure)
        let mut wrong_dtype_fields = base.fields.to_vec();
        wrong_dtype_fields[0] = Field {
            name: "pressure".to_string(),
            association: Association::Point,
            components: 1,
            values: NumericBuffer::F32(
                vec![100.0, 110.0, 130.0, 120.0, 140.0, 150.0, 170.0, 160.0].into(),
            ),
        };
        let wrong_dtype = Dataset::new(
            2,
            base.points.to_vec(),
            base.cells.clone(),
            wrong_dtype_fields,
        )
        .unwrap();
        assert!(matches!(
            TimeSeries::new(vec![
                Frame {
                    time: 0.0,
                    dataset: base.clone(),
                },
                Frame {
                    time: 1.0,
                    dataset: wrong_dtype,
                },
            ]),
            Err(SeriesError::FieldSchemaMismatch { frame_index: 1, .. })
        ));

        // Missing field in frame 1
        let fewer_fields = Dataset::new(
            2,
            base.points.to_vec(),
            base.cells.clone(),
            base.fields[1..].to_vec(),
        )
        .unwrap();
        assert!(matches!(
            TimeSeries::new(vec![
                Frame {
                    time: 0.0,
                    dataset: base.clone(),
                },
                Frame {
                    time: 1.0,
                    dataset: fewer_fields,
                },
            ]),
            Err(SeriesError::FieldSchemaMismatch { frame_index: 1, .. })
        ));

        // Topology mismatch (different connectivity order)
        let reordered_cells = CellBlock {
            types: vec![12].into(),
            offsets: vec![8].into(),
            connectivity: vec![4, 5, 6, 7, 0, 1, 2, 3].into(),
        };
        let wrong_topo = Dataset::new(
            2,
            base.points.to_vec(),
            reordered_cells,
            base.fields.to_vec(),
        )
        .unwrap();
        assert!(matches!(
            TimeSeries::new(vec![
                Frame {
                    time: 0.0,
                    dataset: base.clone(),
                },
                Frame {
                    time: 1.0,
                    dataset: wrong_topo,
                },
            ]),
            Err(SeriesError::TopologyMismatch { frame_index: 1, .. })
        ));

        // Point count mismatch
        let tetra = Dataset::new(
            2,
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            CellBlock {
                types: vec![10].into(),
                offsets: vec![4].into(),
                connectivity: vec![0, 1, 2, 3].into(),
            },
            vec![],
        )
        .unwrap();
        assert!(matches!(
            TimeSeries::new(vec![
                Frame {
                    time: 0.0,
                    dataset: base,
                },
                Frame {
                    time: 1.0,
                    dataset: tetra,
                },
            ]),
            Err(SeriesError::PointCountMismatch {
                frame_index: 1,
                expected: 8,
                actual: 4,
            })
        ));
    }

    #[test]
    fn probe_history_reports_typed_errors_for_missing_field_non_scalar_outside_and_non_hex() {
        let series = read_vtu_series(fixture_pvd_path()).unwrap();

        assert!(matches!(
            series.probe_point_scalar_history("missing", [0.5, 0.5, 0.5]),
            Err(SeriesError::Operator {
                frame_index: 0,
                source: OperatorError::MissingField {
                    association: Association::Point,
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            series.probe_point_scalar_history("grad_pressure", [0.5, 0.5, 0.5]),
            Err(SeriesError::Operator {
                frame_index: 0,
                source: OperatorError::NonScalarField {
                    association: Association::Point,
                    components: 3,
                    ..
                },
                ..
            })
        ));
        assert!(matches!(
            series.probe_pressure_history([1.25, 0.5, 0.5]),
            Err(SeriesError::Operator {
                frame_index: 0,
                source: OperatorError::PointOutsideDomain { .. },
                ..
            })
        ));

        // Unsupported geometry (tetrahedron)
        let tetra = Dataset::new(
            1,
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            CellBlock {
                types: vec![10].into(),
                offsets: vec![4].into(),
                connectivity: vec![0, 1, 2, 3].into(),
            },
            vec![Field {
                name: "pressure".to_string(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(vec![1.0, 2.0, 3.0, 4.0].into()),
            }],
        )
        .unwrap();
        let tetra_series = TimeSeries::new(vec![Frame {
            time: 0.0,
            dataset: tetra,
        }])
        .unwrap();
        assert!(matches!(
            tetra_series.probe_pressure_history([0.2, 0.2, 0.2]),
            Err(SeriesError::Operator {
                frame_index: 0,
                source: OperatorError::UnsupportedCellType {
                    cell_index: 0,
                    cell_type: 10,
                },
                ..
            })
        ));

        // Manually constructed invalid (non-ascending) TimeSeries is still rejected on probe
        let bad_manual = TimeSeries {
            frames: vec![series.frames[1].clone(), series.frames[0].clone()],
        };
        assert!(matches!(
            bad_manual.probe_pressure_history([0.5, 0.5, 0.5]),
            Err(SeriesError::NonAscendingTimestep { frame_index: 1, .. })
        ));
    }
}
