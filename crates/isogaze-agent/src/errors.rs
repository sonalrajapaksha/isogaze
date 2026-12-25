use isogaze_core::{
    adapter::AdapterError,
    admission::AdmissionError,
    execution::{ExecutionError, first_failure},
    export::ExportError,
    operators::OperatorError,
    project::ProjectError,
    resources::ResourceError,
    vtk_multiblock::MultiblockError,
    vtk_series::SeriesError,
    vtk_stream::FieldStreamError,
    vtk_xml::VtkXmlError,
    workflow::WorkflowError,
};

use crate::{ErrorCode, ToolError};

const MAX_TOOL_MESSAGE_CHARACTERS: usize = 4096;

impl std::fmt::Display for ToolError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for ToolError {}

impl ToolError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let next_action = match code {
            ErrorCode::InvalidInput => "Check the input and tool schema",
            ErrorCode::PermissionDenied => "Ask the project owner for the missing scope entry",
            ErrorCode::Unsupported => "Choose a supported tool or source format",
            ErrorCode::BudgetRefused => {
                "Reduce the request or ask the owner to increase the budget"
            }
            ErrorCode::Cancelled => "Start a new request if the result is still needed",
            ErrorCode::SourceChanged => "Reopen the source and retry with the current revision",
            ErrorCode::ToolFailed => "Check the project journal and source availability",
        };
        Self {
            code,
            message: message.into(),
            next_action: next_action.into(),
        }
    }

    pub(crate) fn io(error: std::io::Error) -> Self {
        Self::new(ErrorCode::ToolFailed, error.to_string())
    }

    pub(crate) fn solve(error: isogaze_pipeline::SolveError) -> Self {
        use isogaze_pipeline::{CaseError, SolveError};
        Self::new(
            match error {
                SolveError::Unavailable(_)
                | SolveError::Unsupported(_)
                | SolveError::Case(CaseError::UnsupportedVersion { .. }) => ErrorCode::Unsupported,
                SolveError::InvalidCase(_)
                | SolveError::InvalidMesh(_)
                | SolveError::Geometry(_)
                | SolveError::Draft(_)
                | SolveError::MeshQuality { .. }
                | SolveError::Regions(_)
                | SolveError::Fluid(_)
                | SolveError::Case(_) => ErrorCode::InvalidInput,
                SolveError::Cancelled => ErrorCode::Cancelled,
                SolveError::Budget(_) | SolveError::WallTimeExceeded { .. } => {
                    ErrorCode::BudgetRefused
                }
                SolveError::Interrupted { ref cause, .. }
                    if matches!(**cause, SolveError::Cancelled) =>
                {
                    ErrorCode::Cancelled
                }
                SolveError::Interrupted { .. } => ErrorCode::BudgetRefused,
                SolveError::Stopped(_) | SolveError::Failed(_) | SolveError::Io(_) => {
                    ErrorCode::ToolFailed
                }
            },
            error
                .to_string()
                .chars()
                .take(MAX_TOOL_MESSAGE_CHARACTERS)
                .collect::<String>(),
        )
    }

    pub(crate) fn proposal(error: isogaze_pipeline::ProposalError) -> Self {
        use isogaze_pipeline::ProposalError;
        let code = match error {
            ProposalError::Design(error) => return Self::solve(error),
            ProposalError::Project(error) => return Self::project(error),
            ProposalError::Io(error) => return Self::io(error),
            ProposalError::NoPipeline
            | ProposalError::Invalid(_)
            | ProposalError::UnknownParameter { .. }
            | ProposalError::Unknown(_)
            | ProposalError::AlreadyDecided { .. } => ErrorCode::InvalidInput,
            ProposalError::OldValueMismatch { .. }
            | ProposalError::Stale { .. }
            | ProposalError::ReviewedAnother(_) => ErrorCode::SourceChanged,
            ProposalError::TooManyPending(_) => ErrorCode::BudgetRefused,
            ProposalError::ApprovalInProgress(_)
            | ProposalError::Interrupted { .. }
            | ProposalError::Conflict { .. }
            | ProposalError::Abandoned { .. }
            | ProposalError::Damaged { .. }
            | ProposalError::Journal(_)
            | ProposalError::DecisionNotJournaled { .. }
            | ProposalError::Locked(_)
            | ProposalError::ProjectJournal(_) => ErrorCode::ToolFailed,
        };
        Self::new(
            code,
            error
                .to_string()
                .chars()
                .take(MAX_TOOL_MESSAGE_CHARACTERS)
                .collect::<String>(),
        )
    }

    pub(crate) fn resource(error: ResourceError) -> Self {
        Self::new(
            match error {
                ResourceError::TooLarge | ResourceError::Busy => ErrorCode::BudgetRefused,
                ResourceError::Cancelled => ErrorCode::Cancelled,
                ResourceError::InvalidExtent => ErrorCode::InvalidInput,
            },
            error.to_string(),
        )
    }

    pub(crate) fn admission(error: AdmissionError) -> Self {
        match error {
            AdmissionError::Vtu(error) => Self::vtu(error),
            AdmissionError::Series(error) => Self::series(error),
            error => Self::new(
                match error {
                    AdmissionError::Refused { .. } => ErrorCode::BudgetRefused,
                    AdmissionError::Cancelled => ErrorCode::Cancelled,
                    _ => ErrorCode::InvalidInput,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn vtu(error: VtkXmlError) -> Self {
        Self::new(
            match error {
                VtkXmlError::Io { .. } => ErrorCode::ToolFailed,
                VtkXmlError::Cancelled => ErrorCode::Cancelled,
                VtkXmlError::UnsupportedDatasetType(_)
                | VtkXmlError::UnsupportedMultiplePieces
                | VtkXmlError::UnsupportedCompression(_)
                | VtkXmlError::UnsupportedFormat { .. }
                | VtkXmlError::UnsupportedAppendedData
                | VtkXmlError::UnsupportedEncoding { .. }
                | VtkXmlError::UnsupportedScalarType(_)
                | VtkXmlError::UnsupportedArrayDtype { .. }
                | VtkXmlError::UnsupportedCellsArray(_)
                | VtkXmlError::UnsupportedFieldData => ErrorCode::Unsupported,
                _ => ErrorCode::InvalidInput,
            },
            error.to_string(),
        )
    }

    pub(crate) fn series(error: SeriesError) -> Self {
        match error {
            SeriesError::FrameRead { source, .. } => Self::vtu(source),
            SeriesError::Operator { source, .. } => Self::operator(source),
            SeriesError::Resource(error) => Self::resource(error),
            SeriesError::AbsolutePathNotAllowed { .. }
            | SeriesError::ParentTraversalNotAllowed { .. } => Self::new(
                ErrorCode::PermissionDenied,
                format!(
                    "Missing agent_scope.readable_roots entry within the manifest directory: {error}"
                ),
            ),
            error => Self::new(
                match error {
                    SeriesError::Cancelled => ErrorCode::Cancelled,
                    SeriesError::StaleSourceGeneration { .. }
                    | SeriesError::SourceChanged { .. } => ErrorCode::SourceChanged,
                    SeriesError::Io { .. } | SeriesError::MissingFrameFile { .. } => {
                        ErrorCode::ToolFailed
                    }
                    SeriesError::UnsupportedCollectionType(_)
                    | SeriesError::UnsupportedCompression(_)
                    | SeriesError::UnsupportedGroup { .. }
                    | SeriesError::UnsupportedPart { .. }
                    | SeriesError::UnsupportedUriScheme { .. }
                    | SeriesError::UnsupportedFrameExtension { .. } => ErrorCode::Unsupported,
                    _ => ErrorCode::InvalidInput,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn multiblock(error: MultiblockError) -> Self {
        match error {
            MultiblockError::Resource(error) => Self::resource(error),
            MultiblockError::Reference(error) | MultiblockError::Generation(error) => {
                Self::series(error)
            }
            MultiblockError::Vtu(error) => Self::vtu(error),
            error => Self::new(
                match error {
                    MultiblockError::Cancelled => ErrorCode::Cancelled,
                    MultiblockError::Io { .. } => ErrorCode::ToolFailed,
                    MultiblockError::Unsupported(_) => ErrorCode::Unsupported,
                    _ => ErrorCode::InvalidInput,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn stream(error: FieldStreamError) -> Self {
        match error {
            FieldStreamError::Admission(error) => Self::admission(error),
            error => Self::new(
                match error {
                    FieldStreamError::Cancelled => ErrorCode::Cancelled,
                    FieldStreamError::Changed => ErrorCode::SourceChanged,
                    FieldStreamError::TileAllocation(_) => ErrorCode::BudgetRefused,
                    FieldStreamError::Io { .. } => ErrorCode::ToolFailed,
                    _ => ErrorCode::InvalidInput,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn adapter(error: AdapterError) -> Self {
        match error {
            AdapterError::Resource(error) => Self::resource(error),
            AdapterError::Generation(error) => Self::series(error),
            AdapterError::Vtu(error) => Self::vtu(error),
            error => Self::new(
                match error {
                    AdapterError::InvalidRequest(_) => ErrorCode::InvalidInput,
                    AdapterError::Unavailable(_) | AdapterError::Unsupported(_) => {
                        ErrorCode::Unsupported
                    }
                    AdapterError::WorkerMemory { .. } | AdapterError::OutputLimit(_) => {
                        ErrorCode::BudgetRefused
                    }
                    _ => ErrorCode::ToolFailed,
                },
                error.to_string(),
            ),
        }
    }

    fn operator(error: OperatorError) -> Self {
        Self::new(operator_code(&error), error.to_string())
    }

    pub(crate) fn execution(error: ExecutionError) -> Self {
        match error {
            ExecutionError::Resource(error) => Self::resource(error),
            ExecutionError::Operator { source, .. } => Self::operator(source),
            error => Self::new(execution_code(&error), error.to_string()),
        }
    }

    pub(crate) fn project(error: ProjectError) -> Self {
        match error {
            ProjectError::Series(error) => Self::series(error),
            error => Self::new(
                match error {
                    ProjectError::SourceFingerprintMismatch { .. } => ErrorCode::SourceChanged,
                    ProjectError::UnsupportedSchemaVersion { .. } => ErrorCode::Unsupported,
                    ProjectError::UnsafeSourcePath { .. } => ErrorCode::PermissionDenied,
                    ProjectError::Io { .. }
                    | ProjectError::ReplacedNotSynced(_)
                    | ProjectError::MissingSourceFile { .. } => ErrorCode::ToolFailed,
                    _ => ErrorCode::InvalidInput,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn workflow(error: WorkflowError) -> Self {
        match error {
            WorkflowError::Admission(error) => Self::admission(error),
            WorkflowError::Vtu(error) => Self::vtu(error),
            WorkflowError::Series(error) => Self::series(error),
            WorkflowError::Project(error) => Self::project(error),
            WorkflowError::Operator(error) => Self::operator(error),
            WorkflowError::Execution(error) => Self::execution(error),
            WorkflowError::PartialGraph(ref outputs) => Self::new(
                first_failure(outputs)
                    .and_then(|(_, failure)| failure.cause.as_deref())
                    .map_or(ErrorCode::InvalidInput, execution_code),
                error.to_string(),
            ),
            error => Self::new(
                match error {
                    WorkflowError::Cancelled => ErrorCode::Cancelled,
                    WorkflowError::SourceChanged { .. } => ErrorCode::SourceChanged,
                    WorkflowError::UnsupportedSourceExtension { .. } => ErrorCode::Unsupported,
                    WorkflowError::UnexpectedOutputs | WorkflowError::Publication(_) => {
                        ErrorCode::ToolFailed
                    }
                    _ => ErrorCode::InvalidInput,
                },
                error.to_string(),
            ),
        }
    }

    pub(crate) fn export(error: ExportError) -> Self {
        Self::new(
            match error {
                ExportError::Cancelled => ErrorCode::Cancelled,
                ExportError::PreviewSubstitutionForbidden => ErrorCode::Unsupported,
                ExportError::InvalidFigureSpec { .. }
                | ExportError::EmptyData { .. }
                | ExportError::AmbiguousSlice { .. }
                | ExportError::SliceUnavailable { .. } => ErrorCode::InvalidInput,
                _ => ErrorCode::ToolFailed,
            },
            error.to_string(),
        )
    }
}

fn operator_code(error: &OperatorError) -> ErrorCode {
    match error {
        OperatorError::UnsupportedCellCount { .. }
        | OperatorError::UnsupportedCellType { .. }
        | OperatorError::UnsupportedHexahedronShape { .. }
        | OperatorError::CellContourField { .. }
        | OperatorError::CurvedCell { .. }
        | OperatorError::UnsupportedNonLinearField { .. } => ErrorCode::Unsupported,
        _ => ErrorCode::InvalidInput,
    }
}

fn execution_code(error: &ExecutionError) -> ErrorCode {
    match error {
        ExecutionError::Cancelled => ErrorCode::Cancelled,
        ExecutionError::SourceGenerationMismatch { .. } | ExecutionError::StaleRevision { .. } => {
            ErrorCode::SourceChanged
        }
        ExecutionError::UnsupportedPortConnection { .. } => ErrorCode::Unsupported,
        ExecutionError::Operator { source, .. } => operator_code(source),
        _ => ErrorCode::InvalidInput,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{
        filters::FilterChain,
        graph::CancellationToken,
        workflow::{default_project_for_source, execute_workflow, open_source},
    };

    #[test]
    fn a_failed_filter_keeps_its_reason_and_its_class() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02/f-cube.vtu");
        let source = open_source(&path).unwrap();
        for (nodes, code, words) in [
            (
                r#"[{"id":7,"input":1,"kind":"contour","field":"absent","value":1}]"#,
                ErrorCode::InvalidInput,
                "absent",
            ),
            (
                r#"[{"id":7,"input":1,"kind":"calculator","association":"cell","name":"each","formula":"1"},
                {"id":8,"input":7,"kind":"contour","field":"each","value":1}]"#,
                ErrorCode::Unsupported,
                "Filter 8 (contour)",
            ),
        ] {
            let mut project =
                default_project_for_source(&source, path.with_file_name("p.json")).unwrap();
            let chain: FilterChain =
                serde_json::from_str(&format!(r#"{{"nodes":{nodes}}}"#)).unwrap();
            chain.store(&mut project).unwrap();
            let error =
                execute_workflow(&project, &source, 1, &CancellationToken::default()).unwrap_err();
            let error = ToolError::workflow(error);
            assert_eq!(error.code, code, "{error}");
            assert!(error.message.contains(words), "{error}");
        }
    }
}
