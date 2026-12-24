use super::*;
use crate::render::{LineLook, Paint, RangeMode, Style};
use isogaze_core::filters::{FilterChain, STANDARD_IDS};
use isogaze_core::project::{ContourSpec, SliceSpec, ThresholdSpec};

const FLAT: f64 = 1e-9;
const OUTLINE_COLOR: [u8; 3] = [128, 132, 138];
const LAYER_COLOR: [u8; 3] = [214, 180, 120];
const LINE_PIXELS: f32 = 2.5;
const POINT_SIZE: f64 = 0.012;

fn scalar_field(dataset: &Dataset, association: Association) -> Option<(String, [f64; 2])> {
    let ranges: Vec<_> = dataset
        .fields
        .iter()
        .filter(|field| field.association == association && field.components == 1)
        .map(|field| {
            let stats = field_stats(field, VectorDisplay::Magnitude);
            (field.name.clone(), [stats.min, stats.max])
        })
        .collect();
    ranges
        .iter()
        .find(|(_, [low, high])| high > low)
        .or(ranges.first())
        .cloned()
}

fn cut_through_the_middle(dataset: &Dataset) -> ([f64; 3], f64) {
    let Some(bounds) = dataset_bounds(dataset) else {
        return ([1.0, 0.0, 0.0], 0.5);
    };
    let size: [f64; 3] = std::array::from_fn(|axis| bounds.max[axis] - bounds.min[axis]);
    let largest = size.iter().copied().fold(0.0, f64::max);
    let across = (0..3)
        .filter(|&axis| size[axis] > FLAT * largest)
        .min_by(|&a, &b| size[a].total_cmp(&size[b]))
        .unwrap_or_else(|| thinnest_axis(&bounds));
    (
        std::array::from_fn(|axis| f64::from(u8::from(axis == across))),
        bounds.centroid[across],
    )
}

pub(super) fn default_operation(id: &str, input: Option<&Dataset>) -> Option<Operation> {
    let scalar = |association| {
        input
            .and_then(|dataset| scalar_field(dataset, association))
            .unwrap_or_else(|| ("pressure".into(), [0.0, 0.0]))
    };
    Some(match id {
        "surface" => Operation::Surface,
        "slice" => {
            let (normal, offset) = input.map_or(([1.0, 0.0, 0.0], 0.5), cut_through_the_middle);
            Operation::Slice {
                field: String::new(),
                normal,
                offset,
            }
        }
        "contour" => {
            let (field, [low, high]) = scalar(Association::Point);
            let middle = 0.5 * (low + high);
            Operation::Contour {
                field,
                value: if middle.is_finite() { middle } else { 0.0 },
            }
        }
        "threshold" => {
            let (field, [minimum, maximum]) = scalar(Association::Cell);
            Operation::Threshold {
                field,
                minimum,
                maximum,
            }
        }
        "probe" => Operation::Probe {
            point: input
                .and_then(dataset_bounds)
                .map_or([0.5; 3], |bounds| bounds.centroid),
        },
        "streamlines" => {
            let (association, field) = input.and_then(streamlines::velocity_field)?;
            Operation::Streamlines {
                field,
                association,
                seeds: Default::default(),
                options: Default::default(),
            }
        }
        _ => {
            let middle = input.map_or(([1.0, 0.0, 0.0], 0.5), cut_through_the_middle);
            return filter_forms::default_filter(id, input, middle);
        }
    })
}

pub(super) fn nearest_dataset(
    outline: &PipelineOutline,
    committed: Option<&GraphOutputs>,
    source: Option<&Arc<Dataset>>,
    id: NodeId,
) -> Option<Arc<Dataset>> {
    let mut node = id;
    for _ in 0..=outline.nodes().len() {
        if let Some(dataset) = committed
            .and_then(|outputs| outputs.get(&node))
            .and_then(ExecutionOutput::dataset)
        {
            return Some(Arc::clone(dataset));
        }
        match outline.input_of(node) {
            Some(input) => node = input,
            None => break,
        }
    }
    source.cloned()
}

pub(super) fn produced_field(
    op: &Operation,
    current: Option<&(Association, String)>,
) -> Option<(Association, String)> {
    match op {
        Operation::Derivative(deriv) => Some((deriv.association, deriv.output_name())),
        Operation::Calculator(calc) if !calc.name.trim().is_empty() => {
            Some((calc.association, calc.name.clone()))
        }
        Operation::Convert { to } => current.map(|(_, name)| (*to, name.clone())),
        _ => None,
    }
}

pub(super) fn update_filter_settings(
    outline: &mut PipelineOutline,
    edited: Node,
) -> Option<(Association, String)> {
    let field = match &edited.operation {
        Operation::Derivative(derivative) if !derivative.field.is_empty() => {
            Some((derivative.association, derivative.output_name()))
        }
        _ => None,
    };
    outline.update_node(edited).ok()?;
    field
}

fn has_solid_cells(ds: &Dataset) -> bool {
    ds.cells
        .types
        .iter()
        .any(|kind| matches!(kind, 10 | 12..=14 | 24..=27 | 29))
}

fn has_surface_or_solid_cells(ds: &Dataset) -> bool {
    ds.cells
        .types
        .iter()
        .any(|kind| matches!(kind, 5..=10 | 12..=14 | 22..=29))
}

pub(super) fn remove_filter(
    outline: &mut PipelineOutline,
    opacities: &mut crate::render::Opacities,
    actions: &mut PendingUiActions,
    id: isogaze_core::graph::NodeId,
) {
    if outline.remove_node(id).is_ok() {
        keep_listed(opacities, outline);
        actions.run_quality = Some(RenderQuality::Exact);
    }
}

pub(super) fn keep_listed(opacities: &mut crate::render::Opacities, outline: &PipelineOutline) {
    let listed = outline.nodes();
    opacities
        .nodes
        .retain(|id, _| listed.iter().any(|node| node.id == *id));
}

pub(super) struct PendingField {
    made: (Association, String),
    shown_meanwhile: Option<(Association, String)>,
}

impl DesktopApp {
    pub(super) fn wait_for_field(&mut self, made: (Association, String)) {
        self.pending_field = Some(PendingField {
            made,
            shown_meanwhile: self.active_field.clone(),
        });
    }

    pub(super) fn show_pending_field(&mut self) {
        let Some(pending) = self.pending_field.take() else {
            return;
        };
        let (association, name) = &pending.made;
        let was_made = self.committed_outputs.as_ref().is_some_and(|committed| {
            committed
                .output
                .values()
                .filter_map(ExecutionOutput::dataset)
                .any(|dataset| dataset.field(*association, name).is_some())
        });
        if was_made && self.active_field == pending.shown_meanwhile {
            self.active_field = Some(pending.made);
        }
    }

    pub(super) fn forget_filter_opacities(&mut self) {
        self.inside.opacities.nodes.clear();
    }

    pub(super) fn keep_listed_opacities(&mut self) {
        keep_listed(&mut self.inside.opacities, &self.outline);
    }

    pub(super) fn nearest_solid_input(&self) -> Option<(Option<NodeId>, Arc<Dataset>)> {
        let mut current = self.outline.input_for_new_filter();
        for _ in 0..=self.outline.nodes().len() {
            let Some(node_id) = current else { break };
            if let Some(ds) = nearest_dataset(
                &self.outline,
                self.committed_outputs
                    .as_ref()
                    .map(|snapshot| snapshot.output.as_ref()),
                self.active_dataset.as_ref(),
                node_id,
            ) && has_solid_cells(&ds)
            {
                return Some((Some(node_id), ds));
            }
            current = self.outline.input_of(node_id);
        }
        let ds = self.active_dataset.as_ref()?;
        has_solid_cells(ds).then(|| (self.outline.source_node_id(), Arc::clone(ds)))
    }

    pub(super) fn nearest_solid_velocity_input(&self) -> Option<(Option<NodeId>, Arc<Dataset>)> {
        let mut current = self.outline.input_for_new_filter();
        for _ in 0..=self.outline.nodes().len() {
            let Some(node_id) = current else { break };
            if let Some(ds) = nearest_dataset(
                &self.outline,
                self.committed_outputs
                    .as_ref()
                    .map(|snapshot| snapshot.output.as_ref()),
                self.active_dataset.as_ref(),
                node_id,
            ) && streamlines::velocity_field(&ds).is_some()
                && has_solid_cells(&ds)
            {
                return Some((Some(node_id), ds));
            }
            current = self.outline.input_of(node_id);
        }
        let ds = self.active_dataset.as_ref()?;
        if streamlines::velocity_field(ds).is_some() && has_solid_cells(ds) {
            Some((self.outline.source_node_id(), Arc::clone(ds)))
        } else {
            None
        }
    }

    pub(super) fn perform_redo(&mut self) {
        if self.outline.redo() {
            self.refresh_filter_history();
        }
    }

    pub(super) fn refresh_filter_history(&mut self) {
        let field = self
            .outline
            .selected_node_ref()
            .and_then(|node| produced_field(&node.operation, self.active_field.as_ref()));
        if self.outline.is_draft_dirty() {
            self.run_filter_edit(field);
        } else {
            if let Some(field) = field {
                self.active_field = Some(field);
                self.vector_display = VectorDisplay::Magnitude;
            }
            self.rebuild_render_snapshot();
        }
    }

    pub(super) fn run_filter_edit(&mut self, field: Option<(Association, String)>) {
        if self.active_dataset.is_some() {
            self.pending_field = None;
            if let Some(field) = field {
                self.vector_display = VectorDisplay::Magnitude;
                self.wait_for_field(field);
            }
            self.run_pipeline_with_options(
                RenderQuality::Exact,
                None,
                Duration::ZERO,
                "Run filters".into(),
            );
        }
    }

    pub(super) fn add_default_filter(&mut self, id: &str) {
        let id = if id == filter_forms::DEFORMED_SHAPE {
            if let Some(source) = self.outline.source_node_id() {
                self.outline.select_node(source);
            }
            "warp"
        } else {
            id
        };
        let needs_solid = matches!(
            id,
            "slice"
                | "clip"
                | "clip_box"
                | "clip_sphere"
                | "threshold"
                | "warp"
                | "warp_scalar"
                | "derivative"
                | "divergence"
                | "vorticity"
                | "q_criterion"
        );
        let input = if id == "streamlines" {
            if let Some((parent, ds)) = self.nearest_solid_velocity_input() {
                if let Some(parent_id) = parent {
                    self.outline.select_node(parent_id);
                }
                Some(ds)
            } else {
                None
            }
        } else if needs_solid {
            if let Some((parent, ds)) = self.nearest_solid_input() {
                if let Some(parent_id) = parent {
                    self.outline.select_node(parent_id);
                }
                Some(ds)
            } else {
                self.active_dataset.clone()
            }
        } else if id == "calculator" {
            let selected_ds = self.outline.input_for_new_filter().and_then(|node| {
                nearest_dataset(
                    &self.outline,
                    self.committed_outputs
                        .as_ref()
                        .map(|snapshot| snapshot.output.as_ref()),
                    self.active_dataset.as_ref(),
                    node,
                )
            });
            if selected_ds
                .as_deref()
                .is_some_and(has_surface_or_solid_cells)
            {
                selected_ds
            } else if let Some((parent, ds)) = self.nearest_solid_input() {
                if let Some(parent_id) = parent {
                    self.outline.select_node(parent_id);
                }
                Some(ds)
            } else {
                selected_ds.or_else(|| self.active_dataset.clone())
            }
        } else {
            self.outline
                .input_for_new_filter()
                .and_then(|node| {
                    nearest_dataset(
                        &self.outline,
                        self.committed_outputs
                            .as_ref()
                            .map(|snapshot| snapshot.output.as_ref()),
                        self.active_dataset.as_ref(),
                        node,
                    )
                })
                .or_else(|| self.active_dataset.clone())
        };
        let Some(operation) = default_operation(id, input.as_deref()) else {
            self.status_banner = Some((
                "Open a solid dataset with a three-component velocity field.".into(),
                true,
            ));
            return;
        };
        let next_field = produced_field(&operation, self.active_field.as_ref());
        match self.outline.add_filter(operation) {
            Ok(_) => {
                self.inspector_tab = InspectorTab::Parameters;
                self.rebuild_render_snapshot();
                self.run_filter_edit(next_field);
            }
            Err(error) => self.status_banner = Some((error.to_string(), true)),
        }
    }

    pub(super) fn record_outline(&self, project: &mut PreviewProject) {
        let Some(saved) = &self.workflow_project else {
            return;
        };
        for node in self.outline.nodes() {
            if !STANDARD_IDS.contains(&node.id.0) {
                continue;
            }
            match &node.operation {
                Operation::Slice {
                    field,
                    normal,
                    offset,
                } => {
                    let edited = SliceSpec {
                        field: field.clone(),
                        normal: *normal,
                        offset: *offset,
                    };
                    if edited != saved.slice && project.slice == saved.slice {
                        project.slice = edited;
                    }
                }
                Operation::Contour { field, value } => {
                    let edited = ContourSpec {
                        field: field.clone(),
                        isovalue: *value,
                    };
                    if edited != saved.contour && project.contour == saved.contour {
                        project.contour = edited;
                    }
                }
                Operation::Threshold {
                    field,
                    minimum,
                    maximum,
                } => {
                    let edited = ThresholdSpec {
                        field: field.clone(),
                        minimum: *minimum,
                        maximum: *maximum,
                    };
                    if edited != saved.threshold && project.threshold == saved.threshold {
                        project.threshold = edited;
                    }
                }
                Operation::Probe { point }
                    if *point != saved.probe_point && project.probe_point == saved.probe_point =>
                {
                    project.probe_point = *point;
                }
                _ => {}
            }
        }
    }

    pub(super) fn store_filters(&self, project: &mut PreviewProject) -> Result<(), String> {
        self.outline
            .saved_filters()
            .store(project)
            .map_err(|error| error.to_string())
    }

    pub(super) fn keep_added_filters(&self, project: &mut PreviewProject) -> Result<(), String> {
        self.record_outline(project);
        let mut chain = self.outline.saved_filters();
        if chain.removed.len() == STANDARD_IDS.count() {
            let standard = FilterChain::default();
            chain.removed = standard.removed;
            chain.hidden.extend(standard.hidden);
        }
        chain.store(project).map_err(|error| error.to_string())
    }

    pub(super) fn restore_outline(
        &mut self,
        project: &PreviewProject,
        generation: u64,
        revision: u64,
    ) {
        let graph = isogaze_core::workflow::build_workflow_graph(project, generation, revision);
        if let (Ok(graph), Ok(chain)) = (graph, FilterChain::of(project)) {
            self.outline.restore(&graph, &chain);
        }
    }

    pub(super) fn undeformed_outlines(&self) -> Vec<Arc<Dataset>> {
        let Some(committed) = &self.committed_outputs else {
            return Vec::new();
        };
        let shown: std::collections::BTreeSet<_> = self
            .outline
            .rows()
            .into_iter()
            .filter(|row| row.visible && matches!(row.node.operation, Operation::Warp(_)))
            .filter_map(|row| {
                committed.output.get(&row.node.id)?.dataset()?;
                let &parent = row.node.inputs.first()?;
                let committed_parent = self
                    .outline
                    .committed_revision()?
                    .nodes()
                    .iter()
                    .find(|node| node.id == row.node.id)?
                    .inputs
                    .first()?;
                (parent == *committed_parent).then_some(parent)
            })
            .collect();
        shown
            .into_iter()
            .filter_map(|id| self.undeformed.get(&id).cloned())
            .collect()
    }
}

pub(super) fn chosen_layers(
    outline: &PipelineOutline,
    source: &Arc<Dataset>,
    outputs: Option<&GraphOutputs>,
    field: Option<&(Association, String)>,
) -> Picture {
    let Some(outputs) = outputs else {
        return Picture {
            shown: Some(Arc::clone(source)),
            ..Picture::default()
        };
    };
    let rows = outline.rows();
    let waits_for_a_run = |id: NodeId| {
        rows.iter().any(|row| {
            row.visible
                && row.node.inputs.contains(&id)
                && replaces_input(&row.node.operation)
                && outputs
                    .get(&row.node.id)
                    .and_then(ExecutionOutput::dataset)
                    .is_none()
        })
    };
    let visible: Vec<(NodeId, Arc<Dataset>)> = rows
        .iter()
        .filter(|row| row.visible || waits_for_a_run(row.node.id))
        .filter_map(|row| {
            let dataset = if row.node.inputs.is_empty() {
                source
            } else {
                outputs.get(&row.node.id)?.dataset()?
            };
            Some((row.node.id, Arc::clone(dataset)))
        })
        .collect();
    let is_model = |(id, _): &&(NodeId, Arc<Dataset>)| {
        outputs
            .get(id)
            .is_none_or(|output| !belongs_to_the_main_picture(output))
    };
    let main = field
        .and_then(|(association, name)| {
            visible
                .iter()
                .filter(is_model)
                .find(|(_, dataset)| dataset.field(*association, name).is_some())
        })
        .or_else(|| visible.iter().find(is_model))
        .or_else(|| visible.first());
    let Some((base, shown)) = main.cloned() else {
        return Picture {
            shown: Some(Arc::new(without_cells(source))),
            ..Picture::default()
        };
    };
    let mut picture = Picture {
        shown: Some(shown),
        ..Picture::default()
    };
    for (id, dataset) in visible.into_iter().filter(|(id, _)| *id != base) {
        match outputs.get(&id) {
            Some(output)
                if belongs_to_the_main_picture(output) && outline.input_of(id) == Some(base) =>
            {
                picture.cuts.insert(id, output.clone());
            }
            _ => picture.layers.push((id, dataset)),
        }
    }
    picture
}

#[derive(Clone, Default)]
pub(super) struct Picture {
    pub(super) shown: Option<Arc<Dataset>>,
    pub(super) cuts: GraphOutputs,
    pub(super) layers: Vec<(NodeId, Arc<Dataset>)>,
}

fn belongs_to_the_main_picture(output: &ExecutionOutput) -> bool {
    match output {
        ExecutionOutput::Slice(_) | ExecutionOutput::Contour(_) => true,
        ExecutionOutput::Filtered(filtered) => filtered.filter == "streamlines",
        _ => false,
    }
}

fn without_cells(dataset: &Dataset) -> Dataset {
    Dataset {
        points: Vec::new().into(),
        cells: isogaze_core::CellBlock {
            types: Vec::new().into(),
            offsets: Vec::new().into(),
            connectivity: Vec::new().into(),
        },
        fields: Vec::new().into(),
        pieces_of: None,
        ..dataset.clone()
    }
}

pub(super) fn with_layers(
    mut snapshot: Arc<RenderSnapshot>,
    layers: Vec<(NodeId, Arc<Dataset>)>,
    opacities: &crate::render::Opacities,
) -> Arc<RenderSnapshot> {
    let mut colors = snapshot.color_transfer.clone();
    colors.range_mode = RangeMode::Custom;
    colors.custom_range = snapshot.color_domain.range;
    colors.log = snapshot.color_domain.log;
    let radius = f64::from(snapshot.radius);
    for (node, dataset) in layers {
        let opacity = opacities.nodes.get(&node).copied().unwrap_or(1.0);
        if opacity <= 0.0 {
            continue;
        }
        let field = snapshot
            .active_field
            .clone()
            .filter(|(association, name)| dataset.field(*association, name).is_some());
        let only_points = dataset.cells.types.iter().all(|kind| *kind == 1);
        let style = Style {
            paint: match field {
                Some((association, name)) => Paint::Field {
                    association,
                    name,
                    display: snapshot.vector_display,
                    colors: colors.clone(),
                },
                None => Paint::Solid(LAYER_COLOR),
            },
            lines: LineLook::Pixels(LINE_PIXELS),
            point_radius: only_points.then_some(radius * POINT_SIZE),
            opacity,
        };
        snapshot = Arc::clone(&snapshot)
            .with_layer(dataset, style)
            .unwrap_or(snapshot);
    }
    snapshot
}

fn warped_inputs(outline: &PipelineOutline, outputs: &GraphOutputs) -> Vec<Arc<Dataset>> {
    outline
        .rows()
        .iter()
        .filter(|row| row.visible && matches!(row.node.operation, Operation::Warp(_)))
        .filter(|row| outputs.contains_key(&row.node.id))
        .filter_map(|row| outputs.get(row.node.inputs.first()?)?.dataset())
        .cloned()
        .collect()
}

pub(super) fn outlines_before_warp(
    outline: &PipelineOutline,
    outputs: &GraphOutputs,
) -> Vec<Arc<Dataset>> {
    warped_inputs(outline, outputs)
        .iter()
        .filter_map(|input| {
            isogaze_core::operators::outline_dataset(input, crate::jobs::CREASE_DEGREES).ok()
        })
        .map(Arc::new)
        .collect()
}

pub(super) fn with_outlines(
    mut snapshot: Arc<RenderSnapshot>,
    outlines: Vec<Arc<Dataset>>,
) -> Arc<RenderSnapshot> {
    for outline in outlines {
        snapshot = Arc::clone(&snapshot)
            .with_layer(outline, Style::solid(OUTLINE_COLOR))
            .unwrap_or(snapshot);
    }
    snapshot
}

fn short_name(node: &Node) -> String {
    let name = node_summary(node);
    match name.char_indices().nth(40) {
        Some((end, _)) => format!("{}...", &name[..end]),
        None => name,
    }
}

impl DesktopTabViewer<'_> {
    pub(super) fn ui_filter_input(&mut self, ui: &mut egui::Ui, id: NodeId) {
        let Some(current) = self.outline.input_of(id) else {
            return;
        };
        let choices: Vec<(NodeId, String)> = self
            .outline
            .possible_inputs(id)
            .into_iter()
            .map(|node| (node.id, short_name(node)))
            .collect();
        let shown = choices
            .iter()
            .find(|(choice, _)| *choice == current)
            .map_or_else(|| "Missing".to_owned(), |(_, name)| name.clone());
        let mut chosen = current;
        ui.horizontal_wrapped(|ui| {
            let label = crate::design::field_label(
                ui,
                "Input:",
                egui::vec2(115.0, crate::design::Metrics::CONTROL),
            );
            egui::ComboBox::from_id_salt("filter_input")
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for (choice, name) in &choices {
                        ui.selectable_value(&mut chosen, *choice, name);
                    }
                })
                .response
                .labelled_by(label.id);
        });
        if chosen != current
            && let Err(error) = self.outline.set_input(id, chosen)
        {
            self.actions.hook_actions.push(HookAction::Notify {
                message: error.to_string(),
                is_error: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::execution::{FilterResult, Filtered};
    use isogaze_core::graph::{GraphRevision, Node};

    fn hex_cube_dataset(cell_type: u8, connectivity: Vec<u64>) -> Dataset {
        let points = vec![
            [0.0_f64, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let velocity: Vec<f32> = points.iter().flat_map(|_| [1.0_f32, 0.2, 0.0]).collect();
        let pressure: Vec<f32> = points.iter().map(|p| p[0] as f32).collect();
        let offsets = vec![connectivity.len() as u64];
        Dataset {
            schema_version: 1,
            source_generation: 1,
            mode_shape: None,
            points: points.into(),
            cells: isogaze_core::CellBlock {
                types: vec![cell_type].into(),
                offsets: offsets.into(),
                connectivity: connectivity.into(),
            },
            fields: vec![
                isogaze_core::Field {
                    name: "velocity_m_s".into(),
                    association: Association::Point,
                    components: 3,
                    values: isogaze_core::NumericBuffer::F32(velocity.into()),
                },
                isogaze_core::Field {
                    name: "pressure_pa".into(),
                    association: Association::Point,
                    components: 1,
                    values: isogaze_core::NumericBuffer::F32(pressure.into()),
                },
            ]
            .into(),
            pieces_of: None,
        }
    }

    fn solid_flow_dataset() -> Arc<Dataset> {
        Arc::new(hex_cube_dataset(12, vec![0, 1, 2, 3, 4, 5, 6, 7]))
    }

    fn surface_only_dataset() -> Dataset {
        hex_cube_dataset(5, vec![0, 1, 2])
    }

    fn line_only_dataset() -> Dataset {
        hex_cube_dataset(3, vec![0, 1])
    }

    fn app_with_solid_source() -> (DesktopApp, NodeId, Arc<Dataset>) {
        let mut app = DesktopApp::new_internal(
            DesktopConfig::default(),
            Box::new(crate::CoreWorkflowHooks::default()),
            false,
            "test".into(),
            false,
        );
        let ds = solid_flow_dataset();
        let source = NodeId(1);
        let graph = GraphRevision::build(
            1,
            vec![Node {
                id: source,
                inputs: vec![],
                operation: Operation::Source { generation: 1 },
            }],
        )
        .expect("graph");
        app.active_dataset = Some(Arc::clone(&ds));
        app.outline.restore(&graph, &FilterChain::default());
        app.outline.select_node(source);
        let mut outputs = GraphOutputs::new();
        outputs.insert(source, ExecutionOutput::Source(Arc::clone(&ds)));
        app.committed_outputs = Some(PublishedSnapshot {
            revision: 1,
            graph_signature: 1,
            output: Arc::new(outputs),
        });
        (app, source, ds)
    }

    fn record_output(app: &mut DesktopApp, node_id: NodeId, output: ExecutionOutput) {
        let mut outputs = app
            .committed_outputs
            .as_ref()
            .map(|snap| (*snap.output).clone())
            .unwrap_or_default();
        outputs.insert(node_id, output);
        app.committed_outputs = Some(PublishedSnapshot {
            revision: 2,
            graph_signature: 2,
            output: Arc::new(outputs),
        });
    }

    fn filtered_output(filter: &'static str, dataset: Dataset) -> ExecutionOutput {
        ExecutionOutput::Filtered(Filtered::new((
            FilterResult {
                filter,
                measures: vec![],
            },
            dataset,
        )))
    }

    fn add_filter_without_job(app: &mut DesktopApp, id: &str) -> NodeId {
        let id = if id == filter_forms::DEFORMED_SHAPE {
            if let Some(source) = app.outline.source_node_id() {
                app.outline.select_node(source);
            }
            "warp"
        } else {
            id
        };
        let needs_solid = matches!(
            id,
            "slice"
                | "clip"
                | "clip_box"
                | "clip_sphere"
                | "threshold"
                | "warp"
                | "warp_scalar"
                | "derivative"
                | "divergence"
                | "vorticity"
                | "q_criterion"
        );
        let input = if id == "streamlines" {
            let (parent, ds) = app.nearest_solid_velocity_input().expect("solid velocity");
            if let Some(parent_id) = parent {
                app.outline.select_node(parent_id);
            }
            Some(ds)
        } else if needs_solid {
            let (parent, ds) = app.nearest_solid_input().expect("solid input");
            if let Some(parent_id) = parent {
                app.outline.select_node(parent_id);
            }
            Some(ds)
        } else {
            app.active_dataset.clone()
        };
        let op = default_operation(id, input.as_deref()).expect("operation");
        let next_field = produced_field(&op, app.active_field.as_ref());
        let added = app.outline.add_filter(op).expect("add filter");
        if let Some(field) = next_field {
            app.active_field = Some(field);
        }
        added
    }

    #[test]
    fn filter_pairs_pick_nearest_solid_input_and_keep_streamlines_visible() {
        let (mut app, source, ds) = app_with_solid_source();
        let stream = add_filter_without_job(&mut app, "streamlines");
        record_output(
            &mut app,
            stream,
            filtered_output("streamlines", line_only_dataset()),
        );
        let clip_after_stream = add_filter_without_job(&mut app, "clip");
        assert_eq!(app.outline.input_of(clip_after_stream), Some(source));
        assert!(app.outline.is_visible(stream));
        assert!(app.outline.is_visible(clip_after_stream));
        assert!(!app.outline.is_visible(source));

        let (mut app, source, _) = app_with_solid_source();
        let slice = add_filter_without_job(&mut app, "slice");
        record_output(
            &mut app,
            slice,
            filtered_output("slice", surface_only_dataset()),
        );
        let clip_after_slice = add_filter_without_job(&mut app, "clip");
        assert_eq!(app.outline.input_of(clip_after_slice), Some(source));

        let (mut app, _source, _) = app_with_solid_source();
        let clip = add_filter_without_job(&mut app, "clip");
        record_output(&mut app, clip, filtered_output("clip", (*ds).clone()));
        let stream_after_clip = add_filter_without_job(&mut app, "streamlines");
        assert_eq!(app.outline.input_of(stream_after_clip), Some(clip));
        app.outline.select_node(clip);
        let slice_after_clip = add_filter_without_job(&mut app, "slice");
        assert_eq!(app.outline.input_of(slice_after_clip), Some(clip));

        let (mut app, _source, _) = app_with_solid_source();
        let warp = add_filter_without_job(&mut app, filter_forms::DEFORMED_SHAPE);
        record_output(&mut app, warp, filtered_output("warp", (*ds).clone()));
        let clip_after_warp = add_filter_without_job(&mut app, "clip");
        assert_eq!(app.outline.input_of(clip_after_warp), Some(warp));

        let (mut app, source, _) = app_with_solid_source();
        let contour = add_filter_without_job(&mut app, "contour");
        record_output(
            &mut app,
            contour,
            filtered_output("contour", surface_only_dataset()),
        );
        let clip_after_contour = add_filter_without_job(&mut app, "clip");
        assert_eq!(app.outline.input_of(clip_after_contour), Some(source));
    }

    #[test]
    fn new_field_filters_select_their_produced_field() {
        let (mut app, _source, _ds) = app_with_solid_source();
        let _vort = add_filter_without_job(&mut app, "vorticity");
        assert_eq!(
            app.active_field,
            Some((Association::Point, "velocity_m_s_vorticity".into()))
        );
        let _div = add_filter_without_job(&mut app, "divergence");
        assert_eq!(
            app.active_field,
            Some((Association::Point, "velocity_m_s_divergence".into()))
        );
        let _q = add_filter_without_job(&mut app, "q_criterion");
        assert_eq!(
            app.active_field,
            Some((Association::Point, "velocity_m_s_q_criterion".into()))
        );
    }

    #[test]
    fn calculator_after_streamlines_uses_solid_input_and_quadratic_solids_are_recognized() {
        let mut quad_tet = hex_cube_dataset(24, vec![0, 1, 2, 3, 4, 5, 6, 7]);
        assert!(has_solid_cells(&quad_tet));
        quad_tet.cells.types = vec![29].into();
        assert!(has_solid_cells(&quad_tet));
        let (mut app, source, _) = app_with_solid_source();
        let stream = add_filter_without_job(&mut app, "streamlines");
        record_output(
            &mut app,
            stream,
            filtered_output("streamlines", line_only_dataset()),
        );
        app.outline.select_node(stream);
        app.add_default_filter("calculator");
        let calc = app.outline.selected_node().expect("calculator selected");
        assert_eq!(app.outline.input_of(calc), Some(source));
        assert!(app.outline.is_visible(stream));
    }

    #[test]
    fn extra_layers_use_the_scale_that_the_model_could_use() {
        let mut app = crate::app::inside::tests::opened("f-cube.vtu");
        let dataset = app.active_dataset.clone().unwrap();
        app.active_field = Some((Association::Point, "speed".into()));
        let values = |from: f64| {
            let count = dataset.points.len();
            let mut copy = (*dataset).clone();
            let mut fields = copy.fields.to_vec();
            fields.push(isogaze_core::Field {
                name: "speed".into(),
                association: Association::Point,
                components: 1,
                values: isogaze_core::NumericBuffer::F64(
                    (0..count).map(|index| from + index as f64).collect(),
                ),
            });
            copy.fields = fields.into();
            Arc::new(copy)
        };
        let mut colors = ColorTransfer::default();
        colors.range_mode = RangeMode::Custom;
        colors.custom_range = [1.0, 100.0];
        let mut build = |log: bool| {
            colors.log = log;
            let snapshot = RenderSnapshot::build(
                values(0.0),
                None,
                1,
                RenderQuality::Exact,
                app.active_field.clone(),
                VectorDisplay::Magnitude,
                colors.clone(),
                false,
            );
            assert!(!snapshot.color_domain.log);
            let layers = vec![(NodeId(9), values(2.0))];
            let snapshot = with_layers(snapshot, layers, &crate::render::Opacities::default());
            snapshot
                .triangles
                .iter()
                .map(|triangle| triangle.color)
                .collect::<Vec<_>>()
        };
        assert_eq!(build(true), build(false));
    }

    #[test]
    fn a_component_that_the_new_field_lacks_falls_back_to_the_magnitude() {
        let mut app = crate::app::inside::tests::opened("f-cube.vtu");
        let mut dataset = (**app.active_dataset.as_ref().unwrap()).clone();
        let mut fields = dataset.fields.to_vec();
        fields.push(isogaze_core::Field {
            name: "uv".into(),
            association: Association::Point,
            components: 2,
            values: isogaze_core::NumericBuffer::F64(vec![3.0; 2 * dataset.points.len()].into()),
        });
        dataset.fields = fields.into();
        app.active_dataset = Some(Arc::new(dataset));
        app.committed_outputs = None;
        app.active_field = Some((Association::Point, "uv".into()));
        app.vector_display = VectorDisplay::Z;
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert_eq!(app.vector_display, VectorDisplay::Magnitude);
        let snapshot = app.render_snapshot.as_ref().unwrap();
        let expected = 18.0_f64.sqrt();
        assert!((snapshot.color_domain.range[0] - expected).abs() < 1e-12);
    }

    fn open_and_discard(app: &mut DesktopApp, fixture: &str) {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/phase-02")
            .join(fixture);
        assert!(app.load_source(path, Duration::ZERO, None));
        crate::app::tests::wait_desktop_idle(app, 20);
        if app.session.question.is_some() {
            app.answer(UnsavedChoice::Discard);
            app.poll_job_events();
            crate::app::tests::wait_desktop_idle(app, 20);
        }
    }

    #[test]
    fn filter_opacities_end_with_their_filter_and_with_their_file() {
        use crate::app::{inside::tests::opened, tests::wait_desktop_idle};
        let mut app = opened("f-cube.vtu");
        app.add_default_filter("slice");
        wait_desktop_idle(&mut app, 20);
        let slice = app.outline.selected_node().unwrap();
        app.inside.opacities.nodes.insert(slice, 0.0);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert_eq!(app.inside.opacities.nodes.get(&slice), Some(&0.0));
        open_and_discard(&mut app, "f-mesh.vtu");
        assert!(app.inside.opacities.nodes.is_empty());
        app.add_default_filter("slice");
        wait_desktop_idle(&mut app, 20);
        let slice = app.outline.selected_node().unwrap();
        app.inside.opacities.nodes.insert(slice, 0.0);
        app.outline.remove_node(slice).unwrap();
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        app.run_pipeline_with_options(RenderQuality::Exact, None, Duration::ZERO, "removed".into());
        wait_desktop_idle(&mut app, 20);
        assert!(app.inside.opacities.nodes.is_empty());
    }

    #[test]
    fn restored_opacities_wait_for_the_filters_of_their_project() {
        use crate::app::{inside::tests::opened, tests::wait_desktop_idle};
        let mut app = opened("f-cube.vtu");
        let later = NodeId(41);
        app.inside.opacities.nodes.insert(later, 0.25);
        app.rebuild_render_snapshot();
        app.wait_for_the_picture();
        assert_eq!(app.inside.opacities.nodes.get(&later), Some(&0.25));
        app.add_default_filter("slice");
        wait_desktop_idle(&mut app, 20);
        assert!(app.inside.opacities.nodes.is_empty());
    }

    #[test]
    fn a_field_waiting_for_a_stopped_run_does_not_replace_the_users_choice() {
        use crate::app::{inside::tests::opened, tests::wait_desktop_idle};
        let chosen = Some((Association::Point, "grad_pressure".to_owned()));
        for ends in ["cancel", "pick", "load"] {
            let mut app = opened("f-cube.vtu");
            app.add_default_filter("vorticity");
            assert!(app.pending_field.is_some(), "{ends}");
            match ends {
                "cancel" => {
                    assert!(app.jobs.request_cancel());
                    wait_desktop_idle(&mut app, 20);
                }
                "load" => {
                    open_and_discard(&mut app, "f-cube.vtu");
                    assert!(app.pending_field.is_none());
                }
                _ => {}
            }
            app.active_field.clone_from(&chosen);
            app.rebuild_render_snapshot();
            app.wait_for_the_picture();
            wait_desktop_idle(&mut app, 20);
            app.run_pipeline_with_options(
                RenderQuality::Exact,
                None,
                Duration::ZERO,
                "again".into(),
            );
            wait_desktop_idle(&mut app, 20);
            assert_eq!(app.active_field, chosen, "{ends}");
        }
        let mut app = opened("f-cube.vtu");
        app.add_default_filter("derivative");
        wait_desktop_idle(&mut app, 20);
        let made = app.active_field.clone().unwrap().1;
        assert!(made.contains("gradient"), "{made}");
    }
}

#[cfg(test)]
mod history_and_derivative_tests {
    use super::*;
    use crate::app::{inside::tests::opened, tests::wait_desktop_idle};
    use isogaze_core::operators::DerivativeKind;

    #[test]
    fn undo_and_redo_run_the_changed_chain_and_keep_the_source_ready() {
        let mut app = opened("f-cube.vtu");
        let source = app.outline.source_node_id().unwrap();
        let cells = |app: &DesktopApp| {
            app.render_snapshot
                .as_ref()
                .unwrap()
                .dataset
                .cells
                .types
                .len()
        };
        let original = cells(&app);
        assert_eq!(app.outline.node_status(source), NodeStatus::Committed);

        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 10);
        let clipped = cells(&app);
        let clip = app.outline.selected_node().unwrap();
        assert_ne!(original, clipped);
        assert!(!app.outline.is_draft_dirty());
        assert_eq!(app.outline.node_status(clip), NodeStatus::Committed);

        app.perform_undo();
        assert!(app.outline.is_running());
        assert_eq!(app.outline.node_status(source), NodeStatus::Committed);
        wait_desktop_idle(&mut app, 10);
        assert_eq!(cells(&app), original);
        assert!(!app.outline.is_draft_dirty());
        assert_eq!(app.outline.nodes().len(), 1);

        app.perform_redo();
        assert!(app.outline.is_running());
        assert_eq!(app.outline.node_status(source), NodeStatus::Committed);
        wait_desktop_idle(&mut app, 10);
        assert_eq!(cells(&app), clipped);
        assert!(!app.outline.is_draft_dirty());
        assert_eq!(app.outline.node_status(clip), NodeStatus::Committed);
        assert_eq!(app.outline.selected_node(), Some(clip));
    }

    #[test]
    fn every_velocity_derivative_becomes_the_colored_field_even_with_another_model_branch() {
        let mut app = opened("f-cube.vtu");
        let mut mesh = app.active_dataset.as_deref().unwrap().clone();
        let values = mesh
            .points
            .iter()
            .flat_map(|&[x, y, z]| [2.0 * x + 3.0 * y, -x + y, 0.5 * z])
            .collect::<Vec<_>>();
        let mut fields = mesh.fields.to_vec();
        fields.push(isogaze_core::Field {
            name: "velocity_m_s".into(),
            association: Association::Point,
            components: 3,
            values: isogaze_core::NumericBuffer::F64(values.into()),
        });
        mesh.fields = fields.into();
        app.active_dataset = Some(Arc::new(mesh));
        app.add_default_filter("clip");
        wait_desktop_idle(&mut app, 10);

        app.outline
            .select_node(app.outline.source_node_id().unwrap());
        app.vector_display = VectorDisplay::Y;
        app.add_default_filter("derivative");
        wait_desktop_idle(&mut app, 10);

        for (quantity, field_name, label, units, size, expected) in [
            (
                DerivativeKind::Gradient,
                "velocity_m_s_gradient",
                "Gradient",
                "Velocity gradient (1/s)",
                9,
                15.25_f64.sqrt(),
            ),
            (
                DerivativeKind::Vorticity,
                "velocity_m_s_vorticity",
                "Vorticity",
                "Vorticity (1/s)",
                3,
                4.0,
            ),
            (
                DerivativeKind::Divergence,
                "velocity_m_s_divergence",
                "Divergence",
                "Divergence (1/s)",
                1,
                3.5,
            ),
            (
                DerivativeKind::QCriterion,
                "velocity_m_s_q_criterion",
                "Q-criterion",
                "Q-criterion (1/s²)",
                1,
                0.375,
            ),
        ] {
            let mut edited = app.outline.selected_node_ref().unwrap().clone();
            let Operation::Derivative(derivative) = &mut edited.operation else {
                panic!("Derivative was not selected");
            };
            if derivative.quantity != quantity {
                derivative.quantity = quantity;
                let field = update_filter_settings(&mut app.outline, edited);
                app.run_filter_edit(field);
                wait_desktop_idle(&mut app, 10);
            }
            let snapshot = app.render_snapshot.as_ref().unwrap();
            let stats = snapshot.field_stats.as_ref().unwrap();
            assert_eq!(stats.field_name, field_name);
            assert_eq!(stats.components, size);
            assert_eq!(snapshot.vector_display, VectorDisplay::Magnitude);
            assert!(
                (stats.min - expected).abs() < 1e-9,
                "{label}: {} vs {expected}",
                stats.min
            );
            assert!((stats.max - expected).abs() < 1e-9);
            assert_eq!(wording::field_display_name(field_name), units);
            let chosen = app.outline.selected_node_ref().unwrap();
            assert_eq!(
                wording::clean_node_label(chosen, app.outline.nodes(), None),
                label
            );
            assert_eq!(app.outline.node_status(chosen.id), NodeStatus::Committed);
        }
    }
}
