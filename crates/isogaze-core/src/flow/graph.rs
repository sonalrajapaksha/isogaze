use crate::{
    Association, Dataset,
    execution::{ExecutionError, ExecutionOutput, FilterResult, Filtered, Measure},
    graph::{CancellationToken, NodeId},
};

use super::{FlowError, Seeds, StopReason, TraceOptions, streamlines};

pub(crate) fn execute_streamlines(
    node: NodeId,
    dataset: &Dataset,
    association: Association,
    field: &str,
    seeds: Seeds,
    options: TraceOptions,
    cancellation: &CancellationToken,
) -> Result<ExecutionOutput, ExecutionError> {
    let (output, traces) = streamlines(dataset, association, field, seeds, options, || {
        cancellation.is_cancelled()
    })
    .map_err(|source| match source {
        FlowError::Cancelled => ExecutionError::Cancelled,
        _ => ExecutionError::Flow { node, source },
    })?;
    let stops = [
        (StopReason::LeftMesh, "Left mesh"),
        (StopReason::TooSlow, "Too slow"),
        (StopReason::TooLong, "Reached time or length limit"),
        (StopReason::TooManySteps, "Reached step limit"),
        (StopReason::InvalidVelocity, "Invalid velocity"),
        (StopReason::StepUnderflow, "Step below numerical precision"),
    ];
    let measures = stops
        .into_iter()
        .filter_map(|(reason, name)| {
            let count = traces
                .iter()
                .flat_map(|trace| [trace.forward_stop, trace.backward_stop])
                .filter(|stop| *stop == Some(reason))
                .count();
            (count > 0).then(|| Measure {
                name: name.into(),
                values: vec![count as f64],
            })
        })
        .collect();
    Ok(ExecutionOutput::Filtered(Filtered::new((
        FilterResult {
            filter: "streamlines",
            measures,
        },
        output,
    ))))
}

pub(crate) fn streamline_peak_bytes(source: &Dataset, seeds: Seeds, options: TraceOptions) -> u64 {
    let components = |association| {
        source
            .fields
            .iter()
            .filter(|field| field.association == association)
            .map(|field| field.components as u64)
            .fold(0, u64::saturating_add)
    };
    let directions = if options.direction == super::TraceDirection::Both {
        2
    } else {
        1
    };
    let seed_count = seeds.count() as u64;
    let samples = seed_count.saturating_mul(
        (options.max_steps as u64)
            .saturating_mul(directions)
            .saturating_add(1),
    );
    let sample_bytes = 160_u64.saturating_add(components(Association::Point).saturating_mul(24));
    samples
        .saturating_mul(sample_bytes)
        .saturating_add(seed_count.saturating_mul(
            64_u64.saturating_add(components(Association::Cell).saturating_mul(24)),
        ))
        .saturating_add((source.cells.types.len() as u64).saturating_mul(256))
}
