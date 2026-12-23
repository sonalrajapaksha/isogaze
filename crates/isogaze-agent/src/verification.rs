use std::{fs::File, io::Read, path::Path};

use isogaze_core::{
    admission::ProductBudgets, graph::CancellationToken, project_lock::ProjectLockError,
    resources::Resources,
};
use isogaze_verify::{ReportError, VerificationReport, VerificationRequest};
use serde_json::Value;

use crate::{ErrorCode, ToolError, scope::ScopedProject, service::MAX_RESPONSE_BYTES};

const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) struct Verified {
    pub report: Value,
    pub not_stored: Option<String>,
}

pub(crate) fn run(
    project: &ScopedProject,
    path: &Path,
    budget: &ProductBudgets,
    token: &CancellationToken,
) -> Result<Verified, ToolError> {
    project.verification_project()?;
    let file = File::open(path).map_err(ToolError::io)?;
    let length = file.metadata().map_err(ToolError::io)?.len();
    if length > MAX_INPUT_BYTES {
        return Err(ToolError::new(
            ErrorCode::BudgetRefused,
            "Verification input exceeds the byte limit",
        ));
    }
    let _input_lease = budget
        .reserve(
            Resources {
                memory: length.saturating_mul(8),
                ..Resources::default()
            },
            "verification input",
        )
        .map_err(ToolError::admission)?;
    let mut bytes = Vec::new();
    file.take(length + 1)
        .read_to_end(&mut bytes)
        .map_err(ToolError::io)?;
    if bytes.len() as u64 != length {
        return Err(ToolError::new(
            ErrorCode::SourceChanged,
            "Verification input changed while reading",
        ));
    }
    let request: VerificationRequest = serde_json::from_slice(&bytes)
        .map_err(|error| ToolError::new(ErrorCode::InvalidInput, error.to_string()))?;
    let report = request.run().map_err(report_error)?;
    let data = serde_json::to_value(&report)
        .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))?;
    let report_bytes = data.to_string().len();
    if report_bytes > MAX_RESPONSE_BYTES {
        return Err(ToolError::new(
            ErrorCode::BudgetRefused,
            "Verification report exceeds the response byte limit",
        ));
    }
    let manifest_size = std::fs::metadata(project.path())
        .map_err(ToolError::io)?
        .len();
    let _write_lease = budget
        .reserve(
            Resources {
                disk: manifest_size.saturating_add((report_bytes as u64).saturating_mul(4)),
                ..Resources::default()
            },
            "verification report",
        )
        .map_err(ToolError::admission)?;
    if token.is_cancelled() {
        return Err(ToolError::new(
            ErrorCode::Cancelled,
            "Verification cancelled before storing the report",
        ));
    }
    let not_stored = match project.wait_for_lock(token) {
        Ok(lock) => {
            project.store_verification_report(&lock, &report)?;
            None
        }
        Err(error @ ProjectLockError::Locked { .. }) => Some(format!(
            "This report was not stored in the project, and verify_report does not return it: {error}"
        )),
        Err(error) => return Err(ToolError::new(ErrorCode::ToolFailed, error.to_string())),
    };
    Ok(Verified {
        report: data,
        not_stored,
    })
}

pub(crate) fn read(project: &ScopedProject) -> Result<Value, ToolError> {
    let report = match project.read_solver_report() {
        Ok(report) => report,
        Err(ReportError::MissingReport) => {
            let loaded = project.verification_project()?;
            VerificationReport::read_project(&loaded).map_err(report_error)?
        }
        Err(error) => return Err(report_error(error)),
    };
    serde_json::to_value(report)
        .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))
}

pub(crate) fn report_error(error: ReportError) -> ToolError {
    match error {
        ReportError::SourceMismatch => ToolError::new(ErrorCode::SourceChanged, error.to_string()),
        ReportError::Project(error) => ToolError::project(error),
        _ => ToolError::new(ErrorCode::InvalidInput, error.to_string()),
    }
}
