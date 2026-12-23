use crate::{
    graph::{GraphError, Node, NodeId, Operation},
    project::{PreviewProject, ProjectError},
};
use serde::{Deserialize, Serialize};

pub const FILTERS_EXTENSION: &str = "filters";
pub const FIRST_FILTER_ID: u64 = 7;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedFilter {
    pub id: u64,
    pub input: u64,
    #[serde(flatten)]
    pub operation: Operation,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FilterChain {
    #[serde(default)]
    pub nodes: Vec<SavedFilter>,
    #[serde(default)]
    pub hidden: Vec<u64>,
    #[serde(default)]
    pub removed: Vec<u64>,
}

impl FilterChain {
    pub fn of(project: &PreviewProject) -> Result<Self, GraphError> {
        let Some(json) = project.extensions.get(FILTERS_EXTENSION) else {
            return Ok(Self::default());
        };
        let chain: Self = serde_json::from_str(&json)
            .map_err(|error| GraphError::UnreadableFilters(error.to_string()))?;
        for filter in &chain.nodes {
            if filter.id < FIRST_FILTER_ID || matches!(filter.operation, Operation::Source { .. }) {
                return Err(GraphError::UnreadableFilters(format!(
                    "filter {} has a reserved number or kind",
                    filter.id
                )));
            }
        }
        Ok(chain)
    }

    pub fn store(&self, project: &mut PreviewProject) -> Result<(), ProjectError> {
        if *self == Self::default() && project.extensions.get(FILTERS_EXTENSION).is_none() {
            return Ok(());
        }
        let json = serde_json::to_string(self).map_err(|error| ProjectError::InvalidField {
            field: FILTERS_EXTENSION,
            reason: error.to_string(),
        })?;
        project.extensions.insert(FILTERS_EXTENSION, &json)
    }

    pub fn graph_nodes(&self) -> impl Iterator<Item = Node> + '_ {
        self.nodes.iter().map(|filter| Node {
            id: NodeId(filter.id),
            operation: filter.operation.clone(),
            inputs: vec![NodeId(filter.input)],
        })
    }
}
