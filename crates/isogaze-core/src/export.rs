//! Exact CSV and figure (true vector SVG and exact-DPI PNG) exports with staged atomic commit,
//! SHA-256 verification, provenance metadata, and cancellation safety.
//!
//! # Contract
//! - Exact exports refuse `QualityMode::Preview` outputs (`ExportError::PreviewSubstitutionForbidden`)
//!   so preview approximations can never satisfy exact export demands (B14).
//! - Every export writes to a sibling temporary file, verifies its byte length, SHA-256 checksum,
//!   and format header, checks cancellation right before `fs::rename`, and cleans up the staging
//!   file on any error or cancellation so prior destination files stay byte-for-byte intact (B09).
//! - CSV tables emit full exact samples in IEEE-754 round-trip decimal format independently of any
//!   UI chart decimation.
//! - PNG figures write valid RFC 1950 zlib stored-block `IDAT`, exact `pHYs` DPI metadata, and
//!   `tEXt` provenance chunks with zero external crate dependencies.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use thiserror::Error;

use crate::{
    Association, SCHEMA_VERSION,
    execution::ExecutionOutput,
    graph::{CancellationToken, NodeId},
    operators::SliceResult,
    project::{PreviewProject, QualityMode, sha256_bytes, sha256_file},
    workflow::WorkflowOutputs,
};

mod chart;
pub use chart::{ChartExport, ChartFormat, export_chart};

static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);

/// Export destination overwrite contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverwritePolicy {
    FailIfExists,
    Overwrite,
}

/// Supported exact Phase 03 export formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    HistoryCsv,
    SliceCsv,
    HistorySvg,
    HistoryPng,
    ChartCsv,
    ChartSvg,
    ChartPng,
}

impl ExportFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HistoryCsv => "csv-history",
            Self::SliceCsv => "csv-slice",
            Self::HistorySvg => "svg-figure",
            Self::HistoryPng => "png-figure",
            Self::ChartCsv => "csv-chart",
            Self::ChartSvg => "svg-chart",
            Self::ChartPng => "png-chart",
        }
    }
}

/// Configuration for exact figure exports (SVG and PNG).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureSpec {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub background_rgb: [u8; 3],
    pub title: String,
    pub x_label: String,
    pub y_label: String,
}

impl FigureSpec {
    pub fn default_history(field: &str) -> Self {
        Self {
            width: 800,
            height: 480,
            dpi: 150,
            background_rgb: [255, 255, 255],
            title: format!("Physical-Time History: {field}"),
            x_label: "Physical Time t".to_string(),
            y_label: field.to_string(),
        }
    }

    pub fn validate(&self) -> Result<(), ExportError> {
        if self.width < 64 || self.height < 64 || self.width > 8192 || self.height > 8192 {
            return Err(ExportError::InvalidFigureSpec {
                reason: format!(
                    "figure dimensions {}x{} must be within 64..=8192",
                    self.width, self.height
                ),
            });
        }
        if self.dpi < 72 || self.dpi > 1200 {
            return Err(ExportError::InvalidFigureSpec {
                reason: format!("figure DPI {} must be within 72..=1200", self.dpi),
            });
        }
        Ok(())
    }
}

/// Complete provenance record returned alongside every committed export artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportProvenance {
    pub software_version: String,
    pub schema_version: u32,
    pub source_path: String,
    pub source_sha256: String,
    pub revision: u64,
    pub graph_signature: u64,
    pub field: String,
    pub association: &'static str,
    pub dtype: String,
    pub precision: &'static str,
    pub backend: &'static str,
    pub requested_quality: &'static str,
    pub effective_quality: &'static str,
    pub resolution: Option<[u32; 2]>,
    pub dpi: Option<u32>,
    pub sample_count: usize,
    pub warnings: Vec<String>,
}

/// Verified committed export artifact metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportArtifact {
    pub path: PathBuf,
    pub format: ExportFormat,
    pub bytes: usize,
    pub sha256: String,
    pub provenance: ExportProvenance,
}

/// Typed errors returned by exact export operations.
#[derive(Debug, Error)]
pub enum ExportError {
    #[error("exact export refuses preview-quality outputs; recompute with QualityMode::Exact")]
    PreviewSubstitutionForbidden,
    #[error("export destination already exists and overwrite is disabled: {path}")]
    DestinationExists { path: PathBuf },
    #[error("invalid figure specification: {reason}")]
    InvalidFigureSpec { reason: String },
    #[error("export has no data rows to write for '{kind}'")]
    EmptyData { kind: &'static str },
    #[error("multiple non-empty slices are available (nodes {nodes:?}). Select a slice node.")]
    AmbiguousSlice { nodes: Vec<u64> },
    #[error("node {node} has no non-empty exact slice to export")]
    SliceUnavailable { node: u64 },
    #[error("export cancelled before commit; destination left unchanged")]
    Cancelled,
    #[error("staged export verification failed for {path}: {reason}")]
    VerificationFailed { path: PathBuf, reason: String },
    #[error("I/O error writing export {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Exports the exact physical-time scalar history as CSV (all samples, zero decimation).
pub fn export_history_csv(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    dest: impl AsRef<Path>,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    ensure_exact(outputs)?;
    if outputs.history.samples.is_empty() {
        return Err(ExportError::EmptyData { kind: "history" });
    }
    let bytes = render_history_csv(outputs);
    let provenance = build_provenance(
        outputs,
        project,
        source_sha256,
        &outputs.history.field_name,
        outputs.history.source_association,
        format!("{:?}", outputs.history.source_dtype),
        None,
        None,
        outputs.history.samples.len(),
    );
    stage_verify_and_commit(
        dest.as_ref(),
        ExportFormat::HistoryCsv,
        &bytes,
        provenance,
        overwrite,
        cancellation,
    )
}

/// Exports all exact slice polygon vertices and interpolated scalar values as CSV (zero decimation).
pub fn export_slice_csv(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    dest: impl AsRef<Path>,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    export_slice_csv_for_node(
        outputs,
        project,
        source_sha256,
        None,
        dest,
        overwrite,
        cancellation,
    )
}

pub fn slice_for_export(
    outputs: &WorkflowOutputs,
    node: Option<NodeId>,
) -> Result<&SliceResult, ExportError> {
    ensure_exact(outputs)?;
    let mut slices = outputs
        .slice
        .iter()
        .map(|slice| (NodeId(3), &**slice))
        .chain(
            outputs
                .filters
                .iter()
                .filter_map(|(&id, output)| match output {
                    ExecutionOutput::Slice(slice) => Some((id, &**slice)),
                    _ => None,
                }),
        )
        .filter(|(_, slice)| !slice.polygons.is_empty());
    if let Some(node) = node {
        return slices
            .find(|(id, _)| *id == node)
            .map(|(_, slice)| slice)
            .ok_or(ExportError::SliceUnavailable { node: node.0 });
    }
    let (first_id, slice) = slices
        .next()
        .ok_or(ExportError::EmptyData { kind: "slice" })?;
    if let Some((second_id, _)) = slices.next() {
        return Err(ExportError::AmbiguousSlice {
            nodes: [first_id.0, second_id.0]
                .into_iter()
                .chain(slices.map(|(id, _)| id.0))
                .collect(),
        });
    }
    Ok(slice)
}

pub fn export_slice_csv_for_node(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    node: Option<NodeId>,
    dest: impl AsRef<Path>,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    let slice = slice_for_export(outputs, node)?;
    let bytes = render_slice_csv(slice);
    let provenance = build_provenance(
        outputs,
        project,
        source_sha256,
        &slice.field_name,
        slice.source_association,
        format!("{:?}", slice.source_dtype),
        None,
        None,
        slice.points.len(),
    );
    stage_verify_and_commit(
        dest.as_ref(),
        ExportFormat::SliceCsv,
        &bytes,
        provenance,
        overwrite,
        cancellation,
    )
}

/// Exports a true vector SVG 1.1 figure of the exact physical-time pressure/scalar history.
pub fn export_history_svg(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    spec: &FigureSpec,
    dest: impl AsRef<Path>,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    ensure_exact(outputs)?;
    spec.validate()?;
    if outputs.history.samples.is_empty() {
        return Err(ExportError::EmptyData { kind: "history" });
    }
    let bytes = render_history_svg(outputs, project, spec).into_bytes();
    let provenance = build_provenance(
        outputs,
        project,
        source_sha256,
        &outputs.history.field_name,
        outputs.history.source_association,
        format!("{:?}", outputs.history.source_dtype),
        Some([spec.width, spec.height]),
        Some(spec.dpi),
        outputs.history.samples.len(),
    );
    stage_verify_and_commit(
        dest.as_ref(),
        ExportFormat::HistorySvg,
        &bytes,
        provenance,
        overwrite,
        cancellation,
    )
}

/// Exports a standards-compliant exact PNG figure of the physical-time history with requested
/// pixel dimensions, `pHYs` DPI metadata, background color, and `tEXt` provenance chunks.
pub fn export_history_png(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    spec: &FigureSpec,
    dest: impl AsRef<Path>,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    ensure_exact(outputs)?;
    spec.validate()?;
    if outputs.history.samples.is_empty() {
        return Err(ExportError::EmptyData { kind: "history" });
    }
    let provenance = build_provenance(
        outputs,
        project,
        source_sha256,
        &outputs.history.field_name,
        outputs.history.source_association,
        format!("{:?}", outputs.history.source_dtype),
        Some([spec.width, spec.height]),
        Some(spec.dpi),
        outputs.history.samples.len(),
    );
    let bytes = render_history_png(outputs, spec, &provenance);
    stage_verify_and_commit(
        dest.as_ref(),
        ExportFormat::HistoryPng,
        &bytes,
        provenance,
        overwrite,
        cancellation,
    )
}

fn ensure_exact(outputs: &WorkflowOutputs) -> Result<(), ExportError> {
    if outputs.quality != QualityMode::Exact {
        return Err(ExportError::PreviewSubstitutionForbidden);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_provenance(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    source_sha256: &str,
    field: &str,
    association: Association,
    dtype: String,
    resolution: Option<[u32; 2]>,
    dpi: Option<u32>,
    sample_count: usize,
) -> ExportProvenance {
    ExportProvenance {
        software_version: env!("CARGO_PKG_VERSION").to_string(),
        schema_version: SCHEMA_VERSION,
        source_path: project.source_path.clone(),
        source_sha256: source_sha256.to_string(),
        revision: outputs.revision,
        graph_signature: outputs.graph_signature,
        field: field.to_string(),
        association: match association {
            Association::Point => "point",
            Association::Cell => "cell",
        },
        dtype,
        precision: "float64",
        backend: "isogaze-core-cpu-exact",
        requested_quality: "exact",
        effective_quality: outputs.quality.as_str(),
        resolution,
        dpi,
        sample_count,
        warnings: Vec::new(),
    }
}

fn stage_verify_and_commit(
    dest: &Path,
    format: ExportFormat,
    bytes: &[u8],
    provenance: ExportProvenance,
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
) -> Result<ExportArtifact, ExportError> {
    let sha256 = commit_file(dest, bytes, overwrite, cancellation, |bytes| {
        verify_format_header(format, bytes)
    })?;
    Ok(ExportArtifact {
        path: dest.to_path_buf(),
        format,
        bytes: bytes.len(),
        sha256,
        provenance,
    })
}

pub fn commit_file(
    dest: &Path,
    bytes: &[u8],
    overwrite: OverwritePolicy,
    cancellation: &CancellationToken,
    verify: impl FnOnce(&[u8]) -> Result<(), String>,
) -> Result<String, ExportError> {
    if cancellation.is_cancelled() {
        return Err(ExportError::Cancelled);
    }
    if overwrite == OverwritePolicy::FailIfExists && dest.exists() {
        return Err(ExportError::DestinationExists {
            path: dest.to_path_buf(),
        });
    }
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        fs::create_dir_all(parent).map_err(|source| ExportError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let expected_sha256 = sha256_bytes(bytes);
    let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
    let file_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("export");
    let temp_path = parent.join(format!(
        ".{file_name}.isogaze.stage.{}.{seq}",
        std::process::id()
    ));

    let write_res = (|| -> Result<(), std::io::Error> {
        let mut file = File::create(&temp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(source) = write_res {
        let _ = fs::remove_file(&temp_path);
        return Err(ExportError::Io {
            path: temp_path,
            source,
        });
    }

    // Verify staged file integrity before atomic commit.
    let staged_meta = match fs::metadata(&temp_path) {
        Ok(m) => m,
        Err(source) => {
            let _ = fs::remove_file(&temp_path);
            return Err(ExportError::Io {
                path: temp_path,
                source,
            });
        }
    };
    if staged_meta.len() as usize != bytes.len() {
        let _ = fs::remove_file(&temp_path);
        return Err(ExportError::VerificationFailed {
            path: dest.to_path_buf(),
            reason: format!(
                "staged byte length {} != expected {}",
                staged_meta.len(),
                bytes.len()
            ),
        });
    }
    let observed_sha256 = match sha256_file(&temp_path) {
        Ok(digest) => digest,
        Err(source) => {
            let _ = fs::remove_file(&temp_path);
            return Err(ExportError::Io {
                path: temp_path,
                source,
            });
        }
    };
    if observed_sha256 != expected_sha256 {
        let _ = fs::remove_file(&temp_path);
        return Err(ExportError::VerificationFailed {
            path: dest.to_path_buf(),
            reason: "staged SHA-256 digest mismatch".to_string(),
        });
    }
    if let Err(reason) = verify(bytes) {
        let _ = fs::remove_file(&temp_path);
        return Err(ExportError::VerificationFailed {
            path: dest.to_path_buf(),
            reason,
        });
    }

    // Final cancellation boundary immediately prior to atomic commit.
    if cancellation.is_cancelled() {
        let _ = fs::remove_file(&temp_path);
        return Err(ExportError::Cancelled);
    }

    if let Err(source) = fs::rename(&temp_path, dest) {
        let _ = fs::remove_file(&temp_path);
        return Err(ExportError::Io {
            path: dest.to_path_buf(),
            source,
        });
    }

    Ok(expected_sha256)
}

fn verify_format_header(format: ExportFormat, bytes: &[u8]) -> Result<(), String> {
    match format {
        ExportFormat::HistoryCsv => {
            if !bytes.starts_with(b"time,source_generation,value,") {
                return Err("missing expected history CSV header".to_string());
            }
        }
        ExportFormat::SliceCsv => {
            if !bytes.starts_with(b"polygon_index,cell_index,vertex_index,") {
                return Err("missing expected slice CSV header".to_string());
            }
        }
        ExportFormat::ChartCsv => {
            if !bytes.starts_with(b"series,x,y,bar_width,") {
                return Err("missing expected chart CSV header".to_string());
            }
        }
        ExportFormat::HistorySvg | ExportFormat::ChartSvg => {
            if !bytes.starts_with(b"<?xml") || !bytes.windows(4).any(|w| w == b"<svg") {
                return Err("missing expected XML/SVG header".to_string());
            }
        }
        ExportFormat::HistoryPng | ExportFormat::ChartPng => {
            const PNG_SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
            if !bytes.starts_with(&PNG_SIG) {
                return Err("missing PNG signature".to_string());
            }
        }
    }
    Ok(())
}

fn render_history_csv(outputs: &WorkflowOutputs) -> Vec<u8> {
    let mut csv = String::from("time,source_generation,value,field,association,dtype,x,y,z\n");
    let assoc = match outputs.history.source_association {
        Association::Point => "point",
        Association::Cell => "cell",
    };
    let field = csv_escape(&outputs.history.field_name);
    let dtype = format!("{:?}", outputs.history.source_dtype);
    let [x, y, z] = outputs.history.point;
    for sample in &outputs.history.samples {
        let _ = writeln!(
            csv,
            "{},{},{},{},{},{},{},{},{}",
            fmt_csv_f64(sample.time),
            sample.source_generation,
            fmt_csv_f64(sample.value),
            field,
            assoc,
            dtype,
            fmt_csv_f64(x),
            fmt_csv_f64(y),
            fmt_csv_f64(z),
        );
    }
    csv.into_bytes()
}

fn render_slice_csv(slice: &SliceResult) -> Vec<u8> {
    let mut csv =
        String::from("polygon_index,cell_index,vertex_index,x,y,z,value,field,association,dtype\n");
    let field = csv_escape(&slice.field_name);
    let (assoc, dtype) = if slice.field_name.is_empty() {
        ("", String::new())
    } else {
        let assoc = match slice.source_association {
            Association::Point => "point",
            Association::Cell => "cell",
        };
        (assoc, format!("{:?}", slice.source_dtype))
    };
    for (poly_idx, poly) in slice.polygons.iter().enumerate() {
        for (v_idx, pt) in poly.points.iter().enumerate() {
            let value = poly
                .values
                .get(v_idx)
                .copied()
                .map_or_else(String::new, fmt_csv_f64);
            let _ = writeln!(
                csv,
                "{},{},{},{},{},{},{},{},{},{}",
                poly_idx,
                poly.cell_index,
                v_idx,
                fmt_csv_f64(pt[0]),
                fmt_csv_f64(pt[1]),
                fmt_csv_f64(pt[2]),
                value,
                field,
                assoc,
                dtype,
            );
        }
    }
    csv.into_bytes()
}

fn fmt_csv_f64(value: f64) -> String {
    if value.is_nan() {
        "NaN".to_string()
    } else if value == f64::INFINITY {
        "Inf".to_string()
    } else if value == f64::NEG_INFINITY {
        "-Inf".to_string()
    } else if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

fn csv_escape(raw: &str) -> String {
    if raw.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", raw.replace('"', "\"\""))
    } else {
        raw.to_string()
    }
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

struct PlotBounds {
    t_min: f64,
    t_max: f64,
    v_min: f64,
    v_max: f64,
}

fn compute_plot_bounds(outputs: &WorkflowOutputs) -> PlotBounds {
    let (mut t_min, mut t_max) = outputs.history.time_span().unwrap_or((0.0, 1.0));
    if (t_max - t_min).abs() <= 1e-12 {
        t_min -= 0.5;
        t_max += 0.5;
    }
    let (mut v_min, mut v_max) = outputs.history.value_range().unwrap_or((0.0, 1.0));
    let span = v_max - v_min;
    if span.abs() <= 1e-12 {
        let pad = v_min.abs().max(1.0) * 0.1;
        v_min -= pad;
        v_max += pad;
    } else {
        let pad = span * 0.1;
        v_min -= pad;
        v_max += pad;
    }
    PlotBounds {
        t_min,
        t_max,
        v_min,
        v_max,
    }
}

fn render_history_svg(
    outputs: &WorkflowOutputs,
    project: &PreviewProject,
    spec: &FigureSpec,
) -> String {
    let w = spec.width as f64;
    let h = spec.height as f64;
    let ml = 76.0_f64;
    let mr = 32.0_f64;
    let mt = 52.0_f64;
    let mb = 68.0_f64;
    let pw = (w - ml - mr).max(16.0);
    let ph = (h - mt - mb).max(16.0);
    let pb = compute_plot_bounds(outputs);

    let map_x = |t: f64| ml + ((t - pb.t_min) / (pb.t_max - pb.t_min)) * pw;
    let map_y = |v: f64| mt + ph - ((v - pb.v_min) / (pb.v_max - pb.v_min)) * ph;

    let [bg_r, bg_g, bg_b] = spec.background_rgb;
    let mut svg = String::new();
    let _ = writeln!(svg, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
        spec.width, spec.height, spec.width, spec.height
    );
    let _ = writeln!(svg, "  <title>{}</title>", xml_escape(&spec.title));
    let _ = writeln!(
        svg,
        "  <desc>source={} revision={} signature={} quality={} dpi={} probe=({},{},{})</desc>",
        xml_escape(&project.source_path),
        outputs.revision,
        outputs.graph_signature,
        outputs.quality.as_str(),
        spec.dpi,
        fmt_csv_f64(outputs.history.point[0]),
        fmt_csv_f64(outputs.history.point[1]),
        fmt_csv_f64(outputs.history.point[2]),
    );
    let _ = writeln!(
        svg,
        "  <rect x=\"0\" y=\"0\" width=\"{}\" height=\"{}\" fill=\"rgb({bg_r},{bg_g},{bg_b})\"/>",
        spec.width, spec.height
    );

    // Plot frame and 4x4 gridlines.
    for i in 0..=4 {
        let frac = i as f64 / 4.0;
        let gx = ml + frac * pw;
        let gy = mt + ph - frac * ph;
        let t_tick = pb.t_min + frac * (pb.t_max - pb.t_min);
        let v_tick = pb.v_min + frac * (pb.v_max - pb.v_min);
        let _ = writeln!(
            svg,
            "  <line x1=\"{gx:.2}\" y1=\"{mt:.2}\" x2=\"{gx:.2}\" y2=\"{:.2}\" stroke=\"#e2e8f0\" stroke-width=\"1\"/>",
            mt + ph
        );
        let _ = writeln!(
            svg,
            "  <line x1=\"{ml:.2}\" y1=\"{gy:.2}\" x2=\"{:.2}\" y2=\"{gy:.2}\" stroke=\"#e2e8f0\" stroke-width=\"1\"/>",
            ml + pw
        );
        let _ = writeln!(
            svg,
            "  <text x=\"{gx:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"monospace\" font-size=\"11\" fill=\"#334155\">{t_tick:.3}</text>",
            mt + ph + 18.0
        );
        let _ = writeln!(
            svg,
            "  <text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"end\" font-family=\"monospace\" font-size=\"11\" fill=\"#334155\">{v_tick:.3}</text>",
            ml - 8.0,
            gy + 4.0
        );
    }
    let _ = writeln!(
        svg,
        "  <rect x=\"{ml:.2}\" y=\"{mt:.2}\" width=\"{pw:.2}\" height=\"{ph:.2}\" fill=\"none\" stroke=\"#0f172a\" stroke-width=\"1.5\"/>"
    );

    // Data polyline and markers.
    let poly_points: String = outputs
        .history
        .samples
        .iter()
        .map(|s| format!("{:.2},{:.2}", map_x(s.time), map_y(s.value)))
        .collect::<Vec<_>>()
        .join(" ");
    let _ = writeln!(
        svg,
        "  <polyline fill=\"none\" stroke=\"#1d4ed8\" stroke-width=\"2.5\" points=\"{poly_points}\"/>"
    );
    for sample in &outputs.history.samples {
        let cx = map_x(sample.time);
        let cy = map_y(sample.value);
        let _ = writeln!(
            svg,
            "  <circle cx=\"{cx:.2}\" cy=\"{cy:.2}\" r=\"4.5\" fill=\"#1d4ed8\" stroke=\"#ffffff\" stroke-width=\"1.5\"/>"
        );
    }

    // Titles and exact statistics footer.
    let _ = writeln!(
        svg,
        "  <text x=\"{:.2}\" y=\"28\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"15\" font-weight=\"bold\" fill=\"#0f172a\">{}</text>",
        w * 0.5,
        xml_escape(&spec.title)
    );
    let _ = writeln!(
        svg,
        "  <text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"12\" fill=\"#1e293b\">{}</text>",
        ml + pw * 0.5,
        h - 24.0,
        xml_escape(&spec.x_label)
    );
    let _ = writeln!(
        svg,
        "  <text x=\"18\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"sans-serif\" font-size=\"12\" fill=\"#1e293b\" transform=\"rotate(-90 18 {:.2})\">{}</text>",
        mt + ph * 0.5,
        mt + ph * 0.5,
        xml_escape(&spec.y_label)
    );
    let stats_line = format!(
        "quality=exact | rev={} | samples={} | sample_mean={} | time_weighted_mean={}",
        outputs.revision,
        outputs.history.samples.len(),
        outputs
            .history
            .sample_mean()
            .map_or_else(|| "n/a".into(), fmt_csv_f64),
        outputs
            .history
            .time_weighted_mean()
            .map_or_else(|| "n/a".into(), fmt_csv_f64),
    );
    let _ = writeln!(
        svg,
        "  <text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"end\" font-family=\"monospace\" font-size=\"10\" fill=\"#475569\">{}</text>",
        ml + pw,
        h - 8.0,
        xml_escape(&stats_line)
    );
    svg.push_str("</svg>\n");
    svg
}

// Pure-stdlib uncompressed PNG encoder (IHDR + pHYs DPI + tEXt provenance + zlib stored IDAT + IEND).
fn render_history_png(
    outputs: &WorkflowOutputs,
    spec: &FigureSpec,
    provenance: &ExportProvenance,
) -> Vec<u8> {
    let w = spec.width as usize;
    let h = spec.height as usize;
    let mut canvas = RgbCanvas::new(w, h, spec.background_rgb);

    let ml = (w / 10).max(20);
    let mr = (w / 20).max(12);
    let mt = (h / 10).max(16);
    let mb = (h / 8).max(20);
    let pw = w.saturating_sub(ml + mr).max(8);
    let ph = h.saturating_sub(mt + mb).max(8);

    // Gridlines.
    for i in 1..4 {
        let gx = (ml + (pw * i) / 4) as i32;
        let gy = (mt + (ph * i) / 4) as i32;
        canvas.draw_line(gx, mt as i32, gx, (mt + ph) as i32, [226, 232, 240]);
        canvas.draw_line(ml as i32, gy, (ml + pw) as i32, gy, [226, 232, 240]);
    }
    // Axes box.
    let axis = [15, 23, 42];
    canvas.draw_line(ml as i32, mt as i32, (ml + pw) as i32, mt as i32, axis);
    canvas.draw_line(
        ml as i32,
        (mt + ph) as i32,
        (ml + pw) as i32,
        (mt + ph) as i32,
        axis,
    );
    canvas.draw_line(ml as i32, mt as i32, ml as i32, (mt + ph) as i32, axis);
    canvas.draw_line(
        (ml + pw) as i32,
        mt as i32,
        (ml + pw) as i32,
        (mt + ph) as i32,
        axis,
    );

    // Plot curve and sample markers.
    let pb = compute_plot_bounds(outputs);
    let coords: Vec<(i32, i32)> = outputs
        .history
        .samples
        .iter()
        .map(|s| {
            let x = ml as f64 + ((s.time - pb.t_min) / (pb.t_max - pb.t_min)) * pw as f64;
            let y =
                mt as f64 + ph as f64 - ((s.value - pb.v_min) / (pb.v_max - pb.v_min)) * ph as f64;
            (x.round() as i32, y.round() as i32)
        })
        .collect();

    let curve_color = [29, 78, 216];
    for seg in coords.windows(2) {
        canvas.draw_thick_line(seg[0].0, seg[0].1, seg[1].0, seg[1].1, curve_color);
    }
    for &(cx, cy) in &coords {
        canvas.draw_filled_rect(cx - 3, cy - 3, cx + 3, cy + 3, curve_color);
    }

    encode_png(spec.width, spec.height, spec.dpi, &canvas.rgb, provenance)
}

struct RgbCanvas {
    w: usize,
    h: usize,
    rgb: Vec<u8>,
}

impl RgbCanvas {
    fn new(w: usize, h: usize, bg: [u8; 3]) -> Self {
        let mut rgb = vec![0_u8; w * h * 3];
        for pixel in rgb.chunks_exact_mut(3) {
            pixel.copy_from_slice(&bg);
        }
        Self { w, h, rgb }
    }

    fn set_pixel(&mut self, x: i32, y: i32, color: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let idx = (y as usize * self.w + x as usize) * 3;
            self.rgb[idx..idx + 3].copy_from_slice(&color);
        }
    }

    fn draw_filled_rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set_pixel(x, y, color);
            }
        }
    }

    fn draw_thick_line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        for dy in -1..=1 {
            self.draw_line(x0, y0 + dy, x1, y1 + dy, color);
        }
    }

    fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: [u8; 3]) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        loop {
            self.set_pixel(x0, y0, color);
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }
}

pub fn write_rgb_png(
    path: &Path,
    width: u32,
    height: u32,
    rgb: &[u8],
    provenance: &ExportProvenance,
) -> Result<(), ExportError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(3));
    if width == 0 || height == 0 || expected != Some(rgb.len()) {
        return Err(ExportError::InvalidFigureSpec {
            reason: "RGB buffer does not match its dimensions".into(),
        });
    }
    crate::sidecar::write_atomic(path, &encode_png(width, height, 96, rgb, provenance)).map_err(
        |source| ExportError::Io {
            path: path.to_path_buf(),
            source,
        },
    )
}

fn encode_png(
    width: u32,
    height: u32,
    dpi: u32,
    rgb: &[u8],
    provenance: &ExportProvenance,
) -> Vec<u8> {
    encode_png_with_labels(width, height, dpi, rgb, provenance, None)
}

fn encode_png_with_labels(
    width: u32,
    height: u32,
    dpi: u32,
    rgb: &[u8],
    provenance: &ExportProvenance,
    labels: Option<[&str; 3]>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgb.len() + 256);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    // IHDR: width, height, bit_depth=8, color_type=2 (RGB), compression=0, filter=0, interlace=0
    let mut ihdr = [0_u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 2;
    write_png_chunk(&mut out, b"IHDR", &ihdr);

    // pHYs: pixels per meter (unit specifier = 1 -> meter), exact conversion from DPI.
    let ppm = (dpi as f64 / 0.0254).round() as u32;
    let mut phys = [0_u8; 9];
    phys[0..4].copy_from_slice(&ppm.to_be_bytes());
    phys[4..8].copy_from_slice(&ppm.to_be_bytes());
    phys[8] = 1;
    write_png_chunk(&mut out, b"pHYs", &phys);

    // tEXt provenance metadata chunks.
    write_png_text(
        &mut out,
        "Software",
        &format!("isogaze {}", provenance.software_version),
    );
    write_png_text(&mut out, "Isogaze-Quality", provenance.effective_quality);
    write_png_text(
        &mut out,
        "Isogaze-Revision",
        &provenance.revision.to_string(),
    );
    for (key, value) in [
        ("Isogaze-Source-SHA256", provenance.source_sha256.as_str()),
        ("Isogaze-Field", &provenance.field),
        ("Isogaze-Association", provenance.association),
    ] {
        if !value.is_empty() {
            write_png_text(&mut out, key, value);
        }
    }

    if let Some([title, x_label, y_label]) = labels {
        for (key, value) in [("Title", title), ("X axis", x_label), ("Y axis", y_label)] {
            let value: String = value
                .chars()
                .filter(|ch| ch.is_ascii() && !ch.is_control())
                .collect();
            write_png_text(&mut out, key, &value);
        }
    }

    // Build unfiltered PNG scanlines (filter byte 0 + RGB row).
    let row_bytes = width as usize * 3;
    let mut raw = Vec::with_capacity(height as usize * (row_bytes + 1));
    for row in rgb.chunks_exact(row_bytes) {
        raw.push(0);
        raw.extend_from_slice(row);
    }

    // Wrap raw scanlines in RFC 1950 zlib stream with RFC 1951 stored blocks (no compression).
    // ponytail: uncompressed DEFLATE stored blocks avoid pulling a zlib crate; switch if large
    // PNG export size becomes a bottleneck.
    let zlib = zlib_stored(&raw);
    write_png_chunk(&mut out, b"IDAT", &zlib);
    write_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_png_text(out: &mut Vec<u8>, keyword: &str, text: &str) {
    let mut payload = Vec::with_capacity(keyword.len() + 1 + text.len());
    payload.extend_from_slice(keyword.as_bytes());
    payload.push(0);
    let text = text.replace('\0', "");
    if text.is_ascii() {
        payload.extend_from_slice(text.as_bytes());
        write_png_chunk(out, b"tEXt", &payload);
    } else {
        payload.extend_from_slice(&[0; 4]);
        payload.extend_from_slice(text.as_bytes());
        write_png_chunk(out, b"iTXt", &payload);
    }
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(chunk_type);
    crc_input.extend_from_slice(data);
    let crc = crc32_ieee(&crc_input);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn zlib_stored(raw: &[u8]) -> Vec<u8> {
    let max_block = 65_535_usize;
    let blocks = raw.len().div_ceil(max_block).max(1);
    let mut out = Vec::with_capacity(2 + raw.len() + blocks * 5 + 4);
    out.push(0x78); // CMF: deflate, 32K window
    out.push(0x01); // FLG: FCHECK passes ((0x78<<8)|0x01) % 31 == 0

    let mut offset = 0;
    loop {
        let remaining = raw.len() - offset;
        let take = remaining.min(max_block);
        let is_final = offset + take == raw.len();
        out.push(if is_final { 0x01 } else { 0x00 });
        let len = take as u16;
        let nlen = !len;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(&raw[offset..offset + take]);
        offset += take;
        if is_final {
            break;
        }
    }

    let adler = adler32(raw);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let mut s1 = 1_u32;
    let mut s2 = 0_u32;
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
