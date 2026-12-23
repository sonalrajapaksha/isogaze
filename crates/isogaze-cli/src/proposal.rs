use crate::durability::{from_journal, from_lock};
use crate::{
    CliError, EXIT_REFUSED, EXIT_RUNTIME_IO, USAGE,
    pipeline::{at_terminal, confirm},
};
use isogaze_core::project::sha256_bytes;
use isogaze_pipeline::{
    DecidedProposal, KeptVersion, Proposal, ProposalAction, ProposalError, ProposalId,
    ProposalState, ProposalStore,
};
use serde_json::{Value, json};
use std::{fmt::Write, path::Path};

const NEEDS_TERMINAL: &str = "a proposal decision needs an engineer at an interactive terminal";
const NOT_CONFIRMED: &str = "the decision was not confirmed";

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["list", project] => list(&open(project)?),
        ["show", project, id] => {
            let store = open(project)?;
            let proposal = store.read(&parse(id)?).map_err(proposal_error)?;
            println!("{}", view(&store, &proposal));
            Ok(())
        }
        ["approve", project, id, "--engineer", engineer] => approve(project, id, engineer, None),
        [
            "approve",
            project,
            id,
            "--engineer",
            engineer,
            "--reason",
            reason,
        ] => approve(project, id, engineer, Some(reason)),
        [
            "reject",
            project,
            id,
            "--engineer",
            engineer,
            "--reason",
            reason,
        ] => reject(project, id, engineer, reason),
        [
            "resolve",
            project,
            id,
            "--keep",
            keep,
            "--engineer",
            engineer,
            "--reason",
            reason,
        ] => resolve(project, id, keep, engineer, reason),
        _ => Err(CliError::invalid(USAGE)),
    }
}

pub(crate) fn proposal_error(error: ProposalError) -> CliError {
    match error {
        ProposalError::Design(error) => CliError::from_case(error),
        ProposalError::Project(error) => CliError::from_project(error),
        ProposalError::Locked(error) => from_lock(error),
        ProposalError::ProjectJournal(error) => from_journal(error),
        ProposalError::Conflict { .. } => CliError {
            code: EXIT_REFUSED,
            message: error.to_string(),
        },
        ProposalError::Io(_)
        | ProposalError::Journal(_)
        | ProposalError::DecisionNotJournaled { .. }
        | ProposalError::Damaged { .. }
        | ProposalError::Interrupted { .. } => CliError {
            code: EXIT_RUNTIME_IO,
            message: error.to_string(),
        },
        error => CliError::invalid(error.to_string()),
    }
}

fn open(project: &str) -> Result<ProposalStore, CliError> {
    ProposalStore::new(Path::new(project)).map_err(proposal_error)
}

fn parse(id: &str) -> Result<ProposalId, CliError> {
    id.parse().map_err(proposal_error)
}

fn view(store: &ProposalStore, proposal: &Proposal) -> Value {
    let mut view = json!({"proposal": proposal});
    if proposal.status == ProposalState::Pending {
        view["changed_since_submission"] = json!(store.staleness(proposal));
    }
    view
}

fn list(store: &ProposalStore) -> Result<(), CliError> {
    let listed = store.list().map_err(proposal_error)?;
    let proposals: Vec<_> = listed
        .proposals
        .iter()
        .map(|proposal| view(store, proposal))
        .collect();
    let unreadable: Vec<_> = listed.unreadable.iter().map(ToString::to_string).collect();
    println!(
        "{}",
        json!({"proposals": proposals, "unreadable": unreadable})
    );
    Ok(())
}

fn approve(project: &str, id: &str, engineer: &str, reason: Option<&str>) -> Result<(), CliError> {
    let store = open(project)?;
    let proposal = reviewed(&store, ProposalAction::Approve, id, engineer, reason)?;
    print(store.approve(&proposal, engineer, reason))
}

fn reject(project: &str, id: &str, engineer: &str, reason: &str) -> Result<(), CliError> {
    let store = open(project)?;
    let proposal = reviewed(&store, ProposalAction::Reject, id, engineer, Some(reason))?;
    print(store.reject(&proposal, engineer, reason))
}

fn resolve(
    project: &str,
    id: &str,
    keep: &str,
    engineer: &str,
    reason: &str,
) -> Result<(), CliError> {
    let store = open(project)?;
    let id = parse(id)?;
    let (keep, effect) = match keep {
        "current" => (
            KeptVersion::Current,
            "Every input stays as it is now. The proposal is closed as abandoned.",
        ),
        "approved" => (
            KeptVersion::Approved,
            "Every input gets the approved content. The proposal is closed as applied.",
        ),
        _ => return Err(CliError::invalid(USAGE)),
    };
    require_terminal(&store, ProposalAction::Resolve, &id)?;
    let conflict = store.conflict(&id).map_err(proposal_error)?;
    let mut shown = format!("The approval of proposal {id} was interrupted\n");
    for input in &conflict.inputs {
        let _ = writeln!(shown, "  {:?} {}", input.path, input.state);
    }
    let _ = write!(
        shown,
        "{effect}\nBefore that, each version is stored beside its input as .{id}.before, .{id}.approved and .{id}.edited.\nEngineer: {engineer:?}\nReason: {reason:?}\n"
    );
    let content = json!({"conflict":conflict,"keep":keep}).to_string();
    require_confirmed(
        &store,
        ProposalAction::Resolve,
        &id,
        &shown,
        content.as_bytes(),
    )?;
    print(store.resolve(&conflict, keep, engineer, reason))
}

fn require_terminal(
    store: &ProposalStore,
    action: ProposalAction,
    id: &ProposalId,
) -> Result<(), CliError> {
    if at_terminal() {
        return Ok(());
    }
    store
        .record_refusal(action, id, NEEDS_TERMINAL)
        .map_err(proposal_error)?;
    Err(CliError::invalid(NEEDS_TERMINAL))
}

fn require_confirmed(
    store: &ProposalStore,
    action: ProposalAction,
    id: &ProposalId,
    shown: &str,
    content: &[u8],
) -> Result<(), CliError> {
    if confirm(shown, &sha256_bytes(content))? {
        return Ok(());
    }
    store
        .record_refusal(action, id, NOT_CONFIRMED)
        .map_err(proposal_error)?;
    Err(CliError::cancelled(NOT_CONFIRMED))
}

fn reviewed(
    store: &ProposalStore,
    action: ProposalAction,
    id: &str,
    engineer: &str,
    reason: Option<&str>,
) -> Result<Proposal, CliError> {
    let id = parse(id)?;
    require_terminal(store, action, &id)?;
    let proposal = store.read(&id).map_err(proposal_error)?;
    let content =
        serde_json::to_vec(&proposal).map_err(|error| CliError::invalid(error.to_string()))?;
    let verb = match action {
        ProposalAction::Approve => "approve",
        _ => "reject",
    };
    let shown = review(store, &proposal, verb, engineer, reason);
    require_confirmed(store, action, &id, &shown, &content)?;
    Ok(proposal)
}

fn review(
    store: &ProposalStore,
    proposal: &Proposal,
    verb: &str,
    engineer: &str,
    reason: Option<&str>,
) -> String {
    let mut text = format!(
        "Proposal {} is {}\nSubmitted by {:?} at {}\nRationale: {:?}\n",
        proposal.id,
        proposal.status.name(),
        proposal.submitted_by.client,
        proposal.submitted_at,
        proposal.rationale,
    );
    for change in &proposal.changes {
        let _ = writeln!(
            text,
            "  {} {:?}: {} -> {} {}",
            change.document,
            change.label,
            change.old,
            change.new,
            change.unit.as_deref().unwrap_or_default()
        );
    }
    if proposal.status == ProposalState::Pending {
        let changed = store.staleness(proposal);
        if changed.is_stale() {
            let _ = writeln!(text, "Stale: {changed} changed after submission");
        }
    }
    let _ = write!(
        text,
        "Decision: {verb}\nEngineer: {engineer:?}\nReason: {:?}\n",
        reason.unwrap_or_default()
    );
    text
}

fn print(decided: Result<DecidedProposal, ProposalError>) -> Result<(), CliError> {
    let decided = decided.map_err(proposal_error)?;
    println!(
        "{}",
        json!({"proposal": decided.proposal, "warnings": decided.warnings})
    );
    Ok(())
}
