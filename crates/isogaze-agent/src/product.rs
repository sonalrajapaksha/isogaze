use crate::{
    CapabilityListResult, ClaimStateResult, ErrorCode, ProductProposeArgs, ProductResult,
    ToolError, proposals::value,
};
use isogaze_pipeline::{ProductStore, registry};
use serde_json::Value;

pub(crate) fn capabilities() -> Result<Value, ToolError> {
    value(&CapabilityListResult {
        capabilities: registry(),
    })
}

pub(crate) fn read(store: &ProductStore) -> Result<Value, ToolError> {
    let model = store.read().map_err(ToolError::product)?;
    let claims = store
        .claim_states()
        .map_err(ToolError::product)?
        .into_iter()
        .map(|(claim, status)| ClaimStateResult { claim, status })
        .collect();
    value(&ProductResult {
        entries: model.entries,
        claims,
    })
}

pub(crate) fn propose(
    store: &ProductStore,
    args: ProductProposeArgs,
    client: &str,
) -> Result<Value, ToolError> {
    let update = store
        .propose(args.draft, &format!("agent {client}"))
        .map_err(ToolError::product)?;
    value(&update.entry)
}

impl ToolError {
    pub(crate) fn product(error: isogaze_pipeline::ProductError) -> Self {
        use isogaze_pipeline::ProductError;
        let code = match error {
            ProductError::Project(error) => return Self::project(error),
            ProductError::Full => ErrorCode::BudgetRefused,
            ProductError::ReviewedAnother(_) | ProductError::ProjectChanged => {
                ErrorCode::SourceChanged
            }
            ProductError::Invalid(_)
            | ProductError::Unknown(_)
            | ProductError::AlreadyConfirmed(_)
            | ProductError::Withdrawn(_)
            | ProductError::ClaimRefused(_) => ErrorCode::InvalidInput,
            ProductError::Damaged(_)
            | ProductError::Copy(_)
            | ProductError::Audit(_)
            | ProductError::Record(_)
            | ProductError::RecordKept(_)
            | ProductError::Journal(_)
            | ProductError::Locked(_) => ErrorCode::ToolFailed,
        };
        Self::new(code, error.to_string())
    }
}
