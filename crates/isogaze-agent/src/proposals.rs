use crate::{
    ErrorCode, ProposalStatusArgs, ProposalStatusResult, ProposalSubmitArgs, ProposalView,
    ToolError, operations::SAMPLE_LIMIT, service::MAX_RESPONSE_BYTES,
};
use isogaze_core::{
    admission::ProductBudgets,
    resources::{Lease, Resources},
};
use isogaze_pipeline::{Proposal, ProposalDraft, ProposalState, ProposalStore, Submitter};
use serde::Serialize;
use serde_json::Value;

const COPIES_PER_INPUT: u64 = 8;
const LISTED_BYTES: usize = MAX_RESPONSE_BYTES / 2;

pub(crate) fn submit(
    store: &ProposalStore,
    args: ProposalSubmitArgs,
    client: &str,
    request_id: u64,
    budget: &ProductBudgets,
) -> Result<Value, ToolError> {
    let mut bytes = 0;
    for input in store.input_paths().map_err(ToolError::proposal)? {
        bytes += std::fs::metadata(input).map_err(ToolError::io)?.len();
    }
    let stored = store.stored_bytes().map_err(ToolError::proposal)?;
    let _lease = reserve(budget, bytes + stored, bytes, "proposal validation")?;
    let draft = ProposalDraft {
        changes: args.changes,
        rationale: args.rationale,
    };
    let proposal = store
        .submit(draft, Submitter::new(client, request_id))
        .map_err(ToolError::proposal)?;
    value(&proposal)
}

pub(crate) fn status(
    store: &ProposalStore,
    args: ProposalStatusArgs,
    budget: &ProductBudgets,
) -> Result<Value, ToolError> {
    let _lease = reserve(
        budget,
        store.stored_bytes().map_err(ToolError::proposal)?,
        0,
        "proposal records",
    )?;
    let view = |proposal: Proposal| ProposalView {
        changed_since_submission: (proposal.status == ProposalState::Pending)
            .then(|| store.staleness(&proposal)),
        proposal,
    };
    if let Some(id) = args.proposal_id {
        let proposal = store.read(&id).map_err(ToolError::proposal)?;
        return value(&ProposalStatusResult {
            proposals: vec![view(proposal)],
            older_proposals_omitted: 0,
            unreadable_records: 0,
            design_parameters: Vec::new(),
            design_parameters_omitted: 0,
        });
    }
    let listed = store.list().map_err(ToolError::proposal)?;
    let total = listed.proposals.len();
    let mut proposals = Vec::new();
    let mut bytes = 0;
    for proposal in listed.proposals.into_iter().rev().take(SAMPLE_LIMIT) {
        let proposal = view(proposal);
        bytes += value(&proposal)?.to_string().len();
        if bytes > LISTED_BYTES {
            break;
        }
        proposals.push(proposal);
    }
    let mut design_parameters = store.parameters().map_err(ToolError::proposal)?;
    let design_parameters_omitted = design_parameters.len().saturating_sub(SAMPLE_LIMIT);
    design_parameters.truncate(SAMPLE_LIMIT);
    value(&ProposalStatusResult {
        older_proposals_omitted: total - proposals.len(),
        proposals,
        unreadable_records: listed.unreadable.len(),
        design_parameters,
        design_parameters_omitted,
    })
}

fn reserve(
    budget: &ProductBudgets,
    read: u64,
    disk: u64,
    purpose: &'static str,
) -> Result<Lease, ToolError> {
    budget
        .reserve(
            Resources {
                memory: read.saturating_mul(COPIES_PER_INPUT),
                disk,
                shared: 0,
            },
            purpose,
        )
        .map_err(ToolError::admission)
}

pub(crate) fn value(result: &impl Serialize) -> Result<Value, ToolError> {
    serde_json::to_value(result)
        .map_err(|error| ToolError::new(ErrorCode::ToolFailed, error.to_string()))
}
