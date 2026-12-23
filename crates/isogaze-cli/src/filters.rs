use std::io::{BufWriter, Write};

use crate::{CliError, EXIT_RUNTIME_IO};
use isogaze_core::{
    execution::ExecutionOutput, filters::FilterChain, formats::write_vtu, graph::NodeId,
    project::PreviewProject, workflow::WorkflowOutputs,
};
use serde_json::{Value, json};

pub(crate) fn store_filters(project: &mut PreviewProject, path: &str) -> Result<(), CliError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CliError::invalid(format!("cannot read --filters {path}: {error}")))?;
    let chain: FilterChain = serde_json::from_str(&text)
        .map_err(|error| CliError::invalid(format!("invalid --filters {path}: {error}")))?;
    chain
        .store(project)
        .map_err(|error| CliError::invalid(error.to_string()))?;
    isogaze_core::workflow::build_workflow_graph(project, 1, 1)
        .and_then(|graph| graph.plan(None).map(|_| ()))
        .map_err(|error| CliError::invalid(format!("invalid --filters {path}: {error}")))
}

pub(crate) fn filters_json(outputs: &WorkflowOutputs) -> String {
    let filters: Vec<Value> = outputs
        .filters
        .iter()
        .map(|(id, output)| {
            let mut entry = json!({ "id": id.0, "filter": output.kind() });
            if let Some(dataset) = output.dataset() {
                entry["points"] = json!(dataset.points.len());
                entry["cells"] = json!(dataset.cells.types.len());
            }
            match output {
                ExecutionOutput::Surface(surface) => entry["area"] = json!(surface.total_area),
                ExecutionOutput::Slice(slice) => entry["area"] = json!(slice.area),
                ExecutionOutput::Contour(contour) => entry["area"] = json!(contour.area),
                ExecutionOutput::Probe(probe) => {
                    entry["fields"] = probe
                        .fields
                        .iter()
                        .map(|field| json!({ "name": field.name, "values": field.values }))
                        .collect();
                }
                ExecutionOutput::Filtered(filtered) => {
                    for measure in &filtered.measures {
                        entry["measures"][&measure.name] = json!(measure.values);
                    }
                }
                ExecutionOutput::Source(_) | ExecutionOutput::Threshold(_) => {}
            }
            entry
        })
        .collect();
    json!(filters).to_string()
}

pub(crate) fn print_node_vtu(outputs: &WorkflowOutputs, node: u64) -> Result<(), CliError> {
    let dataset = match node {
        2 => Some(&outputs.surface.dataset),
        3 => Some(&outputs.slice.dataset),
        4 => Some(&outputs.contour.dataset),
        5 => Some(&outputs.threshold.dataset),
        _ => outputs
            .filters
            .get(&NodeId(node))
            .and_then(ExecutionOutput::dataset),
    }
    .ok_or_else(|| CliError::invalid(format!("node {node} has no mesh to write")))?;
    let mut stdout = BufWriter::new(std::io::stdout().lock());
    write_vtu(&mut stdout, dataset)
        .and_then(|()| stdout.flush())
        .map_err(|error| CliError {
            code: EXIT_RUNTIME_IO,
            message: format!("cannot write node {node} as VTU: {error}"),
        })
}
