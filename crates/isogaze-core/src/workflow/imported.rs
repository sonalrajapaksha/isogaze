use super::*;
use crate::{
    adapter::{
        AdapterConfig, AdapterFormat, AdapterRequest, inspect_adapter, read_adapter_with_results,
    },
    admission::SourceEstimate,
    formats::{
        DECODE_RESERVATION, Format, ReadProgress, read_frd_file_admitted, read_mesh,
        read_surface_file_admitted, read_vtk_file_admitted,
    },
    project_source::{AdapterBlock, SourceSelection},
    resources::Resources,
    vtk_multiblock::MultiblockCatalog,
    vtk_series::{Frame, SourceGeneration},
};

pub fn open_imported_source(
    path: &Path,
    selection: Option<&SourceSelection>,
    budgets: &ProductBudgets,
    cancellation: &CancellationToken,
    generation: u64,
) -> Result<(OpenedSource, SourceAdmission), WorkflowError> {
    open_imported_source_with_progress(
        path,
        selection,
        budgets,
        cancellation,
        generation,
        &mut |_| {},
    )
}

pub fn open_imported_source_with_progress(
    path: &Path,
    selection: Option<&SourceSelection>,
    budgets: &ProductBudgets,
    cancellation: &CancellationToken,
    generation: u64,
    progress: &mut dyn FnMut(ReadProgress),
) -> Result<(OpenedSource, SourceAdmission), WorkflowError> {
    ProductBudgets::check_cancelled(cancellation)?;
    let format = Format::detect(path).ok_or_else(|| unsupported(path))?;
    let mut selection = match selection {
        Some(selection) => selection.clone(),
        None => match AdapterFormat::detect_from_path(path) {
            Some(format) => {
                let config = confined_config(format, path)?;
                let catalog = inspect_adapter(&config, format.as_str(), path, cancellation)
                    .map_err(failed)?;
                let block = catalog
                    .default_block
                    .or_else(|| {
                        matches!(
                            format,
                            AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed
                        )
                        .then(|| "internalMesh".to_string())
                    })
                    .map(|name| AdapterBlock {
                        index: catalog.blocks.iter().position(|entry| entry == &name),
                        name,
                    });
                SourceSelection::Adapter {
                    format: format.as_str().into(),
                    block,
                    time: catalog.times.first().copied(),
                    decoded_sha256: None,
                }
            }
            None if matches!(format, Format::Pvd | Format::Json | Format::Vtm) => {
                return Err(unsupported(path));
            }
            None => SourceSelection::native(format),
        },
    };
    selection.validate(path)?;
    let before = selection.fingerprint_cancellable(path, cancellation);
    ProductBudgets::check_cancelled(cancellation)?;
    let before = if matches!(selection, SourceSelection::Adapter { .. }) {
        before.map_err(|error| error.to_string())
    } else {
        Ok(before?)
    };
    if matches!(selection, SourceSelection::Native { .. })
        && let Some((dataset, admission)) = match format {
            Format::Vtu | Format::Vtk => {
                read_vtk_file_admitted(path, format, generation, budgets, cancellation, progress)
            }
            Format::Stl | Format::Ply => read_surface_file_admitted(
                path,
                format,
                generation,
                budgets,
                cancellation,
                progress,
            ),
            _ => Ok(None),
        }
        .map_err(format_error)?
    {
        let fingerprint = finish_fingerprint(&selection, path, cancellation, before)?;
        let series = TimeSeries {
            frames: vec![Frame {
                time: 0.0,
                dataset: Arc::new(dataset),
            }],
        };
        let source = OpenedSource::imported(path.to_path_buf(), fingerprint, selection, series)?;
        return Ok((source, admission));
    }
    if matches!(selection, SourceSelection::Native { .. }) && format == Format::Frd {
        let (frames, admission) =
            read_frd_file_admitted(path, generation, budgets, cancellation, progress)
                .map_err(format_error)?;
        let fingerprint = finish_fingerprint(&selection, path, cancellation, before)?;
        let frames = frames
            .into_iter()
            .map(|frame| Frame {
                time: frame.time,
                dataset: frame.dataset,
            })
            .collect();
        let source = OpenedSource::imported(
            path.to_path_buf(),
            fingerprint,
            selection,
            TimeSeries { frames },
        )?;
        return Ok((source, admission));
    }
    let decode = |bytes| {
        budgets.reserve(
            Resources {
                memory: bytes,
                ..Resources::default()
            },
            &path.display().to_string(),
        )
    };
    let (series, native_lease) = match &mut selection {
        SourceSelection::Native { .. } => {
            let lease = decode(DECODE_RESERVATION)?;
            let frames = vec![Frame {
                time: 0.0,
                dataset: Arc::new(read_mesh(path, format, generation).map_err(format_error)?),
            }];
            (TimeSeries { frames }, Some(lease))
        }
        SourceSelection::Multiblock { .. } => {
            let catalog =
                MultiblockCatalog::open_cancellable(path, cancellation).map_err(failed)?;
            let entry = selection.resolve_multiblock(&catalog).map_err(failed)?;
            let metadata = std::fs::metadata(path.with_file_name(&entry.file)).map_err(failed)?;
            let lease = decode(
                SourceEstimate {
                    points: 0,
                    cells: 0,
                    file_bytes: metadata.len().saturating_mul(4),
                }
                .decode_memory(),
            )?;
            let dataset = catalog
                .read_block_cancellable(&entry.indices, generation, None, cancellation)
                .map_err(failed)?;
            selection = SourceSelection::multiblock(entry);
            (
                TimeSeries {
                    frames: vec![Frame {
                        time: 0.0,
                        dataset: Arc::new(dataset),
                    }],
                },
                Some(lease),
            )
        }
        SourceSelection::Adapter {
            format: saved_format,
            block,
            time,
            decoded_sha256,
        } => {
            let actual = AdapterFormat::detect_from_path(path)
                .filter(|format| format.as_str() == saved_format)
                .ok_or_else(|| failed("the VTK reader for this source changed"))?;
            let config = confined_config(actual, path)?;
            let catalog =
                inspect_adapter(&config, saved_format, path, cancellation).map_err(failed)?;
            let default = catalog.default_block.as_deref().or_else(|| {
                matches!(
                    actual,
                    AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed
                )
                .then_some("internalMesh")
            });
            if let Some(block) = block {
                let located = block.index.map_or_else(
                    || default == Some(block.name.as_str()),
                    |index| catalog.blocks.get(index) == Some(&block.name),
                );
                if !located {
                    return Err(failed(
                        "the selected VTK block name and index are no longer present",
                    ));
                }
            } else if default.is_some() {
                return Err(failed(
                    "the saved project does not name the VTK block to open",
                ));
            }
            if time.is_some_and(|time| !catalog.times.contains(&time))
                || (time.is_none() && !catalog.times.is_empty())
            {
                return Err(failed("the selected VTK time step is no longer present"));
            }
            let request = AdapterRequest {
                format: saved_format.clone(),
                source: path.to_path_buf(),
                block: block.as_ref().map(|block| block.name.clone()),
                object_kind: None,
                time: *time,
                fields: None,
                extent: None,
            };
            let authority = SourceGeneration::default();
            let read = |exodus_results| {
                read_adapter_with_results(
                    &config,
                    &request,
                    budgets.budget(),
                    cancellation,
                    &authority,
                    authority.current(),
                    exodus_results,
                )
            };
            let result = read(actual == AdapterFormat::Exodus);
            let result = if actual == AdapterFormat::Exodus
                && let Some(expected) = decoded_sha256.as_ref()
                && !result
                    .as_ref()
                    .is_ok_and(|read| &read.decoded_sha256 == expected)
                && let Ok(previous) = read(false)
                && &previous.decoded_sha256 == expected
            {
                Ok(previous)
            } else {
                result
            }
            .map_err(failed)?;
            *decoded_sha256 = Some(result.decoded_sha256);
            (
                TimeSeries {
                    frames: vec![Frame {
                        time: time.unwrap_or(0.0),
                        dataset: Arc::new(result.dataset),
                    }],
                },
                None,
            )
        }
    };
    let fingerprint = finish_fingerprint(&selection, path, cancellation, before)?;
    let Some(first) = series.frames.first() else {
        return Err(failed("the source has no frames"));
    };
    let mut estimate = SourceEstimate::from_dataset(&first.dataset);
    for frame in &series.frames[1..] {
        estimate.file_bytes = estimate
            .file_bytes
            .saturating_add(SourceEstimate::from_dataset(&frame.dataset).file_bytes);
    }
    drop(native_lease);
    let admission = budgets.admit_estimate(estimate, 1, &path.display().to_string())?;
    Ok((
        OpenedSource::imported(path.to_path_buf(), fingerprint, selection, series)?,
        admission,
    ))
}

fn finish_fingerprint(
    selection: &SourceSelection,
    path: &Path,
    cancellation: &CancellationToken,
    before: Result<String, String>,
) -> Result<Result<String, String>, WorkflowError> {
    ProductBudgets::check_cancelled(cancellation)?;
    let Ok(before) = before else {
        return Ok(before);
    };
    let after = selection.fingerprint_cancellable(path, cancellation);
    ProductBudgets::check_cancelled(cancellation)?;
    let problem = match after {
        Ok(after) if before == after => return Ok(Ok(before)),
        Ok(_) => WorkflowError::SourceChanged {
            path: path.to_path_buf(),
        },
        Err(error) => WorkflowError::Project(error),
    };
    if matches!(selection, SourceSelection::Adapter { .. }) {
        Ok(Err(problem.to_string()))
    } else {
        Err(problem)
    }
}

fn format_error(error: crate::formats::FormatError) -> WorkflowError {
    match error {
        crate::formats::FormatError::Admission(error) => WorkflowError::Admission(error),
        error => WorkflowError::ImportedFormat(error),
    }
}

fn confined_config(format: AdapterFormat, path: &Path) -> Result<AdapterConfig, WorkflowError> {
    let mut config = AdapterConfig::discover_default().map_err(failed)?;
    if crate::confinement::FilesystemConfinement::available() {
        config.readable_roots = Some(vec![format.source_root(path).map_err(failed)?]);
    }
    Ok(config)
}

fn unsupported(path: &Path) -> WorkflowError {
    WorkflowError::UnsupportedSourceExtension {
        path: path.to_path_buf(),
    }
}

fn failed(error: impl std::fmt::Display) -> WorkflowError {
    WorkflowError::Imported(error.to_string())
}
