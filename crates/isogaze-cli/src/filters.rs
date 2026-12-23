use crate::CliError;
use isogaze_core::{
    execution::ExecutionOutput, filters::FilterChain, project::PreviewProject,
    publication::GraphOutputs, workflow::WorkflowOutputs,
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
    graph_json(&outputs.filters).to_string()
}

pub(crate) fn graph_json(outputs: &GraphOutputs) -> Value {
    let filters: Vec<Value> = outputs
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
                ExecutionOutput::Threshold(output) => entry["selected_cells"] = json!(output.len()),
                ExecutionOutput::Failed(failure) => {
                    entry["status"] = json!(if failure.upstream.is_some() {
                        "skipped"
                    } else {
                        "failed"
                    });
                    entry["reason"] = json!(failure.reason);
                    entry["upstream"] = json!(failure.upstream.map(|id| id.0));
                }
                ExecutionOutput::Source(_) => {}
            }
            entry
        })
        .collect();
    json!(filters)
}
