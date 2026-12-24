mod capability;
mod case_convert;
mod durability;
mod file_formats;
mod filters;
mod parent_lifetime;
mod partition;
mod picture;
mod picture_memory;
mod pipeline;
mod plugins;
mod product;
mod proposal;
mod script;

use durability::{from_journal, from_lock};
use isogaze_core::{
    journal::{ManifestUpdate, checkpoint_atomic, settle_pending_edit},
    project_lock::{ProjectLock, resolve_project_path},
};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;
use std::{env, fmt::Write as _};

use isogaze_core::{
    Association, Dataset,
    adapter::{
        AdapterConfig, AdapterError, AdapterFormat, AdapterRequest, inspect_adapter, read_adapter,
    },
    admission::{AdmissionError, ProductBudgets},
    catalog::catalog_vtu_ascii,
    execution::{ExecutionError, first_failure},
    export::{
        ExportArtifact, ExportError, FigureSpec, OverwritePolicy, export_history_csv,
        export_history_png, export_history_svg, export_slice_csv_for_node, slice_for_export,
    },
    formats::{Format, is_extended_vtu, supported_extensions},
    graph::CancellationToken,
    operators::{
        Approximation, CellThreshold, ContourResult, OperatorError, ProbeResult, SliceResult,
        SurfaceResult,
    },
    project::{PreviewProject, ProjectError, QualityMode, SourceKind, json_escape},
    publication::PublicationSink,
    recipe::{RecipeError, execute_f_cube_recipe},
    resources::ResourceError,
    synthetic::unit_cube_pressure,
    vtk_multiblock::{MultiblockCatalog, MultiblockError},
    vtk_series::{
        SeriesError, SourceGeneration, catalog_vtu_series, read_selected_vtu_frame,
        read_selected_vtu_frame_projected, read_vtu_series,
    },
    vtk_stream::{FieldStreamError, stream_field_stats},
    vtk_xml::{VtkXmlError, read_vtu_ascii, read_vtu_ascii_projected_reader},
    workflow::{
        WorkflowError, WorkflowOutputs, default_project_for_source, execute_and_publish_workflow,
        execute_workflow, open_source_admitted, run_project_file_admitted,
    },
};

const EXIT_INVALID_INPUT: u8 = 2;
const EXIT_UNSUPPORTED: u8 = 3;
const EXIT_CANCELLED: u8 = 4;
const EXIT_RUNTIME_IO: u8 = 5;
const EXIT_REFUSED: u8 = 6;
const EXIT_VERIFICATION_FAILED: u8 = 7;

const USAGE: &str = "usage: isogaze project <safe-open|recover|checkpoint|autosave|relink> <project.json> [options] | verify <result-or-project> [--project <manifest>] | run <project.json> [--out <result.json>] | accept-mesh <project.json> --engineer <name> --reason <text> | proposal list <project.json> | proposal show <project.json> <id> | proposal approve <project.json> <id> --engineer <name> [--reason <text>] | proposal reject <project.json> <id> --engineer <name> --reason <text> | proposal resolve <project.json> <id> --keep <current|approved> --engineer <name> --reason <text> | solve <case.json> [--mesh <polyMesh|mesh.inp|mesh.json>] [--wall-time <seconds>] [--out <result.json>] [--project <manifest>] | mesh <request.json> [--wall-time <seconds>] [--out <mesh.json>] [--export <new-directory>] [--wall <region>]... | case write <case.json> [--mesh <polyMesh|mesh.inp|mesh.json>] --out <directory> | case convert <case.json> --out <case-v3.json> [--mesh-out <mesh.json>] | case template <laminar-pipe|linear-cantilever> | capability list [--cases <folder>] | capability show <id> | capability check <id> [--cases <folder>] [--case <name>] [--record <evidence.json>] | product show <project.json> | product propose <project.json> <draft.json> | product confirm <project.json> <id> --engineer <name> | product withdraw <project.json> <id> --engineer <name> --reason <text> | agent serve --project <path> | demo | field-stats <file.vtu> --field <name> [--association point|cell] [--tile-values <n>] | script | plugin <install|enable|disable|run> | partition <plan.json> | formats | convert <source> <destination> | inspect <dataset> [--format <fmt>] | validate <dataset> [--format <fmt>] [--block <name|i,j>] [--object-kind <kind>] [--time <t>] [--point-arrays <a,b>] [--cell-arrays <a,b>] | recipe <f-cube.vtu> | history <series.pvd> [--field <name>] [--point <x,y,z>] | save-project <source.pvd|.vtu> --out <project.json> [--filters <filters.json>] [options] | execute <project.json> [--node-vtu <id>] [options] | export <project.json> [--slice-csv <path> [--slice-node <id>]] [options] | picture <dataset|project.json> --out <file.png> [view options] | movie <dataset|project.json> --out <folder|file.gif|file.mp4> (--orbit | --time-steps | --particles <velocity>) [--frames <n>] [--fps <n>] [view options] (view options: --size <WxH> --field <name|none> --association <point|cell> --component <magnitude|x|y|z> --color-map <name> --range <min,max> --log-scale --background <light|gray|dark|white|black|transparent|#rrggbb> --show <surface|edges|wireframe|points> --camera <yaw,pitch,zoom> --orthographic --opacity <0..1> --node-opacity <id=0..1> --volume <samples> --smooth --occlusion --shadows --traced --samples <n> --time <t> --no-legend --no-axes --processor --overwrite) | benchmark <series.pvd> [--trials <n>]";

#[derive(Debug)]
struct CliError {
    code: u8,
    message: String,
}

impl CliError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: EXIT_INVALID_INPUT,
            message: message.into(),
        }
    }

    fn cancelled(message: impl Into<String>) -> Self {
        Self {
            code: EXIT_CANCELLED,
            message: message.into(),
        }
    }

    fn from_case(error: isogaze_pipeline::SolveError) -> Self {
        use isogaze_pipeline::{CaseError, SolveError};
        let code = match error {
            SolveError::Unsupported(_) | SolveError::Case(CaseError::UnsupportedVersion { .. }) => {
                EXIT_UNSUPPORTED
            }
            SolveError::InvalidCase(_) | SolveError::InvalidMesh(_) | SolveError::Case(_) => {
                EXIT_INVALID_INPUT
            }
            SolveError::MeshQuality { .. } => EXIT_VERIFICATION_FAILED,
            SolveError::Cancelled => EXIT_CANCELLED,
            _ => EXIT_RUNTIME_IO,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_vtu(error: VtkXmlError) -> Self {
        let code = match error {
            VtkXmlError::Io { .. } => EXIT_RUNTIME_IO,
            VtkXmlError::UnsupportedDatasetType(_)
            | VtkXmlError::UnsupportedMultiplePieces
            | VtkXmlError::UnsupportedCompression(_)
            | VtkXmlError::UnsupportedFormat { .. }
            | VtkXmlError::UnsupportedAppendedData
            | VtkXmlError::UnsupportedEncoding { .. }
            | VtkXmlError::UnsupportedScalarType(_)
            | VtkXmlError::UnsupportedArrayDtype { .. }
            | VtkXmlError::UnsupportedCellsArray(_)
            | VtkXmlError::UnsupportedFieldData => EXIT_UNSUPPORTED,
            _ => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_series(error: SeriesError) -> Self {
        let code = match error {
            SeriesError::Cancelled => EXIT_CANCELLED,
            SeriesError::Io { .. } | SeriesError::MissingFrameFile { .. } => EXIT_RUNTIME_IO,
            SeriesError::UnsupportedCollectionType(_)
            | SeriesError::UnsupportedCompression(_)
            | SeriesError::UnsupportedGroup { .. }
            | SeriesError::UnsupportedPart { .. }
            | SeriesError::UnsupportedUriScheme { .. }
            | SeriesError::UnsupportedFrameExtension { .. } => EXIT_UNSUPPORTED,
            SeriesError::FrameRead { ref source, .. } => {
                return Self {
                    code: classify_vtu(source),
                    message: error.to_string(),
                };
            }
            SeriesError::Operator { ref source, .. } => {
                return Self {
                    code: classify_operator(source),
                    message: error.to_string(),
                };
            }
            _ => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_recipe(error: RecipeError) -> Self {
        let code = match error {
            RecipeError::Cancelled(_) | RecipeError::Execution(ExecutionError::Cancelled) => {
                EXIT_CANCELLED
            }
            RecipeError::Execution(ref cause) => classify_execution(cause),
            _ => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_project(error: ProjectError) -> Self {
        let code = match error {
            ProjectError::Io { .. }
            | ProjectError::ReplacedNotSynced(_)
            | ProjectError::MissingSourceFile { .. } => EXIT_RUNTIME_IO,
            ProjectError::UnsupportedSchemaVersion { .. } => EXIT_UNSUPPORTED,
            ProjectError::Series(series) => return Self::from_series(series),
            _ => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_project_ref(error: &ProjectError) -> Self {
        let code = match error {
            ProjectError::Io { .. }
            | ProjectError::ReplacedNotSynced(_)
            | ProjectError::MissingSourceFile { .. } => EXIT_RUNTIME_IO,
            ProjectError::UnsupportedSchemaVersion { .. } => EXIT_UNSUPPORTED,
            _ => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_workflow(error: WorkflowError) -> Self {
        match error {
            WorkflowError::Cancelled => Self::cancelled("workflow cancelled"),
            WorkflowError::SourceChanged { .. } => Self {
                code: EXIT_RUNTIME_IO,
                message: error.to_string(),
            },
            WorkflowError::UnsupportedSourceExtension { .. } => Self {
                code: EXIT_UNSUPPORTED,
                message: error.to_string(),
            },
            WorkflowError::Admission(e) => Self::from_admission(e),
            WorkflowError::ImportedFormat(e) => file_formats::format_error(e),
            WorkflowError::Vtu(e) => Self::from_vtu(e),
            WorkflowError::Series(e) => Self::from_series(e),
            WorkflowError::Project(e) => Self::from_project(e),
            WorkflowError::Operator(e) => Self {
                code: classify_operator(&e),
                message: e.to_string(),
            },
            WorkflowError::Execution(ExecutionError::Cancelled) => {
                Self::cancelled("graph execution cancelled")
            }
            WorkflowError::Execution(ref cause) => Self {
                code: classify_execution(cause),
                message: error.to_string(),
            },
            WorkflowError::PartialGraph(ref outputs) => Self {
                code: first_failure(outputs)
                    .and_then(|(_, failure)| failure.cause.as_deref())
                    .map_or(EXIT_INVALID_INPUT, classify_execution),
                message: error.to_string(),
            },
            other => Self {
                code: EXIT_INVALID_INPUT,
                message: other.to_string(),
            },
        }
    }

    fn from_export(error: ExportError) -> Self {
        let code = match error {
            ExportError::Cancelled => EXIT_CANCELLED,
            ExportError::PreviewSubstitutionForbidden => EXIT_UNSUPPORTED,
            ExportError::Io { .. }
            | ExportError::DestinationExists { .. }
            | ExportError::VerificationFailed { .. } => EXIT_RUNTIME_IO,
            ExportError::InvalidFigureSpec { .. }
            | ExportError::EmptyData { .. }
            | ExportError::AmbiguousSlice { .. }
            | ExportError::SliceUnavailable { .. } => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_multiblock(error: MultiblockError) -> Self {
        match error {
            MultiblockError::Cancelled => Self::cancelled("multiblock read cancelled"),
            MultiblockError::Io { .. } => Self {
                code: EXIT_RUNTIME_IO,
                message: error.to_string(),
            },
            MultiblockError::Unsupported(_) => Self {
                code: EXIT_UNSUPPORTED,
                message: error.to_string(),
            },
            MultiblockError::Vtu(e) => Self::from_vtu(e),
            MultiblockError::Reference(e) | MultiblockError::Generation(e) => Self::from_series(e),
            other => Self {
                code: EXIT_INVALID_INPUT,
                message: other.to_string(),
            },
        }
    }

    fn from_admission(error: AdmissionError) -> Self {
        match error {
            AdmissionError::Vtu(e) => return Self::from_vtu(e),
            AdmissionError::Series(e) => return Self::from_series(e),
            _ => {}
        }
        let code = match error {
            AdmissionError::Refused { .. } => EXIT_REFUSED,
            AdmissionError::Cancelled => EXIT_CANCELLED,
            AdmissionError::Estimate { .. }
            | AdmissionError::Vtu(_)
            | AdmissionError::Series(_) => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_stream(error: FieldStreamError) -> Self {
        let code = match &error {
            FieldStreamError::Admission(e) => return Self::from_admission_ref(e, &error),
            FieldStreamError::Cancelled => EXIT_CANCELLED,
            FieldStreamError::Io { .. } | FieldStreamError::Changed => EXIT_RUNTIME_IO,
            FieldStreamError::TileAllocation(_) => EXIT_REFUSED,
            FieldStreamError::FieldNotFound(_) | FieldStreamError::Payload(_) => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: error.to_string(),
        }
    }

    fn from_admission_ref(inner: &AdmissionError, outer: &FieldStreamError) -> Self {
        let code = match inner {
            AdmissionError::Refused { .. } => EXIT_REFUSED,
            AdmissionError::Cancelled => EXIT_CANCELLED,
            _ => EXIT_INVALID_INPUT,
        };
        Self {
            code,
            message: outer.to_string(),
        }
    }

    fn from_adapter(error: AdapterError) -> Self {
        match error {
            AdapterError::WorkerMemory { .. }
            | AdapterError::Resource(ResourceError::TooLarge | ResourceError::Busy) => Self {
                code: EXIT_REFUSED,
                message: error.to_string(),
            },
            AdapterError::Unavailable(_) | AdapterError::Unsupported(_) => Self {
                code: EXIT_UNSUPPORTED,
                message: error.to_string(),
            },
            AdapterError::Resource(ResourceError::Cancelled) => {
                Self::cancelled("adapter request cancelled")
            }
            AdapterError::Io(_) | AdapterError::OutputLimit(_) | AdapterError::Resource(_) => {
                Self {
                    code: EXIT_RUNTIME_IO,
                    message: error.to_string(),
                }
            }
            AdapterError::Vtu(e) => Self::from_vtu(e),
            AdapterError::Generation(e) => Self::from_series(e),
            AdapterError::InvalidRequest(_) | AdapterError::Worker(_) => Self {
                code: EXIT_INVALID_INPUT,
                message: error.to_string(),
            },
        }
    }
}

fn classify_vtu(error: &VtkXmlError) -> u8 {
    match error {
        VtkXmlError::Io { .. } => EXIT_RUNTIME_IO,
        VtkXmlError::UnsupportedDatasetType(_)
        | VtkXmlError::UnsupportedMultiplePieces
        | VtkXmlError::UnsupportedCompression(_)
        | VtkXmlError::UnsupportedFormat { .. }
        | VtkXmlError::UnsupportedAppendedData
        | VtkXmlError::UnsupportedEncoding { .. }
        | VtkXmlError::UnsupportedScalarType(_)
        | VtkXmlError::UnsupportedArrayDtype { .. }
        | VtkXmlError::UnsupportedCellsArray(_)
        | VtkXmlError::UnsupportedFieldData => EXIT_UNSUPPORTED,
        _ => EXIT_INVALID_INPUT,
    }
}

fn classify_execution(error: &ExecutionError) -> u8 {
    match error {
        ExecutionError::Operator { source, .. } => classify_operator(source),
        ExecutionError::UnsupportedPortConnection { .. } => EXIT_UNSUPPORTED,
        _ => EXIT_INVALID_INPUT,
    }
}

fn classify_operator(error: &OperatorError) -> u8 {
    match error {
        OperatorError::UnsupportedCellCount { .. }
        | OperatorError::UnsupportedCellType { .. }
        | OperatorError::UnsupportedHexahedronShape { .. }
        | OperatorError::CellContourField { .. }
        | OperatorError::CurvedCell { .. }
        | OperatorError::UnsupportedNonLinearField { .. } => EXIT_UNSUPPORTED,
        _ => EXIT_INVALID_INPUT,
    }
}

fn main() -> ExitCode {
    match run(env::args().skip(1).collect()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("isogaze: {}", error.message);
            ExitCode::from(error.code)
        }
    }
}

fn run(args: Vec<String>) -> Result<(), CliError> {
    let Some(command) = args.first().map(String::as_str) else {
        return Err(CliError::invalid(USAGE));
    };
    let rest = &args[1..];
    match command {
        "--help" | "-h" => {
            println!("{USAGE}");
            Ok(())
        }
        "agent" => match rest {
            [serve, flag, project] if serve == "serve" && flag == "--project" => {
                isogaze_agent::serve(project).map_err(|error| CliError {
                    code: EXIT_RUNTIME_IO,
                    message: error.to_string(),
                })
            }
            _ => Err(CliError::invalid(USAGE)),
        },
        "verify" => verify(rest),
        "project" => durability::run(rest),

        "run" => pipeline::run(rest),
        "proposal" => proposal::run(rest),
        "accept-mesh" => pipeline::accept_mesh(rest),
        "solve" => solve(rest),
        "mesh" => mesh(rest),
        "case" => case(rest),
        "demo" if rest.is_empty() => demo(),
        "plugin" => plugins::run(rest),
        "partition" if rest.len() == 1 => partition::run(Path::new(&rest[0])),
        "partition-worker" if rest.is_empty() => partition::worker(false),
        "partition-worker" if rest == ["--parent-pipe"] => partition::worker(true),
        "plugin-worker" => plugins::worker(rest),
        "script" if rest.is_empty() => script::run(),
        "formats" if rest.is_empty() => file_formats::list(),
        "product" => product::run(rest),
        "capability" if !rest.is_empty() => capability::run(rest),
        "convert" if rest.len() == 2 => file_formats::convert(&rest[0], &rest[1]),
        "inspect" if !rest.is_empty() => inspect(rest),
        "validate" if !rest.is_empty() => validate(rest),
        "recipe" if rest.len() == 1 => recipe(&rest[0]),
        "history" if !rest.is_empty() => history(rest),
        "field-stats" if !rest.is_empty() => field_stats(rest),
        "save-project" if !rest.is_empty() => save_project(rest),
        "execute" if !rest.is_empty() => execute_project(rest),
        "export" if !rest.is_empty() => export_project(rest),
        "picture" if !rest.is_empty() => picture::picture(rest),
        "movie" if !rest.is_empty() => picture::movie(rest),
        "benchmark" if !rest.is_empty() => benchmark(rest),
        _ => Err(CliError::invalid(USAGE)),
    }
}

fn verify(args: &[String]) -> Result<(), CliError> {
    use isogaze_core::project::LoadedProject;
    use isogaze_verify::{VerificationReport, VerificationRequest};

    let (input, destination) = match args {
        [input] => (input, None),
        [input, flag, destination] if flag == "--project" => (input, Some(destination)),
        _ => return Err(CliError::invalid(USAGE)),
    };
    let raw = std::fs::read(input).map_err(|error| CliError {
        code: EXIT_RUNTIME_IO,
        message: error.to_string(),
    })?;
    let value: serde_json::Value =
        serde_json::from_slice(&raw).map_err(|error| CliError::invalid(error.to_string()))?;
    let mut journaled = Ok(());
    let mut unsynced = None;
    let report = if value.get("inputs").is_some() {
        let request: VerificationRequest =
            serde_json::from_value(value).map_err(|error| CliError::invalid(error.to_string()))?;
        let report = request
            .run()
            .map_err(|error| CliError::invalid(error.to_string()))?;
        if let Some(path) = destination {
            let path = Path::new(path).canonicalize().map_err(pipeline::runtime)?;
            let lock = ProjectLock::try_acquire(&path).map_err(from_lock)?;
            let update = ManifestUpdate::begin(&lock).map_err(from_journal)?;
            let loaded = PreviewProject::load_safe(&path).map_err(CliError::from_project)?;
            unsynced = unless_stored(report.store_project(loaded))?;
            journaled = update.commit().map(|_| ());
        }
        report
    } else if destination.is_none() && value.get("dataset").is_some() {
        let report: VerificationReport =
            serde_json::from_value(value["verification_report"].clone())
                .map_err(|error| CliError::invalid(error.to_string()))?;
        report
            .validate_solver_report()
            .map_err(|error| CliError::invalid(error.to_string()))?;
        report
    } else if destination.is_none() {
        let loaded: LoadedProject =
            PreviewProject::load_safe(input).map_err(CliError::from_project)?;
        match VerificationReport::read_solver_project(&loaded.project) {
            Err(isogaze_verify::ReportError::MissingReport) => {
                VerificationReport::read_project(&loaded)
            }
            result => result,
        }
        .map_err(|error| CliError::invalid(error.to_string()))?
    } else {
        return Err(CliError::invalid(
            "--project requires a verification result input",
        ));
    };
    println!(
        "{}",
        serde_json::to_string_pretty(&report)
            .map_err(|error| CliError::invalid(error.to_string()))?
    );
    unsynced.map_or(Ok(()), Err)?;
    journaled.map_err(from_journal)?;
    require_verified(&report)
}

fn unless_stored(
    stored: Result<(), isogaze_verify::ReportError>,
) -> Result<Option<CliError>, CliError> {
    match stored {
        Ok(()) => Ok(None),
        Err(error) if error.is_stored() => Ok(Some(CliError {
            code: EXIT_RUNTIME_IO,
            message: error.to_string(),
        })),
        Err(error) => Err(CliError::invalid(error.to_string())),
    }
}

fn require_verified(report: &isogaze_verify::VerificationReport) -> Result<(), CliError> {
    capability::state_level(&isogaze_pipeline::ResultStanding::of_report(report));
    if report.verdict == isogaze_verify::Verdict::Fail {
        return Err(CliError {
            code: EXIT_VERIFICATION_FAILED,
            message: "Verification failed".into(),
        });
    }
    Ok(())
}

fn case(args: &[String]) -> Result<(), CliError> {
    use isogaze_pipeline::{CaseDocument, PreparedCase, Template};

    match args {
        [action, name] if action == "template" => {
            let template = Template::ALL
                .into_iter()
                .find(|template| template.name() == name)
                .ok_or_else(|| CliError::invalid(USAGE))?;
            let offered = isogaze_pipeline::RegisteredCapability::find(template.capability())
                .map_err(CliError::from_case)?;
            let standing = offered.standing(offered.evidence());
            eprintln!("{}: {}", standing.level_text, standing.title);
            print!("{}", template.document());
            Ok(())
        }
        [action, document, options @ ..] if action == "write" => {
            let mut mesh = None;
            let mut output = None;
            for option in options.chunks(2) {
                match option {
                    [flag, path] if flag == "--mesh" && mesh.is_none() => {
                        mesh = Some(Path::new(path));
                    }
                    [flag, path] if flag == "--out" && output.is_none() => {
                        output = Some(Path::new(path));
                    }
                    _ => return Err(CliError::invalid(USAGE)),
                }
            }
            let output = output.ok_or_else(|| CliError::invalid(USAGE))?;
            let token = isogaze_core::graph::CancellationToken::default();
            let prepared = CaseDocument::read(Path::new(document))
                .and_then(|document| PreparedCase::new(document, mesh, &token))
                .map_err(CliError::from_case)?;
            prepared.write_input(output).map_err(CliError::from_case)?;
            println!("{}", serde_json::json!(prepared.summary(output.into())));
            Ok(())
        }
        [action, document, options @ ..] if action == "convert" => {
            case_convert::convert(Path::new(document), options)
        }
        _ => Err(CliError::invalid(USAGE)),
    }
}

fn solve(args: &[String]) -> Result<(), CliError> {
    use isogaze_pipeline::{CaseDocument, DISK_BYTES, Docker, MEMORY_BYTES, PreparedCase};

    let [case, options @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    let mut output = None;
    let mut project = None;
    let mut mesh = None;
    let mut wall_time = None;
    for option in options.chunks(2) {
        match option {
            [flag, path] if flag == "--out" && output.is_none() => output = Some(path),
            [flag, path] if flag == "--project" && project.is_none() => project = Some(path),
            [flag, path] if flag == "--mesh" && mesh.is_none() => mesh = Some(Path::new(path)),
            [flag, seconds] if flag == "--wall-time" && wall_time.is_none() => {
                wall_time = Some(parse_wall_time(seconds)?);
            }
            _ => return Err(CliError::invalid(USAGE)),
        }
    }
    let project = project
        .map(|path| Path::new(path).canonicalize())
        .transpose()
        .map_err(pipeline::runtime)?;
    let lock = project
        .as_deref()
        .map(ProjectLock::try_acquire)
        .transpose()
        .map_err(from_lock)?;
    let update = lock
        .as_ref()
        .map(ManifestUpdate::begin)
        .transpose()
        .map_err(from_journal)?;
    let load_project = || {
        project
            .as_deref()
            .map(PreviewProject::load_safe)
            .transpose()
            .map_err(CliError::from_project)
    };
    load_project()?;
    let token = isogaze_core::graph::CancellationToken::default();
    let prepared = CaseDocument::read(Path::new(case))
        .and_then(|document| PreparedCase::new(document, mesh, &token))
        .map_err(CliError::from_case)?;
    let stage = prepared.stage().map_err(CliError::from_case)?;
    let admitted = prepared.admit().map_err(CliError::from_case)?;
    let budgets = product_budgets()?;
    let _lease = budgets
        .reserve(
            isogaze_core::resources::Resources {
                memory: MEMORY_BYTES * 2,
                disk: DISK_BYTES,
                shared: 0,
            },
            "solver and Docker client",
        )
        .map_err(CliError::from_admission)?;
    let result = Docker::local()
        .and_then(|docker| {
            docker.solve(
                &stage,
                &admitted,
                &env::temp_dir(),
                wall_time.unwrap_or_default().into(),
                &token,
                |_| {},
            )
        })
        .and_then(|solution| solution.verify(&admitted))
        .map_err(CliError::from_case)?;
    let destination = output.map(PathBuf::from);
    if let Some(path) = &destination {
        result.publish(path, &token).map_err(CliError::from_case)?;
    }
    let unsynced = match load_project()? {
        Some(loaded) => unless_stored(
            result
                .verification_report
                .store_solver_project(loaded.project, &loaded.project_path),
        )?,
        None => None,
    };
    let journaled = update.map(ManifestUpdate::commit).transpose();
    println!("{}", serde_json::json!(result.summary(destination)));
    unsynced.map_or(Ok(()), Err)?;
    journaled.map_err(from_journal)?;
    require_verified(&result.verification_report)
}

fn parse_wall_time(seconds: &str) -> Result<isogaze_pipeline::WallTime, CliError> {
    seconds
        .parse()
        .map_err(|_| CliError::invalid("--wall-time needs a whole number of seconds"))
        .and_then(|seconds| {
            isogaze_pipeline::WallTime::from_seconds(seconds).map_err(CliError::from_case)
        })
}

fn mesh(args: &[String]) -> Result<(), CliError> {
    use isogaze_pipeline::{DISK_BYTES, Docker, MEMORY_BYTES, MeshJob, SolveError, Solver};

    let map_error = |error: SolveError| match error {
        SolveError::InvalidMesh(_) => CliError::invalid(error.to_string()),
        _ => CliError {
            code: EXIT_RUNTIME_IO,
            message: error.to_string(),
        },
    };
    let [request, options @ ..] = args else {
        return Err(CliError::invalid(USAGE));
    };
    let mut output = None;
    let mut export = None;
    let mut walls = Vec::new();
    let mut wall_time = None;
    for option in options.chunks(2) {
        match option {
            [flag, path] if flag == "--out" && output.is_none() => {
                output = Some(PathBuf::from(path));
            }
            [flag, path] if flag == "--export" && export.is_none() => {
                export = Some(PathBuf::from(path));
            }
            [flag, region] if flag == "--wall" => walls.push(region.clone()),
            [flag, seconds] if flag == "--wall-time" && wall_time.is_none() => {
                wall_time = Some(parse_wall_time(seconds)?);
            }
            _ => return Err(CliError::invalid(USAGE)),
        }
    }
    let job = MeshJob::read(Path::new(request)).map_err(map_error)?;
    let solver = job.request().solver;
    if !walls.is_empty() && (export.is_none() || solver != Solver::OpenFoam) {
        return Err(CliError::invalid(
            "--wall names wall patches of an open_foam mesh and needs --export",
        ));
    }
    for path in output.iter().chain(&export) {
        if path.symlink_metadata().is_ok() {
            return Err(CliError::invalid(format!(
                "{} already exists",
                path.display()
            )));
        }
    }
    if let (Some(output), Some(export)) = (&output, &export) {
        let [artifact, directory] = [resolved(output)?, resolved(export)?];
        if artifact.starts_with(&directory) || directory.starts_with(&artifact) {
            return Err(CliError::invalid(
                "--out and --export need separate paths, and neither can be inside the other",
            ));
        }
    }
    let budgets = product_budgets()?;
    let _lease = budgets
        .reserve(
            isogaze_core::resources::Resources {
                memory: MEMORY_BYTES * 2,
                disk: DISK_BYTES,
                shared: 0,
            },
            "mesher and Docker client",
        )
        .map_err(CliError::from_admission)?;
    let token = isogaze_core::graph::CancellationToken::default();
    let result = Docker::local()
        .and_then(|docker| {
            docker.mesh(
                &job.stage()?,
                &job,
                &env::temp_dir(),
                wall_time.unwrap_or_default().into(),
                &token,
            )
        })
        .map_err(map_error)?;
    if let Some(destination) = &export {
        result.export(destination, &walls).map_err(map_error)?;
    }
    if let Some(path) = &output
        && let Err(error) = result.publish(path, &token)
    {
        let mut error = map_error(error);
        if let Some(created) = &export
            && let Err(left) = std::fs::remove_dir_all(created)
        {
            error.message += &format!(". {} could not be removed: {left}", created.display());
        }
        return Err(error);
    }
    println!("{}", serde_json::json!(result.summary(output, export)));
    Ok(())
}

fn resolved(path: &Path) -> Result<PathBuf, CliError> {
    let absolute =
        std::path::absolute(path).map_err(|error| CliError::invalid(error.to_string()))?;
    Ok(absolute
        .ancestors()
        .find_map(|ancestor| {
            let rest = absolute.strip_prefix(ancestor).ok()?;
            Some(ancestor.canonicalize().ok()?.join(rest))
        })
        .unwrap_or(absolute))
}

fn product_budgets() -> Result<ProductBudgets, CliError> {
    ProductBudgets::detect(&env::temp_dir()).map_err(CliError::from_admission)
}

fn report_resources(budgets: &ProductBudgets, worker_peak: Option<u64>) {
    if env::var_os("ISOGAZE_RESOURCE_REPORT").is_none() {
        return;
    }
    let (limit, held) = (budgets.limits(), budgets.held());
    let peak = worker_peak.map_or_else(|| "null".to_string(), |v| v.to_string());
    let host = isogaze_core::resources::host_memory_snapshot().ok();
    let host_json = host.map_or_else(
        || "null".to_string(),
        |h| {
            format!(
                r#"{{"total":{},"available":{}}}"#,
                h.total_bytes, h.available_bytes
            )
        },
    );
    eprintln!(
        r#"{{"resource_report":{{"host":{host_json},"limit":{{"memory":{},"staging":{},"shared":{}}},"held":{{"memory":{},"staging":{},"shared":{}}},"worker_peak_footprint":{peak},"worker_metric":"{}"}}}}"#,
        limit.memory,
        limit.disk,
        limit.shared,
        held.memory,
        held.disk,
        held.shared,
        isogaze_core::footprint::metric_name(),
    );
}

fn demo() -> Result<(), CliError> {
    let data = unit_cube_pressure(1).map_err(|e| CliError::invalid(e.to_string()))?;
    print_report("synthetic:unit-cube-pressure", &data);
    Ok(())
}

fn is_vtm_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vtm"))
}

fn format_json_string_list(items: &[String]) -> String {
    items
        .iter()
        .map(|s| format!("\"{}\"", json_escape(s)))
        .collect::<Vec<_>>()
        .join(",")
}

fn inspect(args: &[String]) -> Result<(), CliError> {
    let path = &args[0];
    let mut format_override: Option<AdapterFormat> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                let raw = take_value(args, &mut i, "--format")?;
                format_override = Some(AdapterFormat::parse(raw).ok_or_else(|| {
                    CliError::invalid(format!(
                        "unsupported --format '{raw}'; see isogaze formats for available adapters"
                    ))
                })?);
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    let path_ref = Path::new(path);
    if let Some(fmt) = format_override {
        return inspect_via_adapter(path_ref, fmt);
    }

    if SourceKind::from_path(path_ref) == Some(SourceKind::Pvd) {
        let catalog = catalog_vtu_series(path).map_err(CliError::from_series)?;
        let frames = catalog
            .frames
            .iter()
            .map(|f| {
                format!(
                    r#"{{"frame_index":{},"time":{},"file":"{}"}}"#,
                    f.frame_index,
                    fmt_json_f64(f.time),
                    json_escape(&f.file),
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let fields = format_catalog_fields(&catalog.reference_frame.fields);
        println!(
            r#"{{"source_kind":"pvd","frame_count":{},"point_count":{},"cell_count":{},"frames":[{frames}],"fields":[{fields}]}}"#,
            catalog.frames.len(),
            catalog.reference_frame.number_of_points,
            catalog.reference_frame.number_of_cells,
        );
        return Ok(());
    }
    if SourceKind::from_path(path_ref) == Some(SourceKind::Vtu) {
        let catalog = match catalog_vtu_ascii(path) {
            Ok(catalog) => catalog,
            Err(error) if is_extended_vtu(&error) => {
                return file_formats::report(path, Format::Vtu, false, None);
            }
            Err(error) => return Err(CliError::from_vtu(error)),
        };
        let fields = format_catalog_fields(&catalog.fields);
        println!(
            r#"{{"point_count":{},"cell_count":{},"fields":[{fields}]}}"#,
            catalog.number_of_points, catalog.number_of_cells,
        );
        return Ok(());
    }
    if is_vtm_path(path_ref) {
        let catalog = MultiblockCatalog::open(path_ref).map_err(CliError::from_multiblock)?;
        let limit = 256;
        let truncated = catalog.block_count() > limit;
        let blocks = catalog
            .blocks()
            .take(limit)
            .map(|b| {
                let idx = b
                    .indices
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(",");
                let name_json = b
                    .name
                    .as_deref()
                    .map_or_else(|| "null".to_string(), |n| format!("\"{}\"", json_escape(n)));
                format!(
                    r#"{{"indices":[{idx}],"name":{name_json},"file":"{}"}}"#,
                    json_escape(&b.file)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        println!(
            r#"{{"source_kind":"vtm","block_count":{},"manifest_bytes_read":{},"truncated":{},"blocks":[{blocks}]}}"#,
            catalog.block_count(),
            catalog.manifest_bytes_read,
            truncated,
        );
        return Ok(());
    }
    if let Some(fmt) = AdapterFormat::detect_from_path(path_ref) {
        return inspect_via_adapter(path_ref, fmt);
    }
    if let Some(format) = Format::detect(path_ref).filter(|format| format.is_native_mesh()) {
        return file_formats::report(path, format, false, None);
    }
    Err(CliError {
        code: EXIT_UNSUPPORTED,
        message: format!(
            "unsupported source format for '{path}'. Supported formats: {}",
            supported_extensions()
        ),
    })
}

fn inspect_via_adapter(path: &Path, format: AdapterFormat) -> Result<(), CliError> {
    if !path.is_file() {
        return Err(CliError {
            code: EXIT_RUNTIME_IO,
            message: format!("source file does not exist: {}", path.display()),
        });
    }
    let config = AdapterConfig::discover_default().map_err(CliError::from_adapter)?;
    let catalog = inspect_adapter(
        &config,
        format.as_str(),
        path,
        &CancellationToken::default(),
    )
    .map_err(CliError::from_adapter)?;
    let times = catalog
        .times
        .iter()
        .map(|t| fmt_json_f64(*t))
        .collect::<Vec<_>>()
        .join(",");
    let blocks = format_json_string_list(&catalog.blocks);
    let point_arrays = format_json_string_list(&catalog.point_arrays);
    let cell_arrays = format_json_string_list(&catalog.cell_arrays);
    let default_block = catalog
        .default_block
        .as_deref()
        .map_or_else(|| "null".to_string(), |b| format!("\"{}\"", json_escape(b)));
    println!(
        r#"{{"source_kind":"{}","backend":"{}","version":"{}","times":[{times}],"default_block":{default_block},"blocks":[{blocks}],"available_arrays":{{"point":[{point_arrays}],"cell":[{cell_arrays}]}}}}"#,
        json_escape(&catalog.format),
        json_escape(&catalog.backend),
        json_escape(&catalog.version),
    );
    Ok(())
}

fn format_catalog_fields(fields: &[isogaze_core::catalog::FieldCatalogEntry]) -> String {
    fields
        .iter()
        .map(|field| {
            let association = assoc_str(field.association);
            format!(
                r#"{{"name":"{}","association":"{association}","dtype":"{:?}","components":{},"expected_tuples":{}}}"#,
                json_escape(&field.name),
                field.dtype,
                field.components,
                field.expected_tuples,
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn parse_csv_names(raw: &str) -> Vec<String> {
    if raw.trim().is_empty() {
        Vec::new()
    } else {
        raw.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .collect()
    }
}

fn parse_block_indices(raw: &str) -> Result<Vec<usize>, CliError> {
    let parts: Result<Vec<usize>, _> = raw
        .split(',')
        .map(|s| {
            s.trim()
                .parse::<usize>()
                .map_err(|_| CliError::invalid(format!("invalid block index list '{raw}'")))
        })
        .collect();
    let indices = parts?;
    if indices.is_empty() {
        return Err(CliError::invalid("--block index list must not be empty"));
    }
    Ok(indices)
}

fn validate(args: &[String]) -> Result<(), CliError> {
    let path = &args[0];
    let mut format_override: Option<AdapterFormat> = None;
    let mut block: Option<String> = None;
    let mut object_kind: Option<String> = None;
    let mut time: Option<f64> = None;
    let mut point_arrays: Option<Vec<String>> = None;
    let mut cell_arrays: Option<Vec<String>> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--format" => {
                let raw = take_value(args, &mut i, "--format")?;
                format_override = Some(AdapterFormat::parse(raw).ok_or_else(|| {
                    CliError::invalid(format!(
                        "unsupported --format '{raw}'; see isogaze formats for available adapters"
                    ))
                })?);
            }
            "--block" => block = Some(take_value(args, &mut i, "--block")?.to_string()),
            "--object-kind" => {
                object_kind = Some(take_value(args, &mut i, "--object-kind")?.to_string());
            }
            "--time" => {
                time = Some(parse_f64_arg(
                    take_value(args, &mut i, "--time")?,
                    "--time",
                )?);
            }
            "--point-arrays" => {
                point_arrays = Some(parse_csv_names(take_value(args, &mut i, "--point-arrays")?));
            }
            "--cell-arrays" => {
                cell_arrays = Some(parse_csv_names(take_value(args, &mut i, "--cell-arrays")?));
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    let projection = if point_arrays.is_some() || cell_arrays.is_some() {
        let mut fields = Vec::new();
        if let Some(pts) = &point_arrays {
            for name in pts {
                fields.push((Association::Point, name.clone()));
            }
        }
        if let Some(cells) = &cell_arrays {
            for name in cells {
                fields.push((Association::Cell, name.clone()));
            }
        }
        Some(fields)
    } else {
        None
    };

    let path_ref = Path::new(path);
    if let Some(fmt) = format_override {
        return validate_via_adapter(path_ref, fmt, block, object_kind, time, projection);
    }

    if SourceKind::from_path(path_ref) == Some(SourceKind::Vtu) {
        let budgets = product_budgets()?;
        let _admission = match budgets.admit_vtu(path_ref) {
            Ok(admission) => admission,
            Err(AdmissionError::Vtu(error)) if is_extended_vtu(&error) => {
                return file_formats::report(path, Format::Vtu, true, projection.as_deref());
            }
            Err(error) => return Err(CliError::from_admission(error)),
        };
        let data = match projection.as_deref() {
            Some(fields) => {
                let file = File::open(path_ref).map_err(|source| {
                    CliError::from_vtu(VtkXmlError::Io {
                        path: path_ref.to_path_buf(),
                        source,
                    })
                })?;
                read_vtu_ascii_projected_reader(BufReader::new(file), 1, Some(fields))
            }
            None => read_vtu_ascii(path, 1),
        }
        .map_err(CliError::from_vtu)?;
        print_report(path, &data);
        report_resources(&budgets, None);
        return Ok(());
    }
    if SourceKind::from_path(path_ref) == Some(SourceKind::Pvd) {
        let catalog = catalog_vtu_series(path).map_err(CliError::from_series)?;
        let idx = match time {
            Some(t) => nearest_frame(&catalog.frames, t)
                .ok_or_else(|| CliError::invalid(format!("time {t} is not valid for series")))?,
            None => 0,
        };
        let budgets = product_budgets()?;
        let _admission = budgets
            .admit_pvd_frame(path_ref)
            .map_err(CliError::from_admission)?;
        let selected = match projection.as_deref() {
            Some(fields) => read_selected_vtu_frame_projected(path, idx, 1, Some(fields)),
            None => read_selected_vtu_frame(path, idx, 1),
        }
        .map_err(CliError::from_series)?;
        print_report(path, &selected.frame.dataset);
        report_resources(&budgets, None);
        return Ok(());
    }
    if is_vtm_path(path_ref) {
        let catalog = MultiblockCatalog::open(path_ref).map_err(CliError::from_multiblock)?;
        let indices = match block.as_deref() {
            Some(raw) => parse_block_indices(raw)?,
            None => catalog
                .block(0)
                .map(|b| b.indices)
                .ok_or_else(|| CliError::invalid("multiblock manifest has no leaves"))?,
        };
        let leaf_bytes = catalog
            .lookup_block(&indices)
            .and_then(|b| std::fs::metadata(path_ref.with_file_name(&b.file)).ok())
            .map_or(0, |m| m.len());
        let budgets = product_budgets()?;
        let mut admission = budgets
            .admit_decode(
                isogaze_core::admission::SourceEstimate {
                    points: 0,
                    cells: 0,
                    file_bytes: leaf_bytes.saturating_mul(4),
                },
                &path.to_string(),
            )
            .map_err(CliError::from_admission)?;
        let data = catalog
            .read_block(&indices, 1, projection.as_deref())
            .map_err(CliError::from_multiblock)?;
        admission
            .extend(
                &budgets,
                isogaze_core::resources::Resources {
                    shared: isogaze_core::admission::SourceEstimate::from_dataset(&data)
                        .render_shared(),
                    ..Default::default()
                },
                &path.to_string(),
            )
            .map_err(CliError::from_admission)?;
        print_report(path, &data);
        report_resources(&budgets, None);
        return Ok(());
    }
    if let Some(fmt) = AdapterFormat::detect_from_path(path_ref) {
        return validate_via_adapter(path_ref, fmt, block, object_kind, time, projection);
    }
    if let Some(format) = Format::detect(path_ref).filter(|format| format.is_native_mesh()) {
        if block.is_some() || object_kind.is_some() || (time.is_some() && format != Format::Frd) {
            return Err(CliError::invalid(
                "block, object and time selection are unsupported for this mesh",
            ));
        }
        return file_formats::report_at(path, format, true, projection.as_deref(), time);
    }
    Err(CliError {
        code: EXIT_UNSUPPORTED,
        message: format!(
            "unsupported source format for '{path}'. Supported formats: {}",
            supported_extensions()
        ),
    })
}

fn nearest_frame(frames: &[isogaze_core::vtk_series::PvdFrameCatalog], t: f64) -> Option<usize> {
    if !t.is_finite() {
        return None;
    }
    frames
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (a.time - t).abs().total_cmp(&(b.time - t).abs()))
        .map(|(index, _)| index)
}

fn validate_via_adapter(
    path: &Path,
    format: AdapterFormat,
    mut block: Option<String>,
    object_kind: Option<String>,
    time: Option<f64>,
    fields: Option<Vec<(Association, String)>>,
) -> Result<(), CliError> {
    if !path.is_file() {
        return Err(CliError {
            code: EXIT_RUNTIME_IO,
            message: format!("source file does not exist: {}", path.display()),
        });
    }
    let config = AdapterConfig::discover_default().map_err(CliError::from_adapter)?;
    let token = CancellationToken::default();
    if block.is_none() {
        match format {
            AdapterFormat::OpenFoam | AdapterFormat::OpenFoamDecomposed => {
                block = Some("internalMesh".to_string());
            }
            AdapterFormat::Exodus => {
                let catalog = inspect_adapter(&config, format.as_str(), path, &token)
                    .map_err(CliError::from_adapter)?;
                block = catalog.default_block;
            }
            AdapterFormat::VtkHdf | AdapterFormat::Compatibility(_) => {}
        }
    }
    let request = AdapterRequest {
        format: format.as_str().to_string(),
        source: path.to_path_buf(),
        block,
        object_kind,
        time,
        fields,
        extent: None,
    };
    let budgets = product_budgets()?;
    let authority = SourceGeneration::default();
    let result = read_adapter(
        &config,
        &request,
        budgets.budget(),
        &token,
        &authority,
        authority.current(),
    )
    .map_err(CliError::from_adapter)?;
    let _admission = budgets
        .admit_estimate(
            isogaze_core::admission::SourceEstimate::from_dataset(&result.dataset),
            1,
            &path.display().to_string(),
        )
        .map_err(CliError::from_admission)?;
    print_report(&path.display().to_string(), &result.dataset);
    report_resources(&budgets, result.peak_footprint);
    Ok(())
}

fn field_stats(args: &[String]) -> Result<(), CliError> {
    let path = Path::new(&args[0]);
    let mut field: Option<String> = None;
    let mut association = Association::Point;
    let mut tile_values = isogaze_core::vtk_stream::DEFAULT_TILE_VALUES;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--field" => field = Some(take_value(args, &mut i, "--field")?.to_string()),
            "--association" => {
                association = match take_value(args, &mut i, "--association")? {
                    "point" => Association::Point,
                    "cell" => Association::Cell,
                    other => {
                        return Err(CliError::invalid(format!(
                            "--association must be point or cell, got '{other}'"
                        )));
                    }
                };
            }
            "--tile-values" => {
                tile_values = take_value(args, &mut i, "--tile-values")?
                    .parse()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or_else(|| CliError::invalid("--tile-values must be a positive integer"))?;
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }
    let field = field.ok_or_else(|| CliError::invalid("field-stats requires --field <name>"))?;
    let budgets = product_budgets()?;
    let token = CancellationToken::default();
    let (report, _admission) =
        stream_field_stats(path, association, &field, &budgets, tile_values, &token)
            .map_err(CliError::from_stream)?;
    let stats = report.stats;
    let gpu = |info: &Option<isogaze_core::gpu::GpuInfo>| {
        info.as_ref().map_or_else(
            || "null".to_string(),
            |g| {
                format!(
                    r#"{{"name":"{}","unified":{},"recommended_max_working_set":{},"current_allocated":{}}}"#,
                    json_escape(&g.name),
                    g.unified_memory,
                    g.recommended_max_working_set,
                    g.current_allocated
                )
            },
        )
    };
    println!(
        r#"{{"status":"passed","file":"{}","field":"{}","association":"{}","components":{},"count":{},"min":{},"max":{},"sum":{},"mean":{},"non_finite":{},"file_bytes":{},"bytes_read":{},"tile_kind":"{}","tile_bytes":{},"reserved":{{"memory":{},"staging":{},"shared":{}}},"gpu_before":{},"gpu_during":{}}}"#,
        json_escape(&path.display().to_string()),
        json_escape(&field),
        if association == Association::Point {
            "point"
        } else {
            "cell"
        },
        report.components,
        stats.count,
        fmt_json_f64(stats.min),
        fmt_json_f64(stats.max),
        fmt_json_f64(stats.sum),
        stats
            .mean()
            .map_or_else(|| "null".to_string(), fmt_json_f64),
        stats.non_finite,
        report.file_bytes,
        report.bytes_read,
        report.tile_kind,
        report.tile_bytes,
        report.reserved.memory,
        report.reserved.disk,
        report.reserved.shared,
        gpu(&report.gpu_before),
        gpu(&report.gpu_during),
    );
    report_resources(&budgets, None);
    Ok(())
}

fn history(args: &[String]) -> Result<(), CliError> {
    let path = &args[0];
    let mut field = "pressure".to_string();
    let mut point = [0.5, 0.5, 0.5];
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--field" => {
                field = take_value(args, &mut i, "--field")?.to_string();
            }
            "--point" => {
                point = parse_vec3_arg(take_value(args, &mut i, "--point")?, "--point")?;
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    let budgets = product_budgets()?;
    let _admission = budgets
        .admit_pvd_series(Path::new(path))
        .map_err(CliError::from_admission)?;
    let series = read_vtu_series(path).map_err(CliError::from_series)?;
    let history = series
        .probe_point_scalar_history(&field, point)
        .map_err(CliError::from_series)?;
    let samples = history
        .samples
        .iter()
        .map(|sample| {
            format!(
                r#"{{"time":{},"source_generation":{},"pressure":{},"value":{}}}"#,
                fmt_json_f64(sample.time),
                sample.source_generation,
                fmt_json_f64(sample.value),
                fmt_json_f64(sample.value),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    println!(
        r#"{{"field":"{}","association":"point","dtype":"{:?}","point":[{},{},{}],"sample_mean":{},"time_weighted_mean":{},"trapezoidal_integral":{},"samples":[{samples}]}}"#,
        json_escape(&history.field_name),
        history.source_dtype,
        fmt_json_f64(point[0]),
        fmt_json_f64(point[1]),
        fmt_json_f64(point[2]),
        json_optional_f64_short(history.sample_mean()),
        json_optional_f64_short(history.time_weighted_mean()),
        json_optional_f64_short(history.trapezoidal_time_integral()),
    );
    Ok(())
}

fn recipe(path: &str) -> Result<(), CliError> {
    let budgets = product_budgets()?;
    let _admission = budgets
        .admit_vtu(Path::new(path))
        .map_err(CliError::from_admission)?;
    let dataset = read_vtu_ascii(path, 1).map_err(CliError::from_vtu)?;
    let report = execute_f_cube_recipe(&dataset, 1, &CancellationToken::default())
        .map_err(CliError::from_recipe)?;
    println!(
        "{{\"status\":\"passed\",\"file\":\"{}\",\"revision\":{},\"graph_signature\":{},\"source_generation\":{},\"outputs\":{{\"surface\":{{\"boundary_faces\":{},\"area\":{:.17}}},\"slice\":{{\"point_count\":{},\"area\":{:.17},\"pressure_range\":{},\"pressure_area_mean\":{}}},\"contour\":{{\"point_count\":{},\"area\":{:.17},\"centroid\":{}}},\"threshold\":{{\"selected_cell_indices\":[{}]}},\"probe\":{{\"point_pressure\":{},\"cell_pressure\":{}}}}}}}",
        json_escape(path),
        report.revision,
        report.graph_signature,
        report.source_generation,
        report.surface_face_count,
        report.surface_area,
        report.slice_point_count,
        report.slice_area,
        json_optional_pair(report.slice_pressure_range),
        json_optional_f64(report.slice_pressure_area_mean),
        report.contour_point_count,
        report.contour_area,
        json_optional_point(report.contour_centroid),
        report
            .selected_cell_indices
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(","),
        json_optional_f64(report.point_probe_pressure),
        json_optional_f64(report.cell_probe_pressure),
    );
    Ok(())
}

fn save_project(args: &[String]) -> Result<(), CliError> {
    let source_path = &args[0];
    let mut out_path: Option<PathBuf> = None;
    let mut name_override: Option<String> = None;
    let mut frame_override: Option<usize> = None;
    let mut time_override: Option<f64> = None;
    let mut display_field: Option<String> = None;
    let mut display_assoc: Option<Association> = None;
    let mut quality: Option<QualityMode> = None;
    let mut slice_field: Option<String> = None;
    let mut slice_normal: Option<[f64; 3]> = None;
    let mut slice_offset: Option<f64> = None;
    let mut contour_field: Option<String> = None;
    let mut contour_value: Option<f64> = None;
    let mut threshold_field: Option<String> = None;
    let mut threshold_min: Option<f64> = None;
    let mut threshold_max: Option<f64> = None;
    let mut probe_point: Option<[f64; 3]> = None;
    let mut history_field: Option<String> = None;
    let mut filters: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => out_path = Some(PathBuf::from(take_value(args, &mut i, "--out")?)),
            "--name" => name_override = Some(take_value(args, &mut i, "--name")?.to_string()),
            "--frame" => {
                frame_override = Some(parse_usize_arg(
                    take_value(args, &mut i, "--frame")?,
                    "--frame",
                )?);
            }
            "--time" => {
                time_override = Some(parse_f64_arg(
                    take_value(args, &mut i, "--time")?,
                    "--time",
                )?);
            }
            "--field" => display_field = Some(take_value(args, &mut i, "--field")?.to_string()),
            "--association" => {
                let raw = take_value(args, &mut i, "--association")?;
                display_assoc = Some(match raw {
                    "point" => Association::Point,
                    "cell" => Association::Cell,
                    _ => {
                        return Err(CliError::invalid(format!(
                            "invalid --association '{raw}'; expected 'point' or 'cell'"
                        )));
                    }
                });
            }
            "--quality" => {
                let raw = take_value(args, &mut i, "--quality")?;
                quality = Some(QualityMode::parse(raw).ok_or_else(|| {
                    CliError::invalid(format!(
                        "invalid --quality '{raw}'; expected 'exact' or 'preview'"
                    ))
                })?);
            }
            "--slice-field" => {
                slice_field = Some(take_value(args, &mut i, "--slice-field")?.to_string());
            }
            "--slice-normal" => {
                slice_normal = Some(parse_vec3_arg(
                    take_value(args, &mut i, "--slice-normal")?,
                    "--slice-normal",
                )?);
            }
            "--slice-offset" => {
                slice_offset = Some(parse_f64_arg(
                    take_value(args, &mut i, "--slice-offset")?,
                    "--slice-offset",
                )?);
            }
            "--contour-field" => {
                contour_field = Some(take_value(args, &mut i, "--contour-field")?.to_string());
            }
            "--contour-value" => {
                contour_value = Some(parse_f64_arg(
                    take_value(args, &mut i, "--contour-value")?,
                    "--contour-value",
                )?);
            }
            "--threshold-field" => {
                threshold_field = Some(take_value(args, &mut i, "--threshold-field")?.to_string());
            }
            "--threshold-min" => {
                threshold_min = Some(parse_f64_arg(
                    take_value(args, &mut i, "--threshold-min")?,
                    "--threshold-min",
                )?);
            }
            "--threshold-max" => {
                threshold_max = Some(parse_f64_arg(
                    take_value(args, &mut i, "--threshold-max")?,
                    "--threshold-max",
                )?);
            }
            "--probe" => {
                probe_point = Some(parse_vec3_arg(
                    take_value(args, &mut i, "--probe")?,
                    "--probe",
                )?);
            }
            "--history-field" => {
                history_field = Some(take_value(args, &mut i, "--history-field")?.to_string());
            }
            "--filters" => {
                filters = Some(take_value(args, &mut i, "--filters")?.to_string());
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    let out_path = resolve_project_path(
        &out_path.ok_or_else(|| CliError::invalid("save-project requires --out <path>"))?,
    );
    let budgets = product_budgets()?;
    let (source, _admission) =
        open_source_admitted(source_path, &budgets).map_err(CliError::from_workflow)?;
    let mut project =
        default_project_for_source(&source, &out_path).map_err(CliError::from_workflow)?;

    if let Some(name) = name_override {
        project.name = name;
    }
    if let Some(frame) = frame_override {
        if frame >= source.frame_count() {
            return Err(CliError::invalid(format!(
                "frame index {frame} out of range for {} frame(s)",
                source.frame_count()
            )));
        }
        project.selected_frame_index = frame;
        project.selected_time = source.frame_time(frame);
    }
    if let Some(time) = time_override {
        let idx = source
            .nearest_frame_index(time)
            .ok_or_else(|| CliError::invalid("invalid physical --time"))?;
        project.selected_frame_index = idx;
        project.selected_time = Some(time);
    }
    if let Some(field) = display_field {
        project.display_field = field;
    }
    if let Some(assoc) = display_assoc {
        project.display_association = assoc;
    }
    if let Some(q) = quality {
        project.quality = q;
    }
    if let Some(f) = slice_field {
        project.slice.field = f;
    }
    if let Some(n) = slice_normal {
        project.slice.normal = n;
    }
    if let Some(o) = slice_offset {
        project.slice.offset = o;
    }
    if let Some(f) = contour_field {
        project.contour.field = f;
    }
    if let Some(v) = contour_value {
        project.contour.isovalue = v;
    }
    if let Some(f) = threshold_field {
        project.threshold.field = f;
    }
    if let Some(lo) = threshold_min {
        project.threshold.minimum = lo;
    }
    if let Some(hi) = threshold_max {
        project.threshold.maximum = hi;
    }
    if let Some(pt) = probe_point {
        project.probe_point = pt;
    }
    if let Some(f) = history_field {
        project.history_field = f;
    }
    if let Some(path) = filters {
        filters::store_filters(&mut project, &path)?;
    }

    let lock = ProjectLock::try_acquire(&out_path).map_err(from_lock)?;
    settle_pending_edit(lock.project_path()).map_err(from_journal)?;
    checkpoint_atomic(lock.project_path(), &project).map_err(from_journal)?;
    println!(
        r#"{{"status":"saved","project_path":"{}","schema_version":{},"source_path":"{}","source_kind":"{}","source_sha256":"{}","selected_frame_index":{},"selected_time":{},"quality":"{}"}}"#,
        json_escape(&out_path.display().to_string()),
        project.schema_version,
        json_escape(&project.source_path),
        project.source_kind.as_str(),
        project.source_sha256,
        project.selected_frame_index,
        json_optional_f64_short(project.selected_time),
        project.quality.as_str(),
    );
    Ok(())
}

fn execute_project(args: &[String]) -> Result<(), CliError> {
    let project_path = &args[0];
    let mut revision = 1_u64;
    let mut strict_fingerprint = true;
    let mut cancel_before_run = false;
    let mut node_vtu = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--revision" => {
                revision = parse_u64_arg(take_value(args, &mut i, "--revision")?, "--revision")?;
            }
            "--allow-changed-source" => strict_fingerprint = false,
            "--cancel-before-run" => cancel_before_run = true,
            "--node-vtu" => {
                node_vtu = Some(parse_u64_arg(
                    take_value(args, &mut i, "--node-vtu")?,
                    "--node-vtu",
                )?);
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    let token = CancellationToken::default();
    if cancel_before_run {
        token.cancel();
    }
    let budgets = product_budgets()?;
    let (loaded, _source, outputs, _admission) = match run_project_file_admitted(
        project_path,
        revision,
        strict_fingerprint,
        &token,
        &budgets,
    ) {
        Ok(run) => run,
        Err(WorkflowError::PartialGraph(outputs)) => {
            if let Some(node) = node_vtu {
                return Err(filters::partial_vtu_error(&outputs, node));
            }
            println!(
                "{}",
                serde_json::json!({
                    "project": project_path,
                    "revision": revision,
                    "status": "partial",
                    "filters": filters::graph_json(&outputs),
                })
            );
            return Err(CliError::from_workflow(WorkflowError::PartialGraph(
                outputs,
            )));
        }
        Err(error) => return Err(CliError::from_workflow(error)),
    };

    if let Some(node) = node_vtu {
        return filters::print_node_vtu(&outputs, node);
    }
    println!(
        "{}",
        format_workflow_json(
            project_path,
            &loaded.project,
            loaded.source_fingerprint_matches,
            &outputs
        )
    );
    Ok(())
}

fn export_project(args: &[String]) -> Result<(), CliError> {
    let project_path = &args[0];
    let mut revision = 1_u64;
    let mut strict_fingerprint = true;
    let mut overwrite = OverwritePolicy::FailIfExists;
    let mut cancel_before_commit = false;
    let mut history_csv: Option<PathBuf> = None;
    let mut slice_csv: Option<PathBuf> = None;
    let mut slice_node = None;
    let mut figure_svg: Option<PathBuf> = None;
    let mut figure_png: Option<PathBuf> = None;
    let mut width = 800_u32;
    let mut height = 480_u32;
    let mut dpi = 150_u32;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--revision" => {
                revision = parse_u64_arg(take_value(args, &mut i, "--revision")?, "--revision")?;
            }
            "--history-csv" => {
                history_csv = Some(PathBuf::from(take_value(args, &mut i, "--history-csv")?));
            }
            "--slice-csv" => {
                slice_csv = Some(PathBuf::from(take_value(args, &mut i, "--slice-csv")?));
            }
            "--slice-node" => {
                slice_node = Some(isogaze_core::graph::NodeId(parse_u64_arg(
                    take_value(args, &mut i, "--slice-node")?,
                    "--slice-node",
                )?));
            }
            "--figure-svg" => {
                figure_svg = Some(PathBuf::from(take_value(args, &mut i, "--figure-svg")?));
            }
            "--figure-png" => {
                figure_png = Some(PathBuf::from(take_value(args, &mut i, "--figure-png")?));
            }
            "--width" => {
                width = parse_u32_arg(take_value(args, &mut i, "--width")?, "--width")?;
            }
            "--height" => {
                height = parse_u32_arg(take_value(args, &mut i, "--height")?, "--height")?;
            }
            "--dpi" => {
                dpi = parse_u32_arg(take_value(args, &mut i, "--dpi")?, "--dpi")?;
            }
            "--overwrite" => overwrite = OverwritePolicy::Overwrite,
            "--allow-changed-source" => strict_fingerprint = false,
            "--cancel-before-commit" => cancel_before_commit = true,
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    if slice_node.is_some() && slice_csv.is_none() {
        return Err(CliError::invalid("--slice-node requires --slice-csv"));
    }
    if history_csv.is_none() && slice_csv.is_none() && figure_svg.is_none() && figure_png.is_none()
    {
        return Err(CliError::invalid(
            "export requires at least one of --history-csv, --slice-csv, --figure-svg, or --figure-png",
        ));
    }

    let run_token = CancellationToken::default();
    let budgets = product_budgets()?;
    let (loaded, _source, outputs, _admission) = run_project_file_admitted(
        project_path,
        revision,
        strict_fingerprint,
        &run_token,
        &budgets,
    )
    .map_err(CliError::from_workflow)?;

    let export_token = CancellationToken::default();
    if cancel_before_commit {
        export_token.cancel();
    }

    let mut spec = FigureSpec::default_history(&outputs.history.field_name);
    spec.width = width;
    spec.height = height;
    spec.dpi = dpi;

    if slice_csv.is_some() {
        slice_for_export(&outputs, slice_node).map_err(CliError::from_export)?;
    }
    let mut artifacts: Vec<ExportArtifact> = Vec::new();
    if let Some(dest) = history_csv {
        artifacts.push(
            export_history_csv(
                &outputs,
                &loaded.project,
                &loaded.observed_source_sha256,
                dest,
                overwrite,
                &export_token,
            )
            .map_err(CliError::from_export)?,
        );
    }
    if let Some(dest) = slice_csv {
        artifacts.push(
            export_slice_csv_for_node(
                &outputs,
                &loaded.project,
                &loaded.observed_source_sha256,
                slice_node,
                dest,
                overwrite,
                &export_token,
            )
            .map_err(CliError::from_export)?,
        );
    }
    if let Some(dest) = figure_svg {
        artifacts.push(
            export_history_svg(
                &outputs,
                &loaded.project,
                &loaded.observed_source_sha256,
                &spec,
                dest,
                overwrite,
                &export_token,
            )
            .map_err(CliError::from_export)?,
        );
    }
    if let Some(dest) = figure_png {
        artifacts.push(
            export_history_png(
                &outputs,
                &loaded.project,
                &loaded.observed_source_sha256,
                &spec,
                dest,
                overwrite,
                &export_token,
            )
            .map_err(CliError::from_export)?,
        );
    }

    let artifacts_json = artifacts
        .iter()
        .map(format_artifact_json)
        .collect::<Vec<_>>()
        .join(",");
    println!(
        r#"{{"status":"exported","project":"{}","revision":{},"graph_signature":{},"quality":"{}","artifacts":[{artifacts_json}]}}"#,
        json_escape(project_path),
        outputs.revision,
        outputs.graph_signature,
        outputs.quality.as_str(),
    );
    Ok(())
}

fn benchmark(args: &[String]) -> Result<(), CliError> {
    let path = &args[0];
    let mut trials = 10_usize;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--trials" => {
                trials = parse_usize_arg(take_value(args, &mut i, "--trials")?, "--trials")?;
                if trials == 0 {
                    return Err(CliError::invalid("--trials must be greater than zero"));
                }
            }
            other => return Err(CliError::invalid(format!("unknown flag '{other}'"))),
        }
        i += 1;
    }

    // B02 preview subset: metadata-only catalog scan without decoding numeric payloads.
    let mut catalog_us = Vec::with_capacity(trials);
    let mut catalog_fields_count = 0_usize;
    let mut catalog_frames_count = 0_usize;
    for _ in 0..trials {
        let start = Instant::now();
        let cat = catalog_vtu_series(path).map_err(CliError::from_series)?;
        catalog_us.push(start.elapsed().as_micros() as u64);
        catalog_fields_count = cat.reference_frame.fields.len();
        catalog_frames_count = cat.frames.len();
    }
    catalog_us.sort_unstable();
    let b02_median_ms = catalog_us[trials / 2] as f64 / 1000.0;
    let b02_p95_ms = catalog_us[((trials * 95).div_ceil(100)).saturating_sub(1)] as f64 / 1000.0;

    // Open full source for B09 and B12 checks.
    let budgets = product_budgets()?;
    let (source, _admission) =
        open_source_admitted(path, &budgets).map_err(CliError::from_workflow)?;
    let dummy_project_path = std::path::Path::new(path)
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("benchmark.isogaze.json");
    let project = default_project_for_source(&source, &dummy_project_path)
        .map_err(CliError::from_workflow)?;

    // B09 preview subset: publication + cancellation latency & prior snapshot preservation.
    let sink: PublicationSink<WorkflowOutputs> = PublicationSink::new();
    let committed = execute_and_publish_workflow(&sink, &project, &source, 1)
        .map_err(CliError::from_workflow)?;
    let mut cancel_us = Vec::with_capacity(trials);
    let mut prior_preserved = true;
    for trial in 0..trials {
        let rev = (trial as u64) + 2;
        let token = CancellationToken::default();
        token.cancel();
        let start = Instant::now();
        let res = execute_workflow(&project, &source, rev, &token);
        cancel_us.push(start.elapsed().as_micros() as u64);
        if !matches!(res, Err(WorkflowError::Cancelled)) {
            prior_preserved = false;
        }
        let snap = sink.snapshot().ok().flatten();
        if snap.as_ref().map(|s| s.revision) != Some(committed.revision) {
            prior_preserved = false;
        }
    }
    cancel_us.sort_unstable();
    let b09_p95_ms = cancel_us[((trials * 95).div_ceil(100)).saturating_sub(1)] as f64 / 1000.0;

    // B12 preview subset: exact outputs from the executed workflow.
    let out = &committed.output;
    let (Some(surface), Some(slice), Some(contour), Some(threshold)) =
        (&out.surface, &out.slice, &out.contour, &out.threshold)
    else {
        return Err(CliError::from_workflow(WorkflowError::UnexpectedOutputs));
    };
    println!(
        r#"{{"status":"passed","source":"{}","trials":{},"b02_catalog_subset":{{"frames":{},"fields":{},"median_ms":{:.4},"p95_ms":{:.4},"gate_p95_le_100ms":{}}},"b09_cancel_subset":{{"p95_ms":{:.4},"gate_p95_le_100ms":{},"prior_output_preserved":{}}},"b12_exact_subset":{{"surface_faces":{},"surface_area":{},"slice_polygons":{},"slice_area":{},"slice_area_mean":{},"contour_area":{},"threshold_selected":{},"history_samples":{},"history_sample_mean":{},"history_time_weighted_mean":{}}}}}"#,
        json_escape(path),
        trials,
        catalog_frames_count,
        catalog_fields_count,
        b02_median_ms,
        b02_p95_ms,
        b02_p95_ms <= 100.0,
        b09_p95_ms,
        b09_p95_ms <= 100.0,
        prior_preserved,
        surface.faces.len(),
        fmt_json_f64(surface.total_area),
        slice.polygons.len(),
        fmt_json_f64(slice.area),
        json_optional_f64_short(slice.area_weighted_mean()),
        fmt_json_f64(contour.area),
        threshold.selected_cell_indices.len(),
        out.history.samples.len(),
        json_optional_f64_short(out.history.sample_mean()),
        json_optional_f64_short(out.history.time_weighted_mean()),
    );
    Ok(())
}

fn null_json() -> String {
    "null".into()
}

fn surface_json(surface: &SurfaceResult) -> String {
    format!(
        r#"{{"boundary_faces":{},"area":{}}}"#,
        surface.faces.len(),
        fmt_json_f64(surface.total_area)
    )
}

fn slice_json(slice: &SliceResult) -> String {
    let range = match slice.value_range() {
        Some((lo, hi)) => format!("[{},{}]", fmt_json_f64(lo), fmt_json_f64(hi)),
        None => null_json(),
    };
    format!(
        r#"{{"field":"{}","polygon_count":{},"point_count":{},"area":{},"value_range":{range},"area_weighted_mean":{}{}}}"#,
        json_escape(&slice.field_name),
        slice.polygons.len(),
        slice.points.len(),
        fmt_json_f64(slice.area),
        json_optional_f64_short(slice.area_weighted_mean()),
        approximation_json(slice.approximation)
    )
}

fn contour_json(contour: &ContourResult) -> String {
    let centroid = match contour.centroid() {
        Some(point) => format!("[{}]", point.map(fmt_json_f64).join(",")),
        None => null_json(),
    };
    format!(
        r#"{{"field":"{}","isovalue":{},"polygon_count":{},"area":{},"centroid":{centroid}{}}}"#,
        json_escape(&contour.field_name),
        fmt_json_f64(contour.isovalue),
        contour.polygons.len(),
        fmt_json_f64(contour.area),
        approximation_json(contour.approximation)
    )
}

fn approximation_json(approximation: Option<Approximation>) -> String {
    approximation.map_or_else(String::new, |limit| {
        format!(
            r#","approximation":{{"parts_per_edge":{},"largest_place_error":{},"largest_value_error":{}}}"#,
            limit.parts_per_edge,
            fmt_json_f64(limit.largest_place_error),
            json_optional_f64_short(limit.largest_value_error)
        )
    })
}

fn threshold_json(threshold: &CellThreshold) -> String {
    let selected = threshold
        .selected_cell_indices
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"field":"{}","selected_count":{},"selected_cell_indices":[{selected}],"skipped_non_finite":{}}}"#,
        json_escape(&threshold.field_name),
        threshold.selected_cell_indices.len(),
        threshold.skipped_non_finite
    )
}

fn probe_json(probe: &ProbeResult) -> String {
    let fields = probe
        .fields
        .iter()
        .map(|field| {
            let values: Vec<_> = field.values.iter().map(|v| fmt_json_f64(*v)).collect();
            format!(
                r#"{{"name":"{}","association":"{}","dtype":"{:?}","components":{},"interpolated":{},"values":[{}]}}"#,
                json_escape(&field.name),
                assoc_str(field.source_association),
                field.source_dtype,
                field.components,
                field.interpolated_from_points,
                values.join(","),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"cell_index":{},"point":[{}],"fields":[{fields}]}}"#,
        probe.cell_index,
        probe.point.map(fmt_json_f64).join(",")
    )
}

fn format_workflow_json(
    project_path: &str,
    project: &PreviewProject,
    fingerprint_matches: bool,
    outputs: &WorkflowOutputs,
) -> String {
    let history_samples = outputs
        .history
        .samples
        .iter()
        .map(|s| {
            format!(
                r#"{{"time":{},"source_generation":{},"value":{}}}"#,
                fmt_json_f64(s.time),
                s.source_generation,
                fmt_json_f64(s.value),
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let display_range = match outputs.display_field_range {
        Some(r) => format!(
            r#"{{"min":{},"max":{},"finite_count":{},"non_finite_count":{}}}"#,
            json_optional_f64_short(r.min),
            json_optional_f64_short(r.max),
            r.finite_count,
            r.non_finite_count,
        ),
        None => "null".to_string(),
    };
    let bounds_json = match outputs.bounds {
        Some(b) => format!(
            "[[{},{}],[{},{}],[{},{}]]",
            fmt_json_f64(b[0][0]),
            fmt_json_f64(b[0][1]),
            fmt_json_f64(b[1][0]),
            fmt_json_f64(b[1][1]),
            fmt_json_f64(b[2][0]),
            fmt_json_f64(b[2][1]),
        ),
        None => "null".to_string(),
    };
    let mut out = String::new();
    let _ = write!(
        out,
        r#"{{"status":"passed","project":"{}","name":"{}","source_path":"{}","source_fingerprint_matches":{},"revision":{},"graph_signature":{},"frame_index":{},"physical_time":{},"source_generation":{},"quality":"{}","bounds":{bounds_json},"display":{{"field":"{}","association":"{}","range":{display_range}}},"outputs":{{"surface":{},"slice":{},"contour":{},"threshold":{},"probe":{},"history":{{"field":"{}","sample_mean":{},"time_weighted_mean":{},"trapezoidal_integral":{},"samples":[{history_samples}]}},"filters":{}}}}}"#,
        json_escape(project_path),
        json_escape(&project.name),
        json_escape(&project.source_path),
        fingerprint_matches,
        outputs.revision,
        outputs.graph_signature,
        outputs.frame_index,
        json_optional_f64_short(outputs.physical_time),
        outputs.source_generation,
        outputs.quality.as_str(),
        json_escape(&outputs.display_field),
        assoc_str(outputs.display_association),
        outputs
            .surface
            .as_deref()
            .map_or_else(null_json, surface_json),
        outputs.slice.as_deref().map_or_else(null_json, slice_json),
        outputs
            .contour
            .as_deref()
            .map_or_else(null_json, contour_json),
        outputs
            .threshold
            .as_deref()
            .map_or_else(null_json, threshold_json),
        outputs.probe.as_ref().map_or_else(null_json, probe_json),
        json_escape(&outputs.history.field_name),
        json_optional_f64_short(outputs.history.sample_mean()),
        json_optional_f64_short(outputs.history.time_weighted_mean()),
        json_optional_f64_short(outputs.history.trapezoidal_time_integral()),
        filters::filters_json(outputs),
    );
    out
}

fn format_artifact_json(artifact: &ExportArtifact) -> String {
    let resolution = match artifact.provenance.resolution {
        Some([w, h]) => format!("[{w},{h}]"),
        None => "null".to_string(),
    };
    let dpi = artifact
        .provenance
        .dpi
        .map_or_else(|| "null".to_string(), |d| d.to_string());
    format!(
        r#"{{"path":"{}","format":"{}","bytes":{},"sha256":"{}","provenance":{{"software_version":"{}","schema_version":{},"source_path":"{}","source_sha256":"{}","revision":{},"graph_signature":{},"field":"{}","association":"{}","dtype":"{}","precision":"{}","backend":"{}","requested_quality":"{}","effective_quality":"{}","resolution":{resolution},"dpi":{dpi},"sample_count":{}}}}}"#,
        json_escape(&artifact.path.display().to_string()),
        artifact.format.as_str(),
        artifact.bytes,
        artifact.sha256,
        json_escape(&artifact.provenance.software_version),
        artifact.provenance.schema_version,
        json_escape(&artifact.provenance.source_path),
        artifact.provenance.source_sha256,
        artifact.provenance.revision,
        artifact.provenance.graph_signature,
        json_escape(&artifact.provenance.field),
        artifact.provenance.association,
        json_escape(&artifact.provenance.dtype),
        artifact.provenance.precision,
        artifact.provenance.backend,
        artifact.provenance.requested_quality,
        artifact.provenance.effective_quality,
        artifact.provenance.sample_count,
    )
}

fn assoc_str(association: Association) -> &'static str {
    match association {
        Association::Point => "point",
        Association::Cell => "cell",
    }
}

fn take_value<'a>(args: &'a [String], index: &mut usize, flag: &str) -> Result<&'a str, CliError> {
    *index += 1;
    args.get(*index)
        .map(String::as_str)
        .ok_or_else(|| CliError::invalid(format!("missing value for {flag}")))
}

fn parse_f64_arg(raw: &str, flag: &str) -> Result<f64, CliError> {
    raw.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| CliError::invalid(format!("invalid finite number '{raw}' for {flag}")))
}

fn parse_u32_arg(raw: &str, flag: &str) -> Result<u32, CliError> {
    raw.parse::<u32>()
        .map_err(|_| CliError::invalid(format!("invalid u32 '{raw}' for {flag}")))
}

fn parse_u64_arg(raw: &str, flag: &str) -> Result<u64, CliError> {
    raw.parse::<u64>()
        .map_err(|_| CliError::invalid(format!("invalid u64 '{raw}' for {flag}")))
}

fn parse_usize_arg(raw: &str, flag: &str) -> Result<usize, CliError> {
    raw.parse::<usize>()
        .map_err(|_| CliError::invalid(format!("invalid integer '{raw}' for {flag}")))
}

fn parse_vec3_arg(raw: &str, flag: &str) -> Result<[f64; 3], CliError> {
    let parts: Vec<&str> = raw.split(',').collect();
    if parts.len() != 3 {
        return Err(CliError::invalid(format!(
            "expected 'x,y,z' triple for {flag}, got '{raw}'"
        )));
    }
    Ok([
        parse_f64_arg(parts[0].trim(), flag)?,
        parse_f64_arg(parts[1].trim(), flag)?,
        parse_f64_arg(parts[2].trim(), flag)?,
    ])
}

fn fmt_json_f64(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value}")
    }
}

fn json_optional_f64_short(value: Option<f64>) -> String {
    value.map_or_else(|| "null".into(), fmt_json_f64)
}

fn json_optional_f64(value: Option<f64>) -> String {
    value.map_or_else(|| "null".into(), |number| format!("{number:.17}"))
}

fn json_optional_pair(value: Option<(f64, f64)>) -> String {
    value.map_or_else(
        || "null".into(),
        |(minimum, maximum)| format!("[{minimum:.17},{maximum:.17}]"),
    )
}

fn json_optional_point(value: Option<[f64; 3]>) -> String {
    value.map_or_else(
        || "null".into(),
        |[x, y, z]| format!("[{x:.17},{y:.17},{z:.17}]"),
    )
}

fn print_report(path: &str, data: &Dataset) {
    let bounds = data.bounds();
    let mut report = String::new();
    report.push_str(&format!(
        "{{\"status\":\"passed\",\"file\":\"{}\"",
        json_escape(path)
    ));
    report.push_str(&format!(
        ",\"schema_version\":{},\"source_generation\":{},\"point_count\":{},\"cell_count\":{}",
        data.schema_version,
        data.source_generation,
        data.points.len(),
        data.cells.types.len()
    ));
    if let Some(bounds) = bounds {
        report.push_str(&format!(
            ",\"bounds\":[[{:.17},{:.17}],[{:.17},{:.17}],[{:.17},{:.17}]]",
            bounds[0][0], bounds[0][1], bounds[1][0], bounds[1][1], bounds[2][0], bounds[2][1]
        ));
    } else {
        report.push_str(",\"bounds\":null");
    }
    report.push_str(",\"fields\":[");
    for (index, field) in data.fields.iter().enumerate() {
        if index > 0 {
            report.push(',');
        }
        let association = assoc_str(field.association);
        let tuples = field.tuple_count();
        report.push_str(&format!(
            "{{\"name\":\"{}\",\"association\":\"{}\",\"dtype\":\"{:?}\",\"components\":{},\"tuples\":{}}}",
            json_escape(&field.name),
            association,
            field.values.dtype(),
            field.components,
            tuples
        ));
    }
    report.push_str("]}");
    println!("{report}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_report_strings_for_json() {
        assert_eq!(json_escape("a\"b\\c\n"), "a\\\"b\\\\c\\n");
    }

    #[test]
    fn parses_vec3_flag_arguments() {
        assert_eq!(
            parse_vec3_arg("2.0, 0.5, 0.5", "--probe").unwrap(),
            [2.0, 0.5, 0.5]
        );
        assert!(parse_vec3_arg("1,2", "--probe").is_err());
        assert!(parse_vec3_arg("1,NaN,3", "--probe").is_err());
    }
}
