use std::path::Path;

use isogaze_core::{
    Association, Dataset,
    admission::{AdmissionError, ProductBudgets, SourceAdmission},
    formats::{
        DECODE_RESERVATION, FORMATS, Format, FormatError, is_extended_vtu, read_frd_file_admitted,
        read_mesh, read_surface_file_admitted, read_vtk_file_admitted, write_dataset,
    },
    graph::CancellationToken,
    resources::Resources,
};
use serde_json::json;

use crate::{
    CliError, EXIT_INVALID_INPUT, EXIT_REFUSED, EXIT_RUNTIME_IO, EXIT_UNSUPPORTED, print_report,
    product_budgets, report_resources,
};

pub(super) fn format_error(error: FormatError) -> CliError {
    let code = match error {
        FormatError::Admission(error) => return CliError::from_admission(error),
        FormatError::Limit => EXIT_REFUSED,
        FormatError::Io(_) => EXIT_RUNTIME_IO,
        FormatError::Unsupported(_) => EXIT_UNSUPPORTED,
        _ => EXIT_INVALID_INPUT,
    };
    CliError {
        code,
        message: error.to_string(),
    }
}

pub(super) fn read_streamed(
    path: &Path,
    format: Format,
    budgets: &ProductBudgets,
) -> Result<Option<(Dataset, SourceAdmission)>, CliError> {
    let token = CancellationToken::default();
    let progress = &mut |_| {};
    match format {
        Format::Vtu | Format::Vtk => {
            read_vtk_file_admitted(path, format, 1, budgets, &token, progress)
        }
        Format::Stl | Format::Ply => {
            read_surface_file_admitted(path, format, 1, budgets, &token, progress)
        }
        _ => Ok(None),
    }
    .map_err(format_error)
}

pub(super) fn list() -> Result<(), CliError> {
    let formats: Vec<_> = FORMATS.iter().map(|(_, name, extensions, write)| {
        json!({"name": name, "extensions": extensions, "write": write})
    }).collect();
    println!("{}", json!(formats));
    Ok(())
}

pub(super) fn read(path: &Path, format: Format) -> Result<Dataset, CliError> {
    if format.is_native_mesh() || format == Format::Vtu {
        read_mesh(path, format, 1).map_err(format_error)
    } else {
        Err(CliError {
            code: EXIT_UNSUPPORTED,
            message: "conversion requires a native mesh".into(),
        })
    }
}

pub(super) fn convert(source: &str, destination: &str) -> Result<(), CliError> {
    let source = Path::new(source);
    let destination = Path::new(destination);
    let source_format =
        Format::detect(source).ok_or_else(|| CliError::invalid("unknown source extension"))?;
    let destination_format = Format::detect(destination)
        .ok_or_else(|| CliError::invalid("unknown destination extension"))?;
    let budgets = product_budgets()?;
    if source_format == Format::Vtu {
        match budgets.admit_vtu(source) {
            Ok(_admission) => {
                let data =
                    isogaze_core::vtk_xml::read_vtu_ascii(source, 1).map_err(CliError::from_vtu)?;
                return write_dataset(destination, destination_format, &data).map_err(format_error);
            }
            Err(AdmissionError::Vtu(error)) if is_extended_vtu(&error) => {}
            Err(error) => return Err(CliError::from_admission(error)),
        }
    }
    if let Some((dataset, _admission)) = read_streamed(source, source_format, &budgets)? {
        return write_dataset(destination, destination_format, &dataset).map_err(format_error);
    }
    if source_format == Format::Frd {
        let (frames, _admission) = read_frd_file_admitted(
            source,
            1,
            &budgets,
            &CancellationToken::default(),
            &mut |_| {},
        )
        .map_err(format_error)?;
        return write_dataset(destination, destination_format, &frames[0].dataset)
            .map_err(format_error);
    }
    let _reservation = budgets
        .reserve(
            Resources {
                memory: DECODE_RESERVATION,
                ..Resources::default()
            },
            &source.display().to_string(),
        )
        .map_err(CliError::from_admission)?;
    write_dataset(
        destination,
        destination_format,
        &read(source, source_format)?,
    )
    .map_err(format_error)
}

pub(super) fn report(
    path: &str,
    format: Format,
    validate: bool,
    projection: Option<&[(Association, String)]>,
) -> Result<(), CliError> {
    report_at(path, format, validate, projection, None)
}

pub(super) fn report_at(
    path: &str,
    format: Format,
    validate: bool,
    projection: Option<&[(Association, String)]>,
    time: Option<f64>,
) -> Result<(), CliError> {
    let budgets = product_budgets()?;
    let streamed = read_streamed(Path::new(path), format, &budgets)?;
    let _reservation = if streamed.is_none() && format != Format::Frd {
        Some(
            budgets
                .admit_resources(
                    Resources {
                        memory: DECODE_RESERVATION,
                        ..Resources::default()
                    },
                    path,
                )
                .map_err(CliError::from_admission)?,
        )
    } else {
        None
    };
    let mut frames = None;
    let (mut dataset, _streaming_lease) = if let Some((dataset, admission)) = streamed {
        (dataset, Some(admission))
    } else if format == Format::Frd {
        let (series, mut admission) = read_frd_file_admitted(
            Path::new(path),
            1,
            &budgets,
            &CancellationToken::default(),
            &mut |_| {},
        )
        .map_err(format_error)?;
        let selected = if let Some(time) = time {
            series
                .iter()
                .find(|frame| frame.time == time)
                .ok_or_else(|| CliError::invalid(format!("FRD has no result at time {time}")))?
        } else {
            &series[0]
        };
        let dataset = selected.dataset.as_ref().clone();
        frames = Some(series.iter().map(|frame| json!({
            "step": frame.step, "increment": frame.increment, "time": frame.time,
            "fields": frame.dataset.fields.iter().map(|field| &field.name).collect::<Vec<_>>(),
        })).collect::<Vec<_>>());
        drop(series);
        admission.finish_reading([&dataset]);
        (dataset, Some(admission))
    } else {
        (read(Path::new(path), format)?, None)
    };
    if let Some(projection) = projection {
        dataset.fields = dataset
            .fields
            .iter()
            .filter(|field| {
                projection.iter().any(|(association, name)| {
                    *association == field.association && *name == field.name
                })
            })
            .cloned()
            .collect();
    }
    if validate {
        print_report(path, &dataset);
        report_resources(&budgets, None);
    } else {
        let fields: Vec<_> = dataset.fields.iter().map(|field| {
            json!({
                "name": field.name,
                "association": if field.association == Association::Point { "point" } else { "cell" },
                "dtype": format!("{:?}", field.values.dtype()),
                "components": field.components,
                "tuples": field.tuple_count()
            })
        }).collect();
        let mut output = json!({"point_count": dataset.points.len(), "cell_count": dataset.cells.types.len(), "fields": fields});
        if let Some(frames) = frames {
            output["frames"] = json!(frames);
        }
        println!("{output}");
    }
    Ok(())
}
