//! Typed pipeline DAG outline bound directly to [`isogaze_core::graph::GraphRevision`].
//!
//! Tracks draft edits separately from the last committed revision, validates structure/cycles/ports
//! via `GraphRevision::build`, maintains undo/redo history, and surfaces filter discovery metadata
//! (`docs/design/workspace.md`, `docs/design/interaction.md`).

use std::collections::BTreeMap;

use isogaze_core::graph::{GraphError, GraphRevision, Node, NodeId, Operation};
use thiserror::Error;

/// Execution state displayed beside each node in the compact pipeline outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeStatus {
    Committed,
    Dirty,
    Running,
    Stale,
    Failed,
}

impl NodeStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Committed => "Committed",
            Self::Dirty => "Draft",
            Self::Running => "Running",
            Self::Stale => "Stale",
            Self::Failed => "Failed",
        }
    }
}

/// Filter discovery catalog entry with analyst synonyms, input constraints, and cost class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub synonyms: &'static str,
    pub allowed_input: &'static str,
    pub cost_class: &'static str,
    pub notes: &'static str,
}

pub const FILTER_CATALOG: &[FilterSpec] = &[
    FilterSpec {
        id: "streamlines",
        label: "Streamlines",
        synonyms: "flow velocity trace inlet path",
        allowed_input: "three-component point or cell velocity on solid cells",
        cost_class: "High",
        notes: "Trace flow in both directions from point, line, plane, sphere or inlet seeds.",
    },
    FilterSpec {
        id: "surface",
        label: "Extract Surface",
        synonyms: "boundary shell faces exterior",
        allowed_input: "source (canonical hex in Phase 02/03)",
        cost_class: "Low",
        notes: "Extracts outward-oriented boundary faces with exact area.",
    },
    FilterSpec {
        id: "slice",
        label: "Slice Plane",
        synonyms: "cut cross-section plane clip",
        allowed_input: "source (1-component Point field on solid cells)",
        cost_class: "Medium",
        notes: "Intersects dataset with dot(normal, x) = offset and interpolates scalar field.",
    },
    FilterSpec {
        id: "contour",
        label: "Isosurface Contour",
        synonyms: "iso isosurface level set",
        allowed_input: "source (1-component Point field on solid cells)",
        cost_class: "Medium",
        notes: "Finds the surface where the field has one value. Exact for a linear field.",
    },
    FilterSpec {
        id: "threshold",
        label: "Cell Threshold",
        synonyms: "filter range mask cells",
        allowed_input: "source (1-component scalar Cell field)",
        cost_class: "Low",
        notes: "Selects cells with finite values inside [minimum, maximum].",
    },
    FilterSpec {
        id: "probe",
        label: "Point Probe",
        synonyms: "sample query xyz inspect",
        allowed_input: "source (canonical hex in Phase 02/03)",
        cost_class: "Low",
        notes: "Evaluates exact trilinear point and direct cell field values at xyz.",
    },
];

/// Searches [`FILTER_CATALOG`] by name, id, or analyst synonyms.
pub fn search_filters(query: &str) -> Vec<&'static FilterSpec> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return FILTER_CATALOG.iter().collect();
    }
    FILTER_CATALOG
        .iter()
        .filter(|spec| {
            spec.id.contains(&q)
                || spec.label.to_ascii_lowercase().contains(&q)
                || spec.synonyms.contains(&q)
        })
        .collect()
}

/// Errors returned while editing or building the pipeline outline.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum OutlineError {
    #[error(transparent)]
    Graph(#[from] GraphError),
    #[error("cannot remove root source node {0:?}")]
    CannotRemoveSource(NodeId),
    #[error("node {0:?} not found in pipeline outline")]
    NodeNotFound(NodeId),
    #[error("node {0:?} cannot be reordered past source node")]
    IllegalReorder(NodeId),
    #[error("cannot add filter before a dataset source is active")]
    MissingSourceNode,
}

/// Editable pipeline DAG with undo/redo and draft/committed separation.
#[derive(Debug, Clone)]
pub struct PipelineOutline {
    draft_nodes: Vec<Node>,
    committed_revision: Option<GraphRevision>,
    next_node_id: u64,
    next_revision: u64,
    selected_node: Option<NodeId>,
    undo_stack: Vec<Vec<Node>>,
    redo_stack: Vec<Vec<Node>>,
    node_statuses: BTreeMap<NodeId, NodeStatus>,
    last_validation_error: Option<String>,
    in_flight_revision: Option<u64>,
}

impl Default for PipelineOutline {
    fn default() -> Self {
        Self::new()
    }
}

impl PipelineOutline {
    pub fn new() -> Self {
        Self {
            draft_nodes: Vec::new(),
            committed_revision: None,
            next_node_id: 2,
            next_revision: 1,
            selected_node: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            node_statuses: BTreeMap::new(),
            last_validation_error: None,
            in_flight_revision: None,
        }
    }

    /// Initializes or updates the single root `Operation::Source` node for a new dataset generation.
    ///
    /// Existing downstream operators are preserved and retargeted to the source generation, marked
    /// `Dirty` until executed.
    pub fn sync_source_generation(&mut self, generation: u64) {
        if let Some(source) = self
            .draft_nodes
            .iter_mut()
            .find(|n| matches!(n.operation, Operation::Source { .. }))
        {
            source.operation = Operation::Source { generation };
        } else {
            let source_id = NodeId(1);
            self.draft_nodes.insert(
                0,
                Node {
                    id: source_id,
                    operation: Operation::Source { generation },
                    inputs: Vec::new(),
                },
            );
            self.selected_node = Some(source_id);
        }
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, NodeStatus::Dirty);
        }
        self.last_validation_error = None;
    }

    /// Replaces all draft nodes (used when a `03C` project hook restores a saved pipeline).
    pub fn replace_draft_nodes(&mut self, nodes: Vec<Node>) {
        self.push_undo();
        let max_id = nodes.iter().map(|n| n.id.0).max().unwrap_or(1);
        self.next_node_id = max_id.saturating_add(1).max(2);
        self.draft_nodes = nodes;
        self.selected_node = self.draft_nodes.first().map(|n| n.id);
        self.node_statuses.clear();
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, NodeStatus::Dirty);
        }
        self.last_validation_error = None;
    }

    pub fn nodes(&self) -> &[Node] {
        &self.draft_nodes
    }

    pub fn source_node_id(&self) -> Option<NodeId> {
        self.draft_nodes
            .iter()
            .find(|n| matches!(n.operation, Operation::Source { .. }))
            .map(|n| n.id)
    }

    pub fn selected_node(&self) -> Option<NodeId> {
        self.selected_node
    }

    pub fn selected_node_ref(&self) -> Option<&Node> {
        let id = self.selected_node?;
        self.draft_nodes.iter().find(|n| n.id == id)
    }

    pub fn select_node(&mut self, id: NodeId) {
        if self.draft_nodes.iter().any(|n| n.id == id) {
            self.selected_node = Some(id);
        }
    }

    pub fn node_status(&self, id: NodeId) -> NodeStatus {
        self.node_statuses
            .get(&id)
            .copied()
            .unwrap_or(NodeStatus::Dirty)
    }

    pub fn committed_revision(&self) -> Option<&GraphRevision> {
        self.committed_revision.as_ref()
    }

    pub fn last_validation_error(&self) -> Option<&str> {
        self.last_validation_error.as_deref()
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// True when the editable draft differs from the last committed `GraphRevision` or a job is in flight.
    pub fn is_draft_dirty(&self) -> bool {
        if self.in_flight_revision.is_some() {
            return true;
        }
        let Some(committed) = &self.committed_revision else {
            return !self.draft_nodes.is_empty();
        };
        match GraphRevision::build(committed.revision, self.draft_nodes.clone()) {
            Ok(candidate) => candidate.signature != committed.signature,
            Err(_) => true,
        }
    }

    /// Appends a new filter connected to the active source node.
    pub fn add_filter(&mut self, operation: Operation) -> Result<NodeId, OutlineError> {
        let source_id = self
            .source_node_id()
            .ok_or(OutlineError::MissingSourceNode)?;
        let id = NodeId(self.next_node_id);
        self.next_node_id += 1;
        let node = Node {
            id,
            operation,
            inputs: vec![source_id],
        };
        self.add_node(node)?;
        Ok(id)
    }

    /// Appends a caller-constructed node (also used by `03C` hooks) and validates immediately.
    pub fn add_node(&mut self, node: Node) -> Result<(), OutlineError> {
        self.push_undo();
        if node.id.0 >= self.next_node_id {
            self.next_node_id = node.id.0 + 1;
        }
        let id = node.id;
        self.draft_nodes.push(node);
        self.selected_node = Some(id);
        self.node_statuses.insert(id, NodeStatus::Dirty);
        self.revalidate_draft();
        Ok(())
    }

    /// Updates an existing node in draft while preserving entered values even if invalid.
    pub fn update_node(&mut self, updated: Node) -> Result<(), OutlineError> {
        let Some(pos) = self.draft_nodes.iter().position(|n| n.id == updated.id) else {
            return Err(OutlineError::NodeNotFound(updated.id));
        };
        if self.draft_nodes[pos] == updated {
            return Ok(());
        }
        self.push_undo();
        let id = updated.id;
        self.draft_nodes[pos] = updated;
        self.node_statuses.insert(id, NodeStatus::Dirty);
        self.revalidate_draft();
        Ok(())
    }

    /// Removes a non-source node from the draft outline.
    pub fn remove_node(&mut self, id: NodeId) -> Result<(), OutlineError> {
        let Some(pos) = self.draft_nodes.iter().position(|n| n.id == id) else {
            return Err(OutlineError::NodeNotFound(id));
        };
        if matches!(self.draft_nodes[pos].operation, Operation::Source { .. }) {
            return Err(OutlineError::CannotRemoveSource(id));
        }
        self.push_undo();
        self.draft_nodes.remove(pos);
        self.node_statuses.remove(&id);
        if self.selected_node == Some(id) {
            self.selected_node = self.draft_nodes.first().map(|n| n.id);
        }
        self.revalidate_draft();
        Ok(())
    }

    /// Reorders a non-source node by `delta` (`-1` up, `+1` down) where legal.
    pub fn reorder_node(&mut self, id: NodeId, delta: isize) -> Result<(), OutlineError> {
        let Some(pos) = self.draft_nodes.iter().position(|n| n.id == id) else {
            return Err(OutlineError::NodeNotFound(id));
        };
        if pos == 0 || matches!(self.draft_nodes[pos].operation, Operation::Source { .. }) {
            return Err(OutlineError::IllegalReorder(id));
        }
        let target = pos as isize + delta;
        if target < 1 || target as usize >= self.draft_nodes.len() {
            return Err(OutlineError::IllegalReorder(id));
        }
        self.push_undo();
        self.draft_nodes.swap(pos, target as usize);
        self.revalidate_draft();
        Ok(())
    }

    /// Undoes the last draft edit.
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.draft_nodes.clone());
        self.draft_nodes = prev;
        if let Some(sel) = self.selected_node
            && !self.draft_nodes.iter().any(|n| n.id == sel)
        {
            self.selected_node = self.draft_nodes.first().map(|n| n.id);
        }
        self.mark_all_draft_dirty();
        self.revalidate_draft();
        true
    }

    /// Redoes the last undone draft edit.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.draft_nodes.clone());
        self.draft_nodes = next;
        self.mark_all_draft_dirty();
        self.revalidate_draft();
        true
    }

    /// Removes all downstream filter nodes while preserving monotonic revision numbering.
    pub fn clear_filters(&mut self) {
        self.draft_nodes
            .retain(|n| matches!(n.operation, Operation::Source { .. }));
        self.selected_node = self.draft_nodes.first().map(|n| n.id);
        self.node_statuses.clear();
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, NodeStatus::Dirty);
        }
        self.last_validation_error = None;
    }

    /// Validates the current draft and constructs a strictly monotonic [`GraphRevision`]
    /// greater than `min_authoritative_revision`.
    pub fn build_next_revision_after(
        &mut self,
        min_authoritative_revision: u64,
    ) -> Result<GraphRevision, OutlineError> {
        let rev = self
            .next_revision
            .max(min_authoritative_revision.saturating_add(1));
        let graph = GraphRevision::build(rev, self.draft_nodes.clone()).inspect_err(|err| {
            self.last_validation_error = Some(err.to_string());
        })?;
        self.next_revision = rev.saturating_add(1);
        self.last_validation_error = None;
        self.in_flight_revision = Some(rev);
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, NodeStatus::Running);
        }
        Ok(graph)
    }

    /// Validates the current draft and constructs a strictly monotonic [`GraphRevision`].
    pub fn build_next_revision(&mut self) -> Result<GraphRevision, OutlineError> {
        self.build_next_revision_after(0)
    }

    /// Marks `graph` as committed once [`isogaze_core::publication::PublicationSink`] accepts it.
    pub fn mark_committed(&mut self, graph: GraphRevision) {
        if self.in_flight_revision == Some(graph.revision) {
            self.in_flight_revision = None;
        }
        let rev = graph.revision;
        let sig = graph.signature;
        self.committed_revision = Some(graph);
        let draft_matches = GraphRevision::build(rev, self.draft_nodes.clone())
            .is_ok_and(|candidate| candidate.signature == sig);
        let status = if draft_matches {
            NodeStatus::Committed
        } else {
            NodeStatus::Stale
        };
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, status);
        }
    }

    /// Marks a failed run while preserving the prior committed revision.
    pub fn mark_failed(&mut self, revision: u64, error: String) {
        if self.in_flight_revision == Some(revision) {
            self.in_flight_revision = None;
        }
        self.last_validation_error = Some(error);
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, NodeStatus::Failed);
        }
    }

    /// Marks a cancelled run while keeping the prior committed revision intact.
    pub fn mark_cancelled(&mut self, revision: u64) {
        if self.in_flight_revision == Some(revision) {
            self.in_flight_revision = None;
        }
        let status = if self.committed_revision.is_some() {
            NodeStatus::Stale
        } else {
            NodeStatus::Dirty
        };
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, status);
        }
    }

    fn push_undo(&mut self) {
        self.undo_stack.push(self.draft_nodes.clone());
        if self.undo_stack.len() > 64 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn mark_all_draft_dirty(&mut self) {
        for node in &self.draft_nodes {
            self.node_statuses.insert(node.id, NodeStatus::Dirty);
        }
    }

    fn revalidate_draft(&mut self) {
        if self.draft_nodes.is_empty() {
            self.last_validation_error = None;
            return;
        }
        match GraphRevision::build(self.next_revision.max(1), self.draft_nodes.clone()) {
            Ok(_) => self.last_validation_error = None,
            Err(err) => self.last_validation_error = Some(err.to_string()),
        }
    }
}

fn short_number(value: f64) -> String {
    if value == 0.0 || (0.01..1e5).contains(&value.abs()) {
        format!("{value:.3}")
    } else {
        format!("{value:.3e}")
    }
}

/// Human-readable short label for a [`Node`] in the pipeline outline.
pub fn node_summary(node: &Node) -> String {
    match &node.operation {
        Operation::Source { generation } => format!("#{} Source (gen {generation})", node.id.0),
        Operation::Surface => format!("#{} Surface", node.id.0),
        Operation::Slice {
            field,
            normal,
            offset,
        } => format!(
            "#{} Slice '{}' n=[{:.2},{:.2},{:.2}] d={}",
            node.id.0,
            field,
            normal[0],
            normal[1],
            normal[2],
            short_number(*offset)
        ),
        Operation::Contour { field, value } => {
            format!(
                "#{} Contour '{}' = {}",
                node.id.0,
                field,
                short_number(*value)
            )
        }
        Operation::Threshold {
            field,
            minimum,
            maximum,
        } => format!(
            "#{} Threshold '{}' [{:.2}, {:.2}]",
            node.id.0, field, minimum, maximum
        ),
        Operation::Streamlines { field, .. } => {
            format!("#{} Streamlines '{}'", node.id.0, field)
        }
        Operation::Probe { point } => format!(
            "#{} Probe [{:.2}, {:.2}, {:.2}]",
            node.id.0, point[0], point[1], point[2]
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outline_supports_add_validate_reorder_undo_redo_and_rejects_invalid_params() {
        let mut outline = PipelineOutline::new();
        outline.sync_source_generation(1);

        let slice_id = outline
            .add_filter(Operation::Slice {
                field: "pressure".into(),
                normal: [1.0, 0.0, 0.0],
                offset: 0.5,
            })
            .unwrap();
        let probe_id = outline
            .add_filter(Operation::Probe {
                point: [0.5, 0.5, 0.5],
            })
            .unwrap();

        assert_eq!(outline.nodes().len(), 3);
        outline.reorder_node(probe_id, -1).unwrap();
        assert_eq!(outline.nodes()[1].id, probe_id);

        assert!(outline.undo());
        assert_eq!(outline.nodes()[1].id, slice_id);
        assert!(outline.redo());
        assert_eq!(outline.nodes()[1].id, probe_id);

        let rev1 = outline.build_next_revision().unwrap();
        outline.mark_committed(rev1.clone());
        assert!(!outline.is_draft_dirty());

        // Invalid zero-normal slice fails GraphRevision::build without corrupting committed state.
        outline
            .update_node(Node {
                id: slice_id,
                operation: Operation::Slice {
                    field: "pressure".into(),
                    normal: [0.0, 0.0, 0.0],
                    offset: 0.5,
                },
                inputs: vec![NodeId(1)],
            })
            .unwrap();
        assert!(outline.last_validation_error().is_some());
        assert!(outline.build_next_revision().is_err());
        assert_eq!(
            outline.committed_revision().map(|r| r.revision),
            Some(rev1.revision)
        );
    }
}
