use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use isogaze_core::{
    Association, Dataset, NumericBuffer,
    adapter::{AdapterConfig, AdapterFormat, AdapterRequest, inspect_adapter, read_adapter},
    admission::{AdmissionError, ProductBudgets, SourceAdmission, SourceEstimate},
    execution::{
        AdmittedExecution, ExecutionOutput, estimate_graph_peak_bytes, execute_graph_admitted,
    },
    export::{ExportProvenance, OverwritePolicy, write_rgb_png},
    filters::{FIRST_FILTER_ID, FilterChain, SavedFilter},
    formats::{
        DECODE_RESERVATION, Format, is_extended_vtu, read_mesh, read_surface_file_admitted,
        write_dataset,
    },
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    project::{PreviewProject, sha256_file},
    resources::Resources,
    vtk_series::SourceGeneration,
    workflow::{open_source_admitted_cancellable, run_project_file_admitted},
};
use isogaze_render::{
    Camera, ColorMap, Painter, PictureRequest, RenderQuality, RenderSnapshot, VectorDisplay,
    ViewStyle,
};
use isogaze_verify::{ReportError, VerificationReport};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{CliError, file_formats, picture_memory::PictureMemory, product_budgets};

pub(super) const PROTOCOL: u32 = 1;
const MAX_LINE: u64 = 256 * 1024;
const MAX_VALUES: usize = 500_000;
const MAX_FILTERS: usize = 64;

#[derive(Deserialize)]
struct Message {
    version: u32,
    id: u64,
    #[serde(flatten)]
    request: Request,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Request {
    Hello,
    FilterSchema,
    Open {
        path: PathBuf,
        #[serde(default)]
        frame: usize,
    },
    Apply {
        generation: u64,
        filters: Vec<SavedFilter>,
    },
    Describe {
        node: u64,
    },
    Array {
        node: u64,
        array: String,
        association: Option<String>,
        #[serde(default)]
        offset: usize,
        limit: Option<usize>,
    },
    SaveData {
        node: u64,
        path: PathBuf,
    },
    SavePicture {
        node: u64,
        path: PathBuf,
        width: u32,
        height: u32,
        background: Option<String>,
    },
    RunProject {
        path: PathBuf,
        #[serde(default)]
        solver: bool,
    },
    ReadReport {
        path: PathBuf,
    },
    Close,
}

struct Opened {
    data: Arc<Dataset>,
    path: PathBuf,
    sha256: Option<String>,
    _admission: SourceAdmission,
}

struct Session {
    budgets: ProductBudgets,
    cancellation: CancellationToken,
    opened: Option<Opened>,
    execution: Option<AdmittedExecution>,
    generation: u64,
}

fn issue(error: impl std::fmt::Display) -> CliError {
    CliError::invalid(error.to_string())
}

pub(super) fn run() -> Result<(), CliError> {
    let mut session = Session {
        budgets: product_budgets()?,
        cancellation: CancellationToken::default(),
        opened: None,
        execution: None,
        generation: 0,
    };
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    let mut line = Vec::new();
    loop {
        line.clear();
        let count = std::io::Read::take(&mut input, MAX_LINE + 1)
            .read_until(b'\n', &mut line)
            .map_err(issue)?;
        if count == 0 {
            return Ok(());
        }
        if count as u64 > MAX_LINE {
            writeln!(output, "{}", json!({"version": PROTOCOL, "id": null, "error": "request exceeds the protocol limit"})).map_err(issue)?;
            return Ok(());
        }
        let (id, result, close) = match serde_json::from_slice::<Message>(&line) {
            Ok(message) if message.version == PROTOCOL => {
                let close = matches!(message.request, Request::Close);
                (Some(message.id), session.dispatch(message.request), close)
            }
            Ok(message) => (
                Some(message.id),
                Err(issue("unsupported scripting protocol version")),
                false,
            ),
            Err(error) => (None, Err(issue(error)), false),
        };
        let reply = match result {
            Ok(result) => json!({"version": PROTOCOL, "id": id, "result": result}),
            Err(error) => {
                json!({"version": PROTOCOL, "id": id, "error": error.message, "code": error.code})
            }
        };
        serde_json::to_writer(&mut output, &reply).map_err(issue)?;
        writeln!(output).map_err(issue)?;
        output.flush().map_err(issue)?;
        if close {
            return Ok(());
        }
    }
}

impl Session {
    fn dispatch(&mut self, request: Request) -> Result<Value, CliError> {
        match request {
            Request::Hello => Ok(json!({"version": PROTOCOL, "max_array_values": MAX_VALUES})),
            Request::FilterSchema => Ok(isogaze_core::filters::operation_schema()),
            Request::Open { path, frame } => {
                let hash = || path.is_file().then(|| sha256_file(&path)).transpose();
                let sha256 = hash().map_err(issue)?;
                let (data, admission) = open(&path, frame, &self.budgets, &self.cancellation)?;
                if hash().map_err(issue)? != sha256 {
                    return Err(issue("the source changed while it was read; open it again"));
                }
                self.generation = self
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| issue("source generation exhausted"))?;
                let mut result = description(&data);
                result["generation"] = json!(self.generation);
                self.opened = Some(Opened {
                    data,
                    path,
                    sha256,
                    _admission: admission,
                });
                self.execution = None;
                Ok(result)
            }
            Request::Apply {
                generation,
                filters,
            } => {
                if generation != self.generation || generation == 0 {
                    return Err(issue("source has changed"));
                }
                if filters.len() > MAX_FILTERS
                    || filters.iter().any(|node| {
                        node.id < FIRST_FILTER_ID
                            || matches!(node.operation, Operation::Source { .. })
                    })
                {
                    return Err(issue("invalid filter chain"));
                }
                let source = self.dataset(1)?.clone();
                let graph = graph(&source, filters)?;
                let estimate = estimate_graph_peak_bytes(&graph, &source);
                let execution = execute_graph_admitted(
                    &graph,
                    source,
                    graph.revision,
                    &self.cancellation,
                    self.budgets.budget(),
                    estimate,
                )
                .map_err(issue)?;
                let result = execution
                    .outputs
                    .iter()
                    .filter(|(id, _)| id.0 != 1)
                    .map(|(id, output)| describe_output(*id, output))
                    .collect::<Vec<_>>();
                self.execution = Some(execution);
                Ok(json!(result))
            }
            Request::Describe { node } => {
                if node == 1 {
                    Ok(description(self.dataset(1)?))
                } else {
                    let output = self.output(node)?;
                    Ok(describe_output(NodeId(node), output))
                }
            }
            Request::Array {
                node,
                array,
                association,
                offset,
                limit,
            } => read_array(
                self.dataset(node)?,
                &array,
                association.as_deref(),
                offset,
                limit,
            ),
            Request::SaveData { node, path } => {
                let format = Format::detect(&path).ok_or_else(|| issue("unknown output format"))?;
                write_dataset(&path, format, self.dataset(node)?)
                    .map_err(file_formats::format_error)?;
                Ok(json!({"path": path}))
            }
            Request::SavePicture {
                node,
                path,
                width,
                height,
                background,
            } => {
                let source = self
                    .opened
                    .as_ref()
                    .ok_or_else(|| issue("open a dataset first"))?;
                let dataset = self.dataset(node)?;
                let request = PictureRequest {
                    size: [width as usize, height as usize],
                    style: ViewStyle {
                        background: super::picture::background(
                            background.as_deref().unwrap_or("light"),
                        )?,
                        ..ViewStyle::default()
                    },
                    ..PictureRequest::default()
                };
                request.check().map_err(issue)?;
                let memory = (dataset.points.len() as u64)
                    .saturating_mul(128)
                    .saturating_add((dataset.cells.types.len() as u64).saturating_mul(1024))
                    .saturating_add(
                        u64::from(width)
                            .saturating_mul(u64::from(height))
                            .saturating_mul(64),
                    );
                let _lease = self
                    .budgets
                    .reserve(
                        Resources {
                            memory,
                            ..Resources::default()
                        },
                        "picture",
                    )
                    .map_err(CliError::from_admission)?;
                picture(
                    dataset.clone(),
                    Origin {
                        path: Some(&source.path),
                        sha256: source.sha256.as_deref(),
                    },
                    &path,
                    &request,
                    self.generation,
                    &self.cancellation,
                    &PictureMemory {
                        budgets: &self.budgets,
                        source_share: 0,
                        copies: 1,
                    },
                )?;
                Ok(json!({"path": path}))
            }
            Request::RunProject { path, solver: true } => {
                let child = std::process::Command::new(std::env::current_exe().map_err(issue)?)
                    .arg("run")
                    .arg(path)
                    .output()
                    .map_err(issue)?;
                if !child.status.success()
                    && child.status.code() != Some(i32::from(crate::EXIT_VERIFICATION_FAILED))
                {
                    return Err(issue(String::from_utf8_lossy(&child.stderr)));
                }
                serde_json::from_slice(&child.stdout).map_err(issue)
            }
            Request::RunProject {
                path,
                solver: false,
            } => {
                let (_, _, outputs, _admission) = match run_project_file_admitted(
                    path,
                    1,
                    true,
                    &self.cancellation,
                    &self.budgets,
                ) {
                    Ok(run) => run,
                    Err(isogaze_core::workflow::WorkflowError::PartialGraph(outputs)) => {
                        return Ok(json!({
                            "status": "partial",
                            "filters": outputs.iter().map(|(id, output)| describe_output(*id, output)).collect::<Vec<_>>(),
                        }));
                    }
                    Err(error) => return Err(issue(error)),
                };
                Ok(json!({
                    "frame": outputs.frame_index,
                    "time": outputs.physical_time,
                    "filters": outputs.filters.iter().map(|(id, output)| describe_output(*id, output)).collect::<Vec<_>>(),
                }))
            }
            Request::ReadReport { path } => {
                let loaded = PreviewProject::load_safe(path).map_err(issue)?;
                let report = match VerificationReport::read_solver_project(&loaded.project) {
                    Err(ReportError::MissingReport) => VerificationReport::read_project(&loaded),
                    result => result,
                }
                .map_err(issue)?;
                serde_json::to_value(report).map_err(issue)
            }
            Request::Close => Ok(Value::Null),
        }
    }

    fn output(&self, node: u64) -> Result<&ExecutionOutput, CliError> {
        self.execution
            .as_ref()
            .and_then(|execution| execution.outputs.get(&NodeId(node)))
            .ok_or_else(|| issue("unknown result node"))
    }

    fn dataset(&self, node: u64) -> Result<&Arc<Dataset>, CliError> {
        if node == 1 {
            self.opened
                .as_ref()
                .map(|opened| &opened.data)
                .ok_or_else(|| issue("open a dataset first"))
        } else {
            self.output(node)?
                .dataset()
                .ok_or_else(|| issue("this result has no dataset"))
        }
    }
}

pub(super) fn graph(
    source: &Dataset,
    filters: Vec<SavedFilter>,
) -> Result<GraphRevision, CliError> {
    let chain = FilterChain {
        nodes: filters,
        ..FilterChain::default()
    };
    GraphRevision::build(
        1,
        std::iter::once(Node {
            id: NodeId(1),
            operation: Operation::Source {
                generation: source.source_generation,
            },
            inputs: vec![],
        })
        .chain(chain.graph_nodes())
        .collect(),
    )
    .map_err(issue)
}

pub(super) fn open(
    path: &Path,
    frame: usize,
    budgets: &ProductBudgets,
    token: &CancellationToken,
) -> Result<(Arc<Dataset>, SourceAdmission), CliError> {
    let format = Format::detect(path).ok_or_else(|| issue("unknown source extension"))?;
    if matches!(
        format,
        Format::Vtu | Format::Pvd | Format::Vtk | Format::Frd
    ) {
        match open_source_admitted_cancellable(path, budgets, token) {
            Ok((source, mut admission)) => {
                let dataset = source
                    .frame_dataset(frame)
                    .ok_or_else(|| issue("frame index is outside the source timeline"))?;
                if format == Format::Frd {
                    drop(source);
                    admission.finish_reading([dataset.as_ref()]);
                }
                return Ok((dataset, admission));
            }
            Err(isogaze_core::workflow::WorkflowError::Admission(AdmissionError::Vtu(error)))
                if format == Format::Vtu && is_extended_vtu(&error) => {}
            Err(error) => return Err(CliError::from_workflow(error)),
        }
    }
    if frame != 0 {
        return Err(issue("frame selection requires a PVD or FRD time series"));
    }
    if let Some((dataset, admission)) =
        read_surface_file_admitted(path, format, 1, budgets, token, &mut |_| {})
            .map_err(file_formats::format_error)?
    {
        return Ok((Arc::new(dataset), admission));
    }
    let (dataset, _decode) = if let Some(format) = AdapterFormat::detect_from_path(path) {
        let config = AdapterConfig::discover_default().map_err(issue)?;
        let catalog = inspect_adapter(&config, format.as_str(), path, token).map_err(issue)?;
        let request = AdapterRequest {
            format: format.as_str().into(),
            source: path.into(),
            block: catalog.default_block,
            object_kind: None,
            time: catalog.times.first().copied(),
            fields: None,
            extent: None,
        };
        let authority = SourceGeneration::default();
        let result = read_adapter(
            &config,
            &request,
            budgets.budget(),
            token,
            &authority,
            authority.current(),
        )
        .map_err(issue)?;
        (result.dataset, None)
    } else {
        let lease = budgets
            .reserve(
                Resources {
                    memory: DECODE_RESERVATION,
                    ..Resources::default()
                },
                &path.display().to_string(),
            )
            .map_err(CliError::from_admission)?;
        (
            read_mesh(path, format, 1).map_err(file_formats::format_error)?,
            Some(lease),
        )
    };
    let admission = budgets
        .admit_decode(
            SourceEstimate::from_dataset(&dataset),
            &path.display().to_string(),
        )
        .map_err(CliError::from_admission)?;
    Ok((Arc::new(dataset), admission))
}

fn description(dataset: &Dataset) -> Value {
    json!({
        "points": dataset.points.len(), "cells": dataset.cells.types.len(), "bounds": dataset.bounds(),
        "fields": dataset.fields.iter().map(|field| {
            json!({
                "name": field.name,
                "association": if field.association == Association::Point { "point" } else { "cell" },
                "dtype": format!("{:?}", field.values.dtype()),
                "components": field.components, "tuples": field.tuple_count(),
            })
        }).collect::<Vec<_>>(),
    })
}

pub(super) fn describe_output(id: NodeId, output: &ExecutionOutput) -> Value {
    let mut data = output
        .dataset()
        .map_or_else(|| json!({}), |data| description(data));
    data["node"] = json!(id.0);
    data["kind"] = json!(output.kind());
    match output {
        ExecutionOutput::Surface(output) => data["area"] = json!(output.total_area),
        ExecutionOutput::Slice(output) => data["area"] = json!(output.area),
        ExecutionOutput::Contour(output) => data["area"] = json!(output.area),
        ExecutionOutput::Probe(output) => {
            data["samples"] = output
                .fields
                .iter()
                .map(|field| json!({"name": field.name, "values": field.values}))
                .collect()
        }
        ExecutionOutput::Filtered(output) => {
            data["measures"] = output
                .measures
                .iter()
                .map(|measure| (measure.name.clone(), json!(measure.values)))
                .collect()
        }
        ExecutionOutput::Failed(failure) => {
            data["status"] = json!(if failure.upstream.is_some() {
                "skipped"
            } else {
                "failed"
            });
            data["reason"] = json!(failure.reason);
            data["upstream"] = json!(failure.upstream.map(|id| id.0));
        }
        ExecutionOutput::Source(_) | ExecutionOutput::Threshold(_) => {}
    }
    data
}

fn read_array(
    dataset: &Dataset,
    name: &str,
    association: Option<&str>,
    offset: usize,
    limit: Option<usize>,
) -> Result<Value, CliError> {
    let page = |length: usize, components: usize| -> Result<std::ops::Range<usize>, CliError> {
        let maximum = MAX_VALUES / components;
        let limit = limit.unwrap_or(maximum);
        if offset > length || limit > maximum {
            return Err(issue("array range exceeds the protocol limit"));
        }
        Ok(offset..offset.saturating_add(limit).min(length))
    };
    if let Some(association) = association {
        let association = match association {
            "point" => Association::Point,
            "cell" => Association::Cell,
            _ => return Err(issue("association must be point or cell")),
        };
        let field = dataset
            .field(association, name)
            .ok_or_else(|| issue("field is absent"))?;
        let range = page(field.tuple_count(), field.components)?;
        let scalars = range.start * field.components..range.end * field.components;
        let values = match &field.values {
            NumericBuffer::I8(v) => json!(&v[scalars]),
            NumericBuffer::U8(v) => json!(&v[scalars]),
            NumericBuffer::I16(v) => json!(&v[scalars]),
            NumericBuffer::U16(v) => json!(&v[scalars]),
            NumericBuffer::I32(v) => json!(&v[scalars]),
            NumericBuffer::U32(v) => json!(&v[scalars]),
            NumericBuffer::I64(v) => json!(&v[scalars]),
            NumericBuffer::U64(v) => json!(&v[scalars]),
            NumericBuffer::F32(v) => json!(&v[scalars]),
            NumericBuffer::F64(v) => json!(&v[scalars]),
        };
        return Ok(
            json!({"dtype": format!("{:?}", field.values.dtype()), "components": field.components, "end": range.end, "length": field.tuple_count(), "values": values}),
        );
    }
    macro_rules! array {
        ($values:expr, $components:expr, $dtype:expr, $flatten:expr) => {{
            let values = $values;
            let range = page(values.len(), $components)?;
            let items = &values[range.clone()];
            let data = $flatten(items);
            Ok(json!({"dtype": $dtype, "components": $components, "length": values.len(), "end": range.end, "values": data}))
        }};
    }
    match name {
        "points" => array!(&dataset.points, 3, "Float64", |points: &[[f64; 3]]| json!(
            points.as_flattened()
        )),
        "cell_types" => array!(&dataset.cells.types, 1, "UInt8", |values: &[u8]| json!(
            values
        )),
        "offsets" => array!(&dataset.cells.offsets, 1, "UInt64", |values: &[u64]| json!(
            values
        )),
        "connectivity" => array!(
            &dataset.cells.connectivity,
            1,
            "UInt64",
            |values: &[u64]| json!(values)
        ),
        _ => Err(issue("unknown geometry array")),
    }
}

#[derive(Default)]
pub(super) struct Origin<'a> {
    path: Option<&'a Path>,
    sha256: Option<&'a str>,
}

fn picture(
    dataset: Arc<Dataset>,
    source: Origin<'_>,
    path: &Path,
    request: &PictureRequest,
    generation: u64,
    cancellation: &CancellationToken,
    memory: &PictureMemory,
) -> Result<(), CliError> {
    let expected = memory.before_building(&dataset)?;
    let snapshot = RenderSnapshot::build(
        dataset.clone(),
        None,
        generation,
        RenderQuality::Exact,
        None,
        VectorDisplay::Magnitude,
        ColorMap::default(),
        false,
    );
    let _more = memory.after_building(snapshot.memory(), &expected)?;
    let mut camera = Camera::default();
    camera.reset_to_bounds(snapshot.radius);
    camera.frame_picture(&snapshot, request.size, false);
    let mut painter = Painter::with_processor();
    let picture = painter
        .draw(&snapshot, &camera, request, cancellation)
        .map_err(issue)?;
    if request.style.background[3] != u8::MAX {
        return isogaze_render::write_picture(
            &picture,
            path,
            OverwritePolicy::Overwrite,
            cancellation,
        )
        .map_err(issue);
    }
    let rgb: Vec<u8> = picture
        .rgba
        .chunks_exact(4)
        .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
        .collect();
    let [width, height] = request.size.map(|side| side as u32);
    write_picture(
        path,
        &rgb,
        [width, height],
        &dataset,
        source,
        snapshot.active_field.as_ref(),
        generation,
    )
}

pub(super) fn write_picture(
    path: &Path,
    rgb: &[u8],
    [width, height]: [u32; 2],
    dataset: &Dataset,
    source: Origin<'_>,
    shown: Option<&(Association, String)>,
    generation: u64,
) -> Result<(), CliError> {
    let provenance = ExportProvenance {
        software_version: env!("CARGO_PKG_VERSION").into(),
        schema_version: dataset.schema_version,
        source_path: source
            .path
            .map_or_else(String::new, |path| path.display().to_string()),
        source_sha256: source.sha256.unwrap_or_default().to_owned(),
        revision: generation,
        graph_signature: 0,
        field: shown.map_or_else(String::new, |(_, name)| name.clone()),
        association: match shown {
            Some((Association::Point, _)) => "point",
            Some((Association::Cell, _)) => "cell",
            None => "",
        },
        dtype: shown
            .and_then(|(association, name)| dataset.field(*association, name))
            .map_or_else(String::new, |field| format!("{:?}", field.values.dtype())),
        precision: "f32 raster",
        backend: "software",
        requested_quality: "exact",
        effective_quality: "exact",
        resolution: Some([width, height]),
        dpi: Some(96),
        sample_count: dataset.cells.types.len(),
        warnings: vec![],
    };
    write_rgb_png(path, width, height, rgb, &provenance).map_err(issue)
}

#[cfg(test)]
mod open_tests {
    use super::*;

    fn frd_open_fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/frd/tetra-ascii.frd")
    }

    #[test]
    fn frd_open_preserves_the_memory_refusal_code() {
        let small = ProductBudgets::with_limits(Resources {
            memory: 1,
            disk: 1 << 30,
            shared: 1 << 30,
        });
        let error = open(
            &frd_open_fixture(),
            0,
            &small,
            &CancellationToken::default(),
        )
        .err()
        .unwrap();
        assert_eq!(error.code, crate::EXIT_REFUSED, "{}", error.message);
    }

    #[test]
    fn frd_open_preserves_the_unsupported_code() {
        let normal = ProductBudgets::with_limits(Resources {
            memory: 1 << 30,
            disk: 1 << 30,
            shared: 1 << 30,
        });
        let folder = tempfile::tempdir().unwrap();
        let unsupported = folder.path().join("unsupported.frd");
        let text = std::fs::read_to_string(frd_open_fixture()).unwrap();
        let text = text
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("2C") {
                    let line = line.trim_end();
                    format!("{}9", &line[..line.len() - 1])
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        std::fs::write(&unsupported, text).unwrap();
        let error = open(&unsupported, 0, &normal, &CancellationToken::default())
            .err()
            .unwrap();
        assert_eq!(error.code, crate::EXIT_UNSUPPORTED, "{}", error.message);
    }
}
