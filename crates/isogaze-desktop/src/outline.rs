//! Typed pipeline DAG outline bound directly to [`isogaze_core::graph::GraphRevision`].
//!
//! Tracks draft edits separately from the last committed revision, validates structure/cycles/ports
//! via `GraphRevision::build`, maintains undo/redo history, and surfaces filter discovery metadata
//! (`docs/design/workspace.md`, `docs/design/interaction.md`).

use std::collections::{BTreeMap, BTreeSet};

use isogaze_core::Association;
use isogaze_core::filters::{FIRST_FILTER_ID, FilterChain, STANDARD_IDS, SavedFilter};
use isogaze_core::graph::{GraphError, GraphRevision, Node, NodeId, Operation};
use isogaze_core::operators::{ClipShape, ClipSide, WarpBy};
use thiserror::Error;

/// Execution state displayed beside each node in the compact pipeline outline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeStatus {
    Committed,
    Dirty,
    Running,
    Stale,
    Failed,
    Skipped,
}

impl NodeStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Committed => "Committed",
            Self::Dirty => "Draft",
            Self::Running => "Running",
            Self::Stale => "Stale",
            Self::Failed => "Failed",
            Self::Skipped => "Skipped",
        }
    }
}

/// Filter discovery catalog entry with analyst synonyms, input constraints, and cost class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilterSpec {
    pub id: &'static str,
    pub group: FilterGroup,
    pub label: &'static str,
    pub synonyms: &'static str,
    pub allowed_input: &'static str,
    pub cost_class: &'static str,
    pub notes: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterGroup {
    Cut,
    Flow,
    Values,
    Shape,
}

pub const FILTER_CATALOG: &[FilterSpec] = &[
    FilterSpec {
        id: "slice",
        group: FilterGroup::Cut,
        label: "Slice",
        synonyms: "cut cross-section plane",
        allowed_input: "a point field with one component",
        cost_class: "Medium",
        notes: "Cuts solids into polygons and surfaces into lines where dot(normal, x) = offset.",
    },
    FilterSpec {
        id: "clip",
        group: FilterGroup::Cut,
        label: "Clip",
        synonyms: "cut remove half box sphere inside",
        allowed_input: "lines, surfaces or solids",
        cost_class: "Medium",
        notes: "Keeps the part on one side of a plane, box or sphere, as closed solids or whole cells.",
    },
    FilterSpec {
        id: "threshold",
        group: FilterGroup::Cut,
        label: "Threshold",
        synonyms: "filter range mask cells",
        allowed_input: "a cell field with one component",
        cost_class: "Low",
        notes: "Selects cells with finite values inside [minimum, maximum].",
    },
    FilterSpec {
        id: "contour",
        group: FilterGroup::Cut,
        label: "Contour",
        synonyms: "iso isosurface level set",
        allowed_input: "a point field with one component",
        cost_class: "Medium",
        notes: "Finds the surface where the field has one value. Exact for a linear field.",
    },
    FilterSpec {
        id: "surface",
        group: FilterGroup::Cut,
        label: "Surface",
        synonyms: "boundary shell faces exterior",
        allowed_input: "solid or surface cells",
        cost_class: "Low",
        notes: "Extracts outward-oriented boundary faces with exact area.",
    },
    FilterSpec {
        id: "streamlines",
        group: FilterGroup::Flow,
        label: "Streamlines",
        synonyms: "flow velocity trace inlet path",
        allowed_input: "three-component point or cell velocity on solid cells",
        cost_class: "High",
        notes: "Trace flow in both directions from point, line, plane, sphere or inlet seeds.",
    },
    FilterSpec {
        id: "vorticity",
        group: FilterGroup::Flow,
        label: "Vorticity",
        synonyms: "curl rotation vortex",
        allowed_input: "a field with three components",
        cost_class: "Medium",
        notes: "Computes the curl of a three-component field.",
    },
    FilterSpec {
        id: "q_criterion",
        group: FilterGroup::Flow,
        label: "Q-criterion",
        synonyms: "q criterion vortex identification",
        allowed_input: "a field with three components",
        cost_class: "Medium",
        notes: "Measures rotation relative to strain using the velocity gradient.",
    },
    FilterSpec {
        id: "divergence",
        group: FilterGroup::Flow,
        label: "Divergence",
        synonyms: "div expansion contraction",
        allowed_input: "a field with three components",
        cost_class: "Medium",
        notes: "Measures how much a three-component field spreads out.",
    },
    FilterSpec {
        id: "derivative",
        group: FilterGroup::Flow,
        label: "Gradient",
        synonyms: "derivative slope",
        allowed_input: "a field with one or three components",
        cost_class: "Medium",
        notes: "Derivatives of a field. Exact for a linear field.",
    },
    FilterSpec {
        id: "calculator",
        group: FilterGroup::Values,
        label: "Calculator",
        synonyms: "formula math expression compute",
        allowed_input: "any field on points or cells",
        cost_class: "Low",
        notes: "Computes a new field from a typed formula.",
    },
    FilterSpec {
        id: "probe",
        group: FilterGroup::Values,
        label: "Probe",
        synonyms: "sample query xyz inspect",
        allowed_input: "solid cells",
        cost_class: "Low",
        notes: "Interpolates the point fields at xyz and reads the fields of the cell.",
    },
    FilterSpec {
        id: "integrate",
        group: FilterGroup::Values,
        label: "Integrate",
        synonyms: "integral average mean flow rate flux area volume length",
        allowed_input: "lines, surfaces or solids",
        cost_class: "Low",
        notes: "Integrals, averages and the flow through a surface.",
    },
    FilterSpec {
        id: "cell_to_point",
        group: FilterGroup::Values,
        label: "Cell to Point",
        synonyms: "convert smooth average",
        allowed_input: "cell fields",
        cost_class: "Low",
        notes: "Gives each point the mean of the cells around it.",
    },
    FilterSpec {
        id: "point_to_cell",
        group: FilterGroup::Values,
        label: "Point to Cell",
        synonyms: "convert average",
        allowed_input: "point fields",
        cost_class: "Low",
        notes: "Gives each cell its average of the point fields.",
    },
    FilterSpec {
        id: "warp",
        group: FilterGroup::Shape,
        label: "Deformed shape",
        synonyms: "warp vector displacement deformation bend",
        allowed_input: "a point field with three components",
        cost_class: "Low",
        notes: "Moves the points along a vector field, with a scale factor.",
    },
    FilterSpec {
        id: "warp_scalar",
        group: FilterGroup::Shape,
        label: "Warp",
        synonyms: "elevation height relief carpet",
        allowed_input: "a point field with one component",
        cost_class: "Low",
        notes: "Moves the points in one direction by the value of a field.",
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
    #[error("a filter cannot take its own output, a probe or a filter that depends on it")]
    IllegalInput,
}

#[derive(Debug, Clone, PartialEq)]
struct Draft {
    nodes: Vec<Node>,
    selected: Option<NodeId>,
    hidden: BTreeSet<NodeId>,
}

pub struct OutlineRow {
    pub node: Node,
    pub depth: usize,
    pub visible: bool,
}

pub fn replaces_input(operation: &Operation) -> bool {
    matches!(
        operation,
        Operation::Surface
            | Operation::Threshold { .. }
            | Operation::Clip(_)
            | Operation::Calculator(_)
            | Operation::Derivative(_)
            | Operation::Convert { .. }
            | Operation::Integrate
            | Operation::Warp(_)
    )
}

pub fn gives_dataset(operation: &Operation) -> bool {
    !matches!(operation, Operation::Probe { .. })
}

/// Editable pipeline DAG with undo/redo and draft/committed separation.
#[derive(Debug, Clone)]
pub struct PipelineOutline {
    draft_nodes: Vec<Node>,
    committed_revision: Option<GraphRevision>,
    next_node_id: u64,
    next_revision: u64,
    selected_node: Option<NodeId>,
    hidden: BTreeSet<NodeId>,
    undo_stack: Vec<Draft>,
    edit_epoch: u64,
    redo_stack: Vec<Draft>,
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
            next_node_id: FIRST_FILTER_ID,
            next_revision: 1,
            selected_node: None,
            hidden: BTreeSet::new(),
            undo_stack: Vec::new(),
            edit_epoch: 0,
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
            if source.operation == (Operation::Source { generation }) {
                return;
            }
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
        self.install_draft_nodes(nodes);
    }

    fn install_draft_nodes(&mut self, nodes: Vec<Node>) {
        let max_id = nodes.iter().map(|n| n.id.0).max().unwrap_or(1);
        self.next_node_id = max_id.saturating_add(1).max(FIRST_FILTER_ID);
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
        if self.source_node_id() == Some(id) {
            return NodeStatus::Committed;
        }
        self.node_statuses
            .get(&id)
            .copied()
            .unwrap_or(NodeStatus::Dirty)
    }

    pub fn is_running(&self) -> bool {
        self.in_flight_revision.is_some()
    }

    pub fn committed_revision(&self) -> Option<&GraphRevision> {
        self.committed_revision.as_ref()
    }

    pub fn last_validation_error(&self) -> Option<&str> {
        self.last_validation_error.as_deref()
    }

    pub(crate) fn edit_epoch(&self) -> u64 {
        self.edit_epoch
    }

    pub(crate) fn clear_edit_history(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.edit_epoch += 1;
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

    pub fn add_filter(&mut self, operation: Operation) -> Result<NodeId, OutlineError> {
        let input = self
            .input_for_new_filter()
            .ok_or(OutlineError::MissingSourceNode)?;
        let id = NodeId(self.next_node_id);
        self.next_node_id += 1;
        let hides = replaces_input(&operation);
        self.add_node(Node {
            id,
            operation,
            inputs: vec![input],
        })?;
        if hides {
            self.hidden.insert(input);
        }
        Ok(id)
    }

    pub fn input_for_new_filter(&self) -> Option<NodeId> {
        let node = self.selected_node_ref();
        match node {
            Some(node) if gives_dataset(&node.operation) => Some(node.id),
            Some(node) => node.inputs.first().copied(),
            None => self.source_node_id(),
        }
    }

    fn node(&self, id: NodeId) -> Option<&Node> {
        self.draft_nodes.iter().find(|node| node.id == id)
    }

    pub fn input_of(&self, id: NodeId) -> Option<NodeId> {
        self.node(id)?.inputs.first().copied()
    }

    fn comes_from(&self, id: NodeId, ancestor: NodeId) -> bool {
        let mut current = Some(id);
        for _ in 0..=self.draft_nodes.len() {
            match current {
                Some(node) if node == ancestor => return true,
                Some(node) => current = self.input_of(node),
                None => return false,
            }
        }
        false
    }

    pub fn possible_inputs(&self, id: NodeId) -> Vec<&Node> {
        self.draft_nodes
            .iter()
            .filter(|node| gives_dataset(&node.operation) && !self.comes_from(node.id, id))
            .collect()
    }

    pub fn set_input(&mut self, id: NodeId, input: NodeId) -> Result<(), OutlineError> {
        let mut node = self
            .node(id)
            .cloned()
            .ok_or(OutlineError::NodeNotFound(id))?;
        if !self.possible_inputs(id).iter().any(|node| node.id == input) {
            return Err(OutlineError::IllegalInput);
        }
        node.inputs = vec![input];
        self.update_node(node)
    }

    pub fn is_visible(&self, id: NodeId) -> bool {
        !self.hidden.contains(&id)
    }

    pub fn set_visible(&mut self, id: NodeId, visible: bool) {
        if self.node(id).is_none() || self.is_visible(id) == visible {
            return;
        }
        self.push_undo();
        if visible {
            self.hidden.remove(&id);
        } else {
            self.hidden.insert(id);
        }
    }

    pub fn rows(&self) -> Vec<OutlineRow> {
        let mut rows = Vec::with_capacity(self.draft_nodes.len());
        let mut waiting: Vec<(&Node, usize)> = self
            .draft_nodes
            .iter()
            .rev()
            .filter(|node| node.inputs.is_empty())
            .map(|node| (node, 0))
            .collect();
        while let Some((node, depth)) = waiting.pop() {
            rows.push(OutlineRow {
                node: node.clone(),
                depth,
                visible: self.is_visible(node.id),
            });
            waiting.extend(
                self.draft_nodes
                    .iter()
                    .rev()
                    .filter(|child| child.inputs.first() == Some(&node.id))
                    .map(|child| (child, depth + 1)),
            );
        }
        rows
    }

    pub fn saved_filters(&self) -> FilterChain {
        let filters = self
            .draft_nodes
            .iter()
            .filter(|node| !node.inputs.is_empty());
        let (standard, added): (Vec<&Node>, Vec<&Node>) =
            filters.partition(|node| STANDARD_IDS.contains(&node.id.0));
        FilterChain {
            nodes: added
                .iter()
                .map(|node| SavedFilter {
                    id: node.id.0,
                    input: node.inputs[0].0,
                    operation: node.operation.clone(),
                })
                .collect(),
            inputs: standard
                .iter()
                .filter(|node| Some(node.inputs[0]) != self.source_node_id())
                .map(|node| (node.id.0, node.inputs[0].0))
                .collect(),
            hidden: self
                .draft_nodes
                .iter()
                .map(|node| node.id)
                .filter(|id| !self.is_visible(*id))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(|id| id.0)
                .collect(),
            removed: STANDARD_IDS
                .filter(|id| !standard.iter().any(|node| node.id.0 == *id))
                .collect(),
        }
    }

    pub fn restore(&mut self, graph: &GraphRevision, chain: &FilterChain) {
        let listed: Vec<Node> = graph
            .nodes()
            .iter()
            .filter(|node| !chain.removed.contains(&node.id.0))
            .cloned()
            .collect();
        let listed = GraphRevision::build(graph.revision, listed).unwrap_or_else(|_| graph.clone());
        let selected = self.selected_node;
        self.install_draft_nodes(listed.nodes().to_vec());
        self.hidden = chain.hidden.iter().copied().map(NodeId).collect();
        if let Some(id) = selected {
            self.select_node(id);
        }
        self.mark_committed(listed);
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
        let removed = self.draft_nodes.remove(pos);
        let input = removed.inputs.first().copied();
        for node in &mut self.draft_nodes {
            if node.inputs.contains(&id) {
                node.inputs.clone_from(&removed.inputs);
                self.node_statuses.insert(node.id, NodeStatus::Dirty);
            }
        }
        if !self.hidden.remove(&id)
            && replaces_input(&removed.operation)
            && let Some(input) = input
        {
            self.hidden.remove(&input);
        }
        self.node_statuses.remove(&id);
        if self.selected_node == Some(id) {
            self.selected_node = input;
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
        let siblings: Vec<usize> = (0..self.draft_nodes.len())
            .filter(|&index| self.draft_nodes[index].inputs == self.draft_nodes[pos].inputs)
            .collect();
        let target = siblings
            .iter()
            .position(|&index| index == pos)
            .and_then(|place| place.checked_add_signed(delta))
            .and_then(|place| siblings.get(place).copied())
            .ok_or(OutlineError::IllegalReorder(id))?;
        self.push_undo();
        self.draft_nodes.swap(pos, target);
        self.revalidate_draft();
        Ok(())
    }

    /// Undoes the last draft edit.
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.draft());
        self.restore_draft(prev);
        true
    }

    /// Redoes the last undone draft edit.
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.draft());
        self.restore_draft(next);
        true
    }

    /// Removes all downstream filter nodes while preserving monotonic revision numbering.
    pub fn clear_filters(&mut self) {
        self.edit_epoch += 1;
        self.draft_nodes
            .retain(|n| matches!(n.operation, Operation::Source { .. }));
        self.hidden.clear();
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

    pub fn mark_node_failures(
        &mut self,
        outputs: &isogaze_core::publication::GraphOutputs,
    ) -> usize {
        let mut failures = 0;
        for (id, output) in outputs {
            if let Some(failure) = output.failure() {
                failures += 1;
                if self.node_statuses.get(id) == Some(&NodeStatus::Committed) {
                    let status = if failure.upstream.is_some() {
                        NodeStatus::Skipped
                    } else {
                        NodeStatus::Failed
                    };
                    self.node_statuses.insert(*id, status);
                }
            }
        }
        failures
    }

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

    fn draft(&self) -> Draft {
        Draft {
            nodes: self.draft_nodes.clone(),
            selected: self.selected_node,
            hidden: self.hidden.clone(),
        }
    }

    fn push_undo(&mut self) {
        self.edit_epoch += 1;
        self.undo_stack.push(self.draft());
        if self.undo_stack.len() > 64 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn restore_draft(&mut self, draft: Draft) {
        self.edit_epoch += 1;
        self.draft_nodes = draft.nodes;
        self.hidden = draft.hidden;
        self.selected_node = draft.selected;
        self.revalidate_draft();
        if self.is_draft_dirty() {
            self.mark_all_draft_dirty();
        } else {
            for node in &self.draft_nodes {
                if !matches!(
                    self.node_statuses.get(&node.id),
                    Some(NodeStatus::Failed | NodeStatus::Skipped)
                ) {
                    self.node_statuses.insert(node.id, NodeStatus::Committed);
                }
            }
        }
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
        Operation::Slice { field, .. } if field.is_empty() => format!("#{} Slice", node.id.0),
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
        Operation::Clip(clip) => {
            let (shape, sides) = match clip.shape {
                ClipShape::Plane { .. } => ("plane", ["behind", "in front of"]),
                ClipShape::Box { .. } => ("box", ["inside", "outside"]),
                ClipShape::Sphere { .. } => ("sphere", ["inside", "outside"]),
            };
            let side = sides[usize::from(clip.side == ClipSide::Outside)];
            format!("#{} Clip {side} a {shape}", node.id.0)
        }
        Operation::Calculator(calculator) => {
            format!("#{} Calculator '{}'", node.id.0, calculator.name)
        }
        Operation::Derivative(derivative) => {
            format!("#{} Derivative '{}'", node.id.0, derivative.output_name())
        }
        Operation::Convert { to } => format!(
            "#{} {}",
            node.id.0,
            match to {
                Association::Point => "Cell data to points",
                Association::Cell => "Point data to cells",
            }
        ),
        Operation::Integrate => format!("#{} Integrate", node.id.0),
        Operation::Warp(warp) => {
            let (WarpBy::Vector { field } | WarpBy::Scalar { field, .. }) = &warp.by;
            format!("#{} Deformed by '{field}'", node.id.0)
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
        outline.select_node(NodeId(1));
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

    fn slice() -> Operation {
        Operation::Slice {
            field: "p".into(),
            normal: [0.0, 0.0, 1.0],
            offset: 0.5,
        }
    }

    fn contour() -> Operation {
        Operation::Contour {
            field: "p".into(),
            value: 1.0,
        }
    }

    fn chained() -> (PipelineOutline, [NodeId; 4]) {
        let mut outline = PipelineOutline::new();
        outline.sync_source_generation(1);
        let source = outline.source_node_id().unwrap();
        let first = outline.add_filter(slice()).unwrap();
        let second = outline.add_filter(contour()).unwrap();
        let third = outline.add_filter(Operation::Surface).unwrap();
        (outline, [source, first, second, third])
    }

    #[test]
    fn a_new_filter_takes_the_selected_node_and_a_probe_passes_its_input_on() {
        let (mut outline, [source, first, second, third]) = chained();
        let depths: Vec<_> = outline
            .rows()
            .iter()
            .map(|row| (row.node.id, row.depth))
            .collect();
        assert_eq!(depths, [(source, 0), (first, 1), (second, 2), (third, 3)]);
        assert!(!outline.is_visible(second) && outline.is_visible(first));
        outline.select_node(first);
        outline
            .add_filter(Operation::Probe { point: [0.0; 3] })
            .unwrap();
        let after_probe = outline.add_filter(contour()).unwrap();
        assert_eq!(outline.input_of(after_probe), Some(first));
    }

    #[test]
    fn an_input_cannot_make_a_circle_and_a_removed_node_hands_its_input_on() {
        let (mut outline, [source, first, second, third]) = chained();
        assert_eq!(
            outline.set_input(first, third),
            Err(OutlineError::IllegalInput)
        );
        let choices: Vec<_> = outline
            .possible_inputs(second)
            .iter()
            .map(|n| n.id)
            .collect();
        assert_eq!(choices, [source, first]);
        outline.remove_node(first).unwrap();
        assert_eq!(outline.input_of(second), Some(source));
        outline.remove_node(third).unwrap();
        assert!(outline.is_visible(second));
        assert!(outline.undo() && outline.undo());
        assert_eq!(outline.input_of(second), Some(first));
        assert!(!outline.is_visible(second));
        assert!(outline.last_validation_error().is_none());
    }

    #[test]
    fn restoring_streamlines_and_clip_starts_with_empty_history() {
        let mut source = PipelineOutline::new();
        source.sync_source_generation(1);
        let flow = source
            .add_filter(Operation::Streamlines {
                field: "velocity_m_s".into(),
                association: isogaze_core::Association::Point,
                seeds: Default::default(),
                options: Default::default(),
            })
            .unwrap();
        let clip = source
            .add_filter(Operation::Clip(isogaze_core::operators::Clip {
                shape: isogaze_core::operators::ClipShape::Plane {
                    normal: [1.0, 0.0, 0.0],
                    offset: 0.5,
                },
                side: isogaze_core::operators::ClipSide::Inside,
                whole_cells: false,
            }))
            .unwrap();
        let chain = source.saved_filters();
        let graph = GraphRevision::build(2, source.nodes().to_vec()).unwrap();
        let mut reopened = PipelineOutline::new();
        reopened.restore(&graph, &chain);
        assert!(!reopened.can_undo());
        assert!(!reopened.can_redo());
        assert!(!reopened.undo());
        assert_eq!(reopened.input_of(clip), Some(flow));
    }

    #[test]
    fn saved_filters_bring_the_same_outline_back() {
        let (mut outline, [_, first, _, _]) = chained();
        outline.set_visible(first, false);
        let saved = outline.saved_filters();
        assert_eq!(saved.removed, [2, 3, 4, 5, 6]);
        let text = serde_json::to_string(&saved).unwrap();
        let read: FilterChain = serde_json::from_str(&text).unwrap();
        assert_eq!(read, saved);
        let mut nodes = outline.nodes().to_vec();
        nodes.push(Node {
            id: NodeId(2),
            operation: Operation::Surface,
            inputs: vec![NodeId(1)],
        });
        let graph = GraphRevision::build(4, nodes).unwrap();
        let mut restored = PipelineOutline::new();
        restored.restore(&graph, &read);
        assert_eq!(restored.saved_filters(), saved);
        assert!(!restored.is_draft_dirty());
    }
}
