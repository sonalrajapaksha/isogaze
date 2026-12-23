use crate::{
    graph::{GraphError, Node, NodeId, Operation},
    project::{PreviewProject, ProjectError},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FILTERS_EXTENSION: &str = "filters";
pub const SOURCE_ID: u64 = 1;
pub const STANDARD_IDS: std::ops::RangeInclusive<u64> = 2..=6;
pub const FIRST_FILTER_ID: u64 = 7;
const SURFACE_ID: u64 = 2;
const THRESHOLD_ID: u64 = 5;

pub fn operation_schema() -> serde_json::Value {
    schemars::schema_for!(Operation).to_value()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedFilter {
    pub id: u64,
    pub input: u64,
    #[serde(flatten)]
    pub operation: Operation,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FilterChain {
    pub nodes: Vec<SavedFilter>,
    pub inputs: BTreeMap<u64, u64>,
    pub hidden: Vec<u64>,
    pub removed: Vec<u64>,
}

impl Default for FilterChain {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            inputs: BTreeMap::new(),
            hidden: vec![SURFACE_ID, THRESHOLD_ID],
            removed: Vec::new(),
        }
    }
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
        if let Some(id) = chain.inputs.keys().find(|id| !STANDARD_IDS.contains(id)) {
            return Err(GraphError::UnreadableFilters(format!(
                "node {id} is not a standard node"
            )));
        }
        Ok(chain)
    }

    pub fn input_of_standard_node(&self, id: u64) -> NodeId {
        NodeId(self.inputs.get(&id).copied().unwrap_or(SOURCE_ID))
    }

    pub fn leaves_out(&self, id: NodeId) -> bool {
        STANDARD_IDS.contains(&id.0) && self.removed.contains(&id.0)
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

    pub fn copy(from: &PreviewProject, to: &mut PreviewProject) -> Result<(), ProjectError> {
        match from.extensions.get(FILTERS_EXTENSION) {
            Some(json) => to.extensions.insert(FILTERS_EXTENSION, &json),
            None => Ok(()),
        }
    }

    pub fn graph_nodes(&self) -> impl Iterator<Item = Node> + '_ {
        self.nodes.iter().map(|filter| Node {
            id: NodeId(filter.id),
            operation: filter.operation.clone(),
            inputs: vec![NodeId(filter.input)],
        })
    }
}
