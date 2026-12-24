use std::{
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
    sync::Arc,
};

use isogaze_core::{
    Dataset,
    adapter::{AdapterConfig, AdapterFormat, AdapterRequest, inspect_adapter, read_adapter},
    admission::{ProductBudgets, SourceAdmission, SourceEstimate},
    catalog::{VtuCatalog, catalog_vtu_ascii},
    execution::{
        AdmittedExecution, ExecutionOutput, estimate_graph_peak_bytes, execute_graph_admitted,
        execute_graph_partial_admitted,
    },
    export::{
        FigureSpec, OverwritePolicy, export_history_csv, export_history_png, export_history_svg,
        export_slice_csv_for_node, slice_for_export,
    },
    graph::{CancellationToken, GraphRevision, Node, NodeId, Operation},
    project::{LoadedProject, SourceKind},
    resources::Resources,
    vtk_multiblock::MultiblockCatalog,
    vtk_series::{
        PointScalarHistory, SourceGeneration, catalog_vtu_series,
        read_selected_vtu_frame_projected, read_vtu_series,
    },
    vtk_stream::{DEFAULT_TILE_VALUES, FieldStats, stream_field_stats},
    vtk_xml::read_vtu_ascii_projected_reader,
    workflow::{execute_workflow, open_loaded_source_admitted},
};
use serde_json::{Value, json};

use crate::{
    ErrorCode, ExportArgs, ExportFormat, HistorySample, InspectArgs, ToolError, ValidateArgs,
    scope::AdapterAccess,
};

pub(crate) const SAMPLE_LIMIT: usize = 256;

pub(crate) fn association(value: isogaze_core::Association) -> &'static str {
    match value {
        isogaze_core::Association::Point => "point",
        isogaze_core::Association::Cell => "cell",
    }
}

fn format(path: &Path, requested: Option<&str>) -> Result<Option<AdapterFormat>, ToolError> {
    match requested {
        Some(name) => AdapterFormat::parse(name).map(Some).ok_or_else(|| {
            ToolError::new(ErrorCode::InvalidInput, format!("Unknown format {name}"))
        }),
        None => Ok(AdapterFormat::detect_from_path(path)),
    }
}

pub(crate) fn adapter_config(access: AdapterAccess) -> Result<AdapterConfig, ToolError> {
    let mut config = AdapterConfig::discover_default().map_err(ToolError::adapter)?;
    if let AdapterAccess::Confined(roots) = access {
        config.readable_roots = Some(roots);
    }
    Ok(config)
}

fn require_adapter(config: Option<&AdapterConfig>) -> Result<&AdapterConfig, ToolError> {
    config.ok_or_else(|| {
        ToolError::new(
            ErrorCode::PermissionDenied,
            "Adapter access was not authorized",
        )
    })
}

fn adapter_catalog(
    config: &AdapterConfig,
    format: AdapterFormat,
    path: &Path,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<isogaze_core::adapter::AdapterCatalog, ToolError> {
    let _lease = budget
        .reserve(
            Resources {
                memory: config.memory_reservation,
                disk: config.output_limit.min(256 * 1024) + 64 * 1024,
                ..Resources::default()
            },
            "adapter catalog",
        )
        .map_err(ToolError::admission)?;
    inspect_adapter(config, format.as_str(), path, token).map_err(ToolError::adapter)
}

fn adapter_dataset(
    config: &AdapterConfig,
    mut request: AdapterRequest,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<(Dataset, SourceAdmission), ToolError> {
    if request.block.is_none() {
        request.block = match AdapterFormat::parse(&request.format) {
            Some(AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed) => {
                Some("internalMesh".into())
            }
            Some(AdapterFormat::Exodus) => {
                adapter_catalog(
                    config,
                    AdapterFormat::Exodus,
                    &request.source,
                    budget,
                    token,
                )?
                .default_block
            }
            _ => None,
        };
    }
    let generation = SourceGeneration::default();
    let result = read_adapter(
        config,
        &request,
        budget.budget(),
        token,
        &generation,
        generation.current(),
    )
    .map_err(ToolError::adapter)?;
    if let Some(reported) = result.metadata["warnings"].as_array() {
        warnings.extend(reported.iter().filter_map(Value::as_str).map(String::from));
    }
    let lease = budget
        .admit_estimate(
            SourceEstimate::from_dataset(&result.dataset),
            1,
            "decoded adapter dataset",
        )
        .map_err(ToolError::admission)?;
    Ok((result.dataset, lease))
}

pub(crate) fn inspect(
    args: InspectArgs,
    config: Option<&AdapterConfig>,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    let path = args.path;
    if let Some(format) = format(&path, args.format.as_deref())? {
        let catalog = adapter_catalog(require_adapter(config)?, format, &path, budget, token)?;
        return Ok(
            json!({"source_kind":catalog.format,"backend":catalog.backend,"version":catalog.version,
            "times":catalog.times.iter().take(SAMPLE_LIMIT).collect::<Vec<_>>(),"default_block":catalog.default_block,
            "blocks":catalog.blocks.iter().take(SAMPLE_LIMIT).collect::<Vec<_>>(),
            "available_arrays":{"point":catalog.point_arrays.iter().take(SAMPLE_LIMIT).collect::<Vec<_>>(),
            "cell":catalog.cell_arrays.iter().take(SAMPLE_LIMIT).collect::<Vec<_>>()}}),
        );
    }
    match SourceKind::from_path(&path) {
        Some(SourceKind::Vtu) => Ok(catalog_value(
            &catalog_vtu_ascii(path).map_err(ToolError::vtu)?,
        )),
        Some(SourceKind::Pvd) => {
            let catalog = catalog_vtu_series(path).map_err(ToolError::series)?;
            let mut value = catalog_value(&catalog.reference_frame);
            value["source_kind"] = json!("pvd");
            value["frame_count"] = json!(catalog.frames.len());
            value["frames"] = json!(catalog.frames.iter().take(SAMPLE_LIMIT).map(|frame|
                json!({"frame_index":frame.frame_index,"time":frame.time,"file":frame.file})
            ).collect::<Vec<_>>());
            Ok(value)
        }
        _ if is_multiblock(&path) => {
            let catalog = MultiblockCatalog::open(&path).map_err(ToolError::multiblock)?;
            Ok(
                json!({"source_kind":"vtm","block_count":catalog.block_count(),
                "manifest_bytes_read":catalog.manifest_bytes_read,
                "truncated":catalog.block_count() > SAMPLE_LIMIT,
                "blocks":catalog.blocks().take(SAMPLE_LIMIT).map(|b| json!({"indices":b.indices,"name":b.name,"file":b.file})).collect::<Vec<_>>()}),
            )
        }
        _ => Err(ToolError::new(
            ErrorCode::Unsupported,
            "Unsupported source format",
        )),
    }
}

fn catalog_value(catalog: &VtuCatalog) -> Value {
    json!({"point_count":catalog.number_of_points,"cell_count":catalog.number_of_cells,
        "fields":catalog.fields.iter().take(SAMPLE_LIMIT).map(|field|
            json!({"name":field.name,"association":association(field.association),
                "dtype":format!("{:?}",field.dtype),"components":field.components,"expected_tuples":field.expected_tuples})
        ).collect::<Vec<_>>()})
}

fn is_multiblock(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vtm"))
}

pub(crate) fn validate(
    args: ValidateArgs,
    config: Option<&AdapterConfig>,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<Value, ToolError> {
    let path = args.path;
    let projection: Vec<_> = args
        .point_arrays
        .into_iter()
        .map(|name| (isogaze_core::Association::Point, name))
        .chain(
            args.cell_arrays
                .into_iter()
                .map(|name| (isogaze_core::Association::Cell, name)),
        )
        .collect();
    let fields = (!projection.is_empty()).then_some(projection);
    if let Some(format) = format(&path, args.format.as_deref())? {
        let request = AdapterRequest {
            format: format.as_str().into(),
            source: path.clone(),
            block: args.block,
            object_kind: args.object_kind,
            time: args.time,
            fields,
            extent: None,
        };
        let (dataset, _lease) =
            adapter_dataset(require_adapter(config)?, request, budget, token, warnings)?;
        return Ok(dataset_value(&path, &dataset));
    }
    match SourceKind::from_path(&path) {
        Some(SourceKind::Vtu) => {
            let _lease = budget.admit_vtu(&path).map_err(ToolError::admission)?;
            let file = File::open(&path).map_err(ToolError::io)?;
            let data = read_vtu_ascii_projected_reader(BufReader::new(file), 1, fields.as_deref())
                .map_err(ToolError::vtu)?;
            Ok(dataset_value(&path, &data))
        }
        Some(SourceKind::Pvd) => {
            let _lease = budget
                .admit_pvd_frame(&path)
                .map_err(ToolError::admission)?;
            let catalog = catalog_vtu_series(&path).map_err(ToolError::series)?;
            let index = args
                .time
                .and_then(|time| {
                    catalog
                        .frames
                        .iter()
                        .min_by(|a, b| (a.time - time).abs().total_cmp(&(b.time - time).abs()))
                })
                .map_or(0, |f| f.frame_index);
            let frame = read_selected_vtu_frame_projected(&path, index, 1, fields.as_deref())
                .map_err(ToolError::series)?;
            Ok(dataset_value(&path, &frame.frame.dataset))
        }
        _ if is_multiblock(&path) => {
            let catalog = MultiblockCatalog::open_admitted(
                &path,
                budget.budget(),
                std::fs::metadata(&path)
                    .map_err(ToolError::io)?
                    .len()
                    .saturating_mul(8),
                token,
            )
            .map_err(ToolError::multiblock)?;
            let indices = match args.block {
                Some(block) => block
                    .split(',')
                    .map(|segment| segment.trim().parse::<usize>())
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|error| ToolError::new(ErrorCode::InvalidInput, error.to_string()))?,
                None => {
                    catalog
                        .catalog
                        .block(0)
                        .ok_or_else(|| {
                            ToolError::new(
                                ErrorCode::InvalidInput,
                                "Multiblock manifest has no leaves",
                            )
                        })?
                        .indices
                }
            };
            let leaf = catalog
                .catalog
                .lookup_block(&indices)
                .ok_or_else(|| ToolError::new(ErrorCode::InvalidInput, "Unknown block"))?;
            let base = path.parent().expect("canonical source has a parent");
            let leaf = fs::canonicalize(base.join(&leaf.file)).map_err(ToolError::io)?;
            if !leaf.starts_with(base) {
                return Err(ToolError::new(
                    ErrorCode::PermissionDenied,
                    "Missing agent_scope.readable_roots entry for multiblock leaf",
                ));
            }
            let bytes = fs::metadata(leaf).map_err(ToolError::io)?.len();
            let peak = isogaze_core::resources::Resources {
                memory: bytes.saturating_mul(8),
                ..Default::default()
            };
            let admitted = catalog
                .catalog
                .read_block_admitted(&indices, 1, fields.as_deref(), budget.budget(), peak, token)
                .map_err(ToolError::multiblock)?;
            Ok(dataset_value(&path, &admitted.selected.dataset))
        }
        _ => Err(ToolError::new(
            ErrorCode::Unsupported,
            "Unsupported source format",
        )),
    }
}

fn dataset_value(path: &Path, data: &Dataset) -> Value {
    json!({"status":"passed","file":path,"schema_version":data.schema_version,"source_generation":data.source_generation,
        "point_count":data.points.len(),"cell_count":data.cells.types.len(),"bounds":data.bounds(),
        "fields":data.fields.iter().take(SAMPLE_LIMIT).map(|field|
            json!({"name":field.name,"association":association(field.association),"dtype":format!("{:?}",field.values.dtype()),
            "components":field.components,"tuples":field.tuple_count()})).collect::<Vec<_>>()})
}

fn run_filters(
    path: &Path,
    filters: Vec<Node>,
    config: Option<&AdapterConfig>,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
    partial: bool,
) -> Result<(AdmittedExecution, u64), ToolError> {
    let (dataset, _lease) = match SourceKind::from_path(path) {
        Some(SourceKind::Vtu) => {
            let lease = budget.admit_vtu(path).map_err(ToolError::admission)?;
            (
                isogaze_core::vtk_xml::read_vtu_ascii(path, 1).map_err(ToolError::vtu)?,
                lease,
            )
        }
        Some(SourceKind::Pvd) => {
            let lease = budget.admit_pvd_frame(path).map_err(ToolError::admission)?;
            let selected =
                read_selected_vtu_frame_projected(path, 0, 1, None).map_err(ToolError::series)?;
            (
                std::sync::Arc::unwrap_or_clone(selected.frame.dataset),
                lease,
            )
        }
        _ => {
            let format = AdapterFormat::detect_from_path(path).ok_or_else(|| {
                ToolError::new(ErrorCode::Unsupported, "Unsupported operator source")
            })?;
            adapter_dataset(
                require_adapter(config)?,
                AdapterRequest {
                    format: format.as_str().into(),
                    source: path.to_path_buf(),
                    block: None,
                    object_kind: None,
                    time: None,
                    fields: None,
                    extent: None,
                },
                budget,
                token,
                warnings,
            )?
        }
    };
    let generation = dataset.source_generation;
    let mut nodes = vec![Node {
        id: NodeId(1),
        operation: Operation::Source { generation },
        inputs: vec![],
    }];
    nodes.extend(filters);
    let graph = GraphRevision::build(1, nodes)
        .map_err(|error| ToolError::new(ErrorCode::InvalidInput, error.to_string()))?;
    let peak = estimate_graph_peak_bytes(&graph, &dataset);
    let execute = if partial {
        execute_graph_partial_admitted
    } else {
        execute_graph_admitted
    };
    let outputs = execute(&graph, Arc::new(dataset), 1, token, budget.budget(), peak)
        .map_err(ToolError::execution)?;
    Ok((outputs, generation))
}

pub(crate) fn operator(
    path: &Path,
    operation: Operation,
    config: Option<&AdapterConfig>,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<(Value, u64), ToolError> {
    let filter = Node {
        id: NodeId(2),
        operation,
        inputs: vec![NodeId(1)],
    };
    let (outputs, generation) =
        run_filters(path, vec![filter], config, budget, token, warnings, false)?;
    Ok((summary(&outputs.outputs[&NodeId(2)])?, generation))
}

pub(crate) fn chain(
    args: crate::ChainArgs,
    config: Option<&AdapterConfig>,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<(Value, u64), ToolError> {
    if args.steps.is_empty() || args.steps.len() > SAMPLE_LIMIT {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            format!("A chain needs from 1 to {SAMPLE_LIMIT} steps"),
        ));
    }
    let filters = args
        .steps
        .into_iter()
        .enumerate()
        .map(|(before, step)| {
            let input = step.input.unwrap_or(before);
            if input > before {
                return Err(ToolError::new(
                    ErrorCode::InvalidInput,
                    format!(
                        "Step {} can only use the file (0) or an earlier step",
                        before + 1
                    ),
                ));
            }
            Ok(Node {
                id: NodeId(before as u64 + 2),
                operation: step.operation,
                inputs: vec![NodeId(input as u64 + 1)],
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let (outputs, generation) =
        run_filters(&args.path, filters, config, budget, token, warnings, true)?;
    let steps = outputs
        .outputs
        .iter()
        .filter(|(id, _)| **id != NodeId(1))
        .map(|(id, output)| {
            let dataset = output.dataset();
            Ok(crate::StepResult {
                step: id.0 as usize - 1,
                filter: output.kind().to_owned(),
                point_count: dataset.map(|dataset| dataset.points.len()),
                cell_count: dataset.map(|dataset| dataset.cells.types.len()),
                result: summary(output)?,
            })
        })
        .collect::<Result<Vec<_>, ToolError>>()?;
    Ok((json!(crate::ChainResult { steps }), generation))
}

fn approximation(limit: isogaze_core::operators::Approximation) -> crate::Approximation {
    crate::Approximation {
        parts_per_edge: limit.parts_per_edge,
        largest_place_error: limit.largest_place_error,
        largest_value_error: limit.largest_value_error,
    }
}

fn summary(output: &ExecutionOutput) -> Result<Value, ToolError> {
    Ok(match output {
        ExecutionOutput::Surface(out) => json!(crate::SurfaceResult {
            boundary_faces: out.faces.len(),
            area: out.total_area
        }),
        ExecutionOutput::Slice(out) => json!(crate::SliceResult {
            field: out.field_name.clone(),
            polygon_count: out.polygons.len(),
            point_count: out.points.len(),
            area: out.area,
            value_range: out.value_range(),
            area_weighted_mean: out.area_weighted_mean(),
            approximation: out.approximation.map(approximation),
        }),
        ExecutionOutput::Contour(out) => json!(crate::ContourResult {
            field: out.field_name.clone(),
            isovalue: out.isovalue,
            polygon_count: out.polygons.len(),
            area: out.area,
            centroid: out.centroid(),
            approximation: out.approximation.map(approximation),
        }),
        ExecutionOutput::Threshold(out) => json!(crate::ThresholdResult {
            field: out.field_name.clone(),
            selected_count: out.len(),
            selected_cell_indices: out
                .selected_cell_indices
                .iter()
                .take(SAMPLE_LIMIT)
                .copied()
                .collect(),
            skipped_non_finite: out.skipped_non_finite,
        }),
        ExecutionOutput::Probe(out) => json!(crate::ProbeResult {
            cell_index: out.cell_index,
            point: out.point,
            fields: out
                .fields
                .iter()
                .take(SAMPLE_LIMIT)
                .map(|field| crate::ProbedField {
                    name: field.name.clone(),
                    association: match field.source_association {
                        isogaze_core::Association::Point => crate::Association::Point,
                        isogaze_core::Association::Cell => crate::Association::Cell,
                    },
                    dtype: format!("{:?}", field.source_dtype),
                    components: field.components,
                    interpolated: field.interpolated_from_points,
                    values: field
                        .values
                        .iter()
                        .take(SAMPLE_LIMIT)
                        .map(|&value| value.is_finite().then_some(value))
                        .collect(),
                })
                .collect(),
        }),
        ExecutionOutput::Filtered(out) => json!({
            "measures": out
                .measures
                .iter()
                .map(|measure| json!({"name": measure.name, "values": measure.values}))
                .collect::<Vec<_>>(),
        }),
        ExecutionOutput::Failed(failure) => json!({
            "status": if failure.upstream.is_some() { "skipped" } else { "failed" },
            "reason": failure.reason,
            "input_step": failure.upstream.map(|id| id.0 - 1),
        }),
        ExecutionOutput::Source(_) => {
            return Err(ToolError::new(
                ErrorCode::ToolFailed,
                "Operator produced a source",
            ));
        }
    })
}

pub(crate) fn stats(
    args: crate::FieldArgs,
    config: Option<&AdapterConfig>,
    budget: &ProductBudgets,
    token: &CancellationToken,
    warnings: &mut Vec<String>,
) -> Result<Value, ToolError> {
    let tile = args.tile_values.unwrap_or(DEFAULT_TILE_VALUES);
    if (tile as u64).checked_mul(8).is_none() {
        return Err(ToolError::new(
            ErrorCode::BudgetRefused,
            "tile_values exceeds the maximum byte size",
        ));
    }
    let assoc = args.association.into();
    if let Some(format) = AdapterFormat::detect_from_path(&args.path) {
        let (data, _lease) = adapter_dataset(
            require_adapter(config)?,
            AdapterRequest {
                format: format.as_str().into(),
                source: args.path.clone(),
                block: None,
                object_kind: None,
                time: None,
                fields: Some(vec![(assoc, args.field.clone())]),
                extent: None,
            },
            budget,
            token,
            warnings,
        )?;
        let field = data.field(assoc, &args.field).ok_or_else(|| {
            ToolError::new(
                ErrorCode::InvalidInput,
                format!("Missing field {}", args.field),
            )
        })?;
        let stats = FieldStats::from_buffer(&field.values, token).map_err(ToolError::stream)?;
        return Ok(
            json!({"status":"passed","file":args.path,"field":args.field,
            "association":association(assoc),"components":field.components,"count":stats.count,
            "min":stats.min,"max":stats.max,"sum":stats.sum,"mean":stats.mean(),
            "non_finite":stats.non_finite,"file_bytes":fs::metadata(&args.path).map_err(ToolError::io)?.len(),
            "tile_kind":"adapter-decoded","bytes_read":null,"tile_bytes":null,"reserved":null,
            "gpu_before":null,"gpu_during":null}),
        );
    }
    let (report, _) = stream_field_stats(&args.path, assoc, &args.field, budget, tile, token)
        .map_err(ToolError::stream)?;
    let stats = report.stats;
    let gpu = |info: &Option<isogaze_core::gpu::GpuInfo>| {
        info.as_ref().map(|g| json!({"name":g.name,"unified":g.unified_memory,
        "recommended_max_working_set":g.recommended_max_working_set,"current_allocated":g.current_allocated}))
    };
    Ok(
        json!({"status":"passed","file":args.path,"field":args.field,"association":association(assoc),
        "components":report.components,"count":stats.count,"min":stats.min,"max":stats.max,"sum":stats.sum,"mean":stats.mean(),
        "non_finite":stats.non_finite,"file_bytes":report.file_bytes,"bytes_read":report.bytes_read,"tile_kind":report.tile_kind,"tile_bytes":report.tile_bytes,
        "reserved":{"memory":report.reserved.memory,"staging":report.reserved.disk,"shared":report.reserved.shared},
        "gpu_before":gpu(&report.gpu_before),"gpu_during":gpu(&report.gpu_during)}),
    )
}

pub(crate) fn history(
    args: crate::HistoryArgs,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    let _lease = budget
        .admit_pvd_series(&args.path)
        .map_err(ToolError::admission)?;
    let series = read_vtu_series(&args.path).map_err(ToolError::series)?;
    let history = series
        .probe_point_scalar_history_cancellable(&args.field, args.point, token)
        .map_err(ToolError::series)?;
    Ok(history_data(&history))
}

fn history_data(history: &PointScalarHistory) -> Value {
    let samples: Vec<_> = history
        .samples
        .iter()
        .take(SAMPLE_LIMIT)
        .map(|sample| {
            let value = sample.value.is_finite().then_some(sample.value);
            HistorySample {
                time: sample.time,
                source_generation: sample.source_generation,
                pressure: value,
                value,
            }
        })
        .collect();
    json!({"field":history.field_name,"association":"point","dtype":format!("{:?}",history.source_dtype),"point":history.point,
        "sample_mean":history.sample_mean(),"time_weighted_mean":history.time_weighted_mean(),"trapezoidal_integral":history.trapezoidal_time_integral(),
        "samples":samples})
}

pub(crate) fn project(loaded: LoadedProject) -> Result<Value, ToolError> {
    let raw = loaded.project.to_core_json().map_err(ToolError::project)?;
    let mut value: Value = serde_json::from_str(&raw)
        .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))?;
    value["source_fingerprint_matches"] = json!(loaded.source_fingerprint_matches);
    value["observed_source_sha256"] = json!(loaded.observed_source_sha256);
    if let Ok(report) = isogaze_verify::VerificationReport::read_project(&loaded) {
        value["verification_verdict"] = json!(report.verdict);
    }
    if let Ok(report) = isogaze_verify::VerificationReport::read_solver_project(&loaded.project) {
        value["latest_solve_verification_verdict"] = json!(report.verdict);
    }
    Ok(value)
}

pub(crate) fn export(
    loaded: LoadedProject,
    args: ExportArgs,
    budget: &ProductBudgets,
    token: &CancellationToken,
    request_id: u64,
) -> Result<Value, ToolError> {
    loaded
        .verify_source_fingerprint()
        .map_err(ToolError::project)?;
    let (source, _lease) =
        open_loaded_source_admitted(&loaded, budget, token).map_err(ToolError::workflow)?;
    let loaded = loaded.with_opened_source(source.sha256());
    loaded
        .verify_source_fingerprint()
        .map_err(ToolError::project)?;
    source
        .verify_selection(&loaded.project)
        .map_err(ToolError::project)?;
    let out = execute_workflow(&loaded.project, &source, 1, token).map_err(ToolError::workflow)?;
    let slice_node = args.slice_node.map(NodeId);
    let slice = match args.format {
        ExportFormat::SliceCsv => {
            Some(slice_for_export(&out, slice_node).map_err(ToolError::export)?)
        }
        _ if slice_node.is_some() => {
            return Err(ToolError::new(
                ErrorCode::InvalidInput,
                "slice_node requires slice_csv",
            ));
        }
        _ => None,
    };
    let export_bytes = export_bound(&out, args.format, slice);
    let _export = budget
        .reserve(
            isogaze_core::resources::Resources {
                disk: export_bytes,
                memory: export_bytes,
                shared: 0,
            },
            "agent export",
        )
        .map_err(ToolError::admission)?;
    let path = &loaded.project_path;
    let project = &loaded.project;
    let sha = &loaded.observed_source_sha256;
    let dest = args.destination;
    let stage = ExportStage::create(&dest, request_id)?;
    let staged = stage.0.join("artifact");
    let overwrite = OverwritePolicy::FailIfExists;
    let spec = FigureSpec::default_history(&out.history.field_name);
    let mut artifact = match args.format {
        ExportFormat::SliceCsv => {
            export_slice_csv_for_node(&out, project, sha, slice_node, &staged, overwrite, token)
        }
        ExportFormat::HistoryCsv => {
            export_history_csv(&out, project, sha, &staged, overwrite, token)
        }
        ExportFormat::FigureSvg => {
            export_history_svg(&out, project, sha, &spec, &staged, overwrite, token)
        }
        ExportFormat::FigurePng => {
            export_history_png(&out, project, sha, &spec, &staged, overwrite, token)
        }
    }
    .map_err(ToolError::export)?;
    if token.is_cancelled() {
        return Err(ToolError::export(
            isogaze_core::export::ExportError::Cancelled,
        ));
    }
    fs::hard_link(&staged, &dest).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            ToolError::new(
                ErrorCode::PermissionDenied,
                "Missing agent_scope.approval for replacing an existing destination",
            )
        } else {
            ToolError::io(error)
        }
    })?;
    artifact.path = dest;
    let p = artifact.provenance;
    let mut data = json!({"status":"exported","project":path,"revision":out.revision,"graph_signature":out.graph_signature,"quality":out.quality.as_str(),
        "artifacts":[{"path":artifact.path,"format":artifact.format.as_str(),"bytes":artifact.bytes,"sha256":artifact.sha256,
            "provenance":{"software_version":p.software_version,"schema_version":p.schema_version,"source_path":p.source_path,
                "source_sha256":p.source_sha256,"revision":p.revision,"graph_signature":p.graph_signature,"field":p.field,
                "association":p.association,"dtype":p.dtype,"precision":p.precision,"backend":p.backend,
                "requested_quality":p.requested_quality,"effective_quality":p.effective_quality,"resolution":p.resolution,
                "dpi":p.dpi,"sample_count":p.sample_count}}]});
    if let Ok(report) = isogaze_verify::VerificationReport::read_project(&loaded) {
        data["verification_verdict"] = json!(report.verdict);
    }
    Ok(data)
}

struct ExportStage(PathBuf);

impl ExportStage {
    fn create(destination: &Path, request_id: u64) -> Result<Self, ToolError> {
        let stage = destination.with_file_name(format!(
            ".isogaze-agent-{}-{request_id}",
            std::process::id()
        ));
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = fs::DirBuilder::new();
            builder.mode(0o700);
            builder
        };
        #[cfg(not(unix))]
        let builder = fs::DirBuilder::new();
        builder.create(&stage).map_err(ToolError::io)?;
        Ok(Self(stage))
    }
}

impl Drop for ExportStage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn export_bound(
    out: &isogaze_core::workflow::WorkflowOutputs,
    format: ExportFormat,
    slice: Option<&isogaze_core::operators::SliceResult>,
) -> u64 {
    let (rows, field_bytes) = match slice {
        Some(slice) => (
            slice
                .polygons
                .iter()
                .map(|polygon| polygon.points.len() as u64)
                .sum(),
            slice.field_name.len(),
        ),
        None => (
            out.history.samples.len() as u64,
            out.history.field_name.len(),
        ),
    };
    let field_bytes = field_bytes as u64;
    let encoded_rows = rows.saturating_mul(2048_u64.saturating_add(field_bytes.saturating_mul(8)));
    let format_bytes = match format {
        ExportFormat::SliceCsv | ExportFormat::HistoryCsv => 1024,
        ExportFormat::FigureSvg => 64 * 1024,
        ExportFormat::FigurePng => 8 * 1024 * 1024,
    };
    encoded_rows.saturating_add(format_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{Association, VtkDtype, vtk_series::ScalarHistorySample};

    #[test]
    fn history_nan_samples_match_the_advertised_schema() {
        let history = PointScalarHistory {
            field_name: "pressure".into(),
            point: [0.5; 3],
            source_association: Association::Point,
            source_dtype: VtkDtype::Float64,
            samples: vec![ScalarHistorySample {
                time: 0.0,
                source_generation: 1,
                value: f64::NAN,
            }],
        };
        let data = history_data(&history);
        let status = crate::definitions()
            .into_iter()
            .find(|tool| tool.name == "job_status")
            .unwrap();
        let schema = serde_json::to_value(status.output_schema).unwrap();
        for field in ["pressure", "value"] {
            assert_eq!(data["samples"][0].get(field), Some(&Value::Null));
            let types = &schema["$defs"]["HistorySample"]["properties"][field]["type"];
            assert_eq!(types, &json!(["number", "null"]));
        }
    }
}
