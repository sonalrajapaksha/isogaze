use crate::{
    ErrorCode, PartEditArgs, PartFinishArgs, PartLookArgs, PartReadArgs, PartStartArgs, Show,
    ToolError, View, pictures,
};
use isogaze_core::graph::CancellationToken;
use isogaze_pipeline::{
    Docker, Proposal, SolveLimits, Submitter,
    draft::{Draft, DraftBudget},
};
use serde_json::{Value, json};
use std::path::Path;

const GUIDE: &str = include_str!("modelling_guide.md");
const MOST_VIEWS: usize = 6;

pub fn start(project: &Path, args: PartStartArgs) -> Result<Value, ToolError> {
    let draft = Draft::start(
        project,
        &args.draft,
        &args.request,
        args.setup,
        DraftBudget::default(),
    )
    .map_err(ToolError::solve)?;
    let mut value = state(&draft);
    value["guide"] = json!(GUIDE);
    Ok(value)
}

pub fn edit(
    project: &Path,
    args: &PartEditArgs,
    limits: SolveLimits,
    token: &CancellationToken,
) -> Result<Value, ToolError> {
    let mut draft = Draft::open(project, &args.draft).map_err(ToolError::solve)?;
    let docker = Docker::local().map_err(ToolError::solve)?;
    let outcome = draft
        .edit(&args.change, &docker, limits, token)
        .map_err(ToolError::solve)?;
    Ok(json!({
        "iteration": outcome.index,
        "result": outcome.iteration.result,
        "solve_ms": outcome.iteration.solve_ms,
        "budget_left": budget_left(&draft),
    }))
}

pub fn read(project: &Path, args: &PartReadArgs) -> Result<Value, ToolError> {
    let draft = Draft::open(project, &args.draft).map_err(ToolError::solve)?;
    Ok(state(&draft))
}

pub fn look(
    project: &Path,
    args: &PartLookArgs,
    token: &CancellationToken,
) -> Result<(Value, Vec<u8>), ToolError> {
    let draft = Draft::open(project, &args.draft).map_err(ToolError::solve)?;
    let last = draft.iterations.len().checked_sub(1);
    let index = args
        .iteration
        .or(last)
        .filter(|&index| Some(index) <= last)
        .ok_or_else(|| {
            ToolError::new(ErrorCode::InvalidInput, "The draft has no such iteration")
        })?;
    if args.views.len() > MOST_VIEWS {
        return Err(ToolError::new(
            ErrorCode::InvalidInput,
            format!("One picture shows at most {MOST_VIEWS} views"),
        ));
    }
    let views = match (&args.views[..], args.show) {
        ([], Show::Shape) => &View::FOUR[..],
        ([], Show::Stress) => &[View::Corner, View::LowCorner][..],
        (views, _) => views,
    };
    let picture = pictures::sheet(&draft.files(index), args.show, views, token)?;
    let value = json!({"iteration": index, "show": args.show, "views": views});
    Ok((value, picture))
}

pub fn finish(
    project: &Path,
    args: &PartFinishArgs,
    submitter: Submitter,
) -> Result<Proposal, ToolError> {
    Draft::open(project, &args.draft)
        .and_then(|mut draft| draft.finish(args.iteration, &args.rationale, submitter))
        .map_err(ToolError::solve)
}

fn budget_left(draft: &Draft) -> Value {
    let budget = draft
        .record
        .start
        .as_ref()
        .map_or_else(DraftBudget::default, |start| start.budget);
    json!({
        "iterations": budget.iterations.saturating_sub(draft.iterations.len()),
        "solve_ms": budget.solve_ms.saturating_sub(draft.solve_ms()),
    })
}

fn state(draft: &Draft) -> Value {
    let start = draft.record.start.as_ref();
    let iterations: Vec<_> = draft
        .iterations
        .iter()
        .enumerate()
        .map(|(index, iteration)| {
            let mut line = json!({"iteration": index, "reason": iteration.reason});
            for key in [
                "error",
                "solved",
                "meets_requirements",
                "requirement",
                "margin",
                "mass",
            ] {
                if let Some(value) = iteration.result.get(key) {
                    line[key] = value.clone();
                }
            }
            line
        })
        .collect();
    json!({
        "request": draft.record.request,
        "state": draft.record.state,
        "proposal_id": draft.record.proposal_id,
        "requirements": start.map(|start| &start.requirements),
        "setup": start.and_then(|start| start.setup.as_ref()),
        "part": draft
            .iterations
            .last()
            .map(|iteration| &iteration.part)
            .or(start.map(|start| &start.part)),
        "iterations": iterations,
        "budget_left": budget_left(draft),
    })
}
