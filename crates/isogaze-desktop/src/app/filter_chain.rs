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

impl DesktopApp {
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
                && ds
                    .cells
                    .types
                    .iter()
                    .any(|kind| matches!(kind, 10 | 12..=14))
            {
                return Some((Some(node_id), ds));
            }
            current = self.outline.input_of(node_id);
        }
        let ds = self.active_dataset.as_ref()?;
        if streamlines::velocity_field(ds).is_some()
            && ds
                .cells
                .types
                .iter()
                .any(|kind| matches!(kind, 10 | 12..=14))
        {
            Some((self.outline.source_node_id(), Arc::clone(ds)))
        } else {
            None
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
        let input = if id == "streamlines" {
            if let Some((parent, ds)) = self.nearest_solid_velocity_input() {
                if let Some(parent_id) = parent {
                    self.outline.select_node(parent_id);
                }
                Some(ds)
            } else {
                None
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
        match self.outline.add_filter(operation) {
            Ok(_) => {
                self.inspector_tab = InspectorTab::Parameters;
                self.rebuild_render_snapshot();
                if self.active_dataset.is_some() {
                    self.run_pipeline_with_options(
                        RenderQuality::Exact,
                        None,
                        Duration::ZERO,
                        format!("Run {id}"),
                    );
                }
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
    let main = visible.iter().find(is_model).or_else(|| visible.first());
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

#[derive(Default)]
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

pub(super) fn mirrored_outputs(dataset: Arc<Dataset>, outputs: &WorkflowOutputs) -> GraphOutputs {
    let mut mirrored = outputs.filters.clone();
    mirrored.extend([
        (NodeId(1), ExecutionOutput::Source(dataset)),
        (NodeId(2), ExecutionOutput::Surface(outputs.surface.clone())),
        (NodeId(3), ExecutionOutput::Slice(outputs.slice.clone())),
        (NodeId(4), ExecutionOutput::Contour(outputs.contour.clone())),
        (
            NodeId(5),
            ExecutionOutput::Threshold(outputs.threshold.clone()),
        ),
        (NodeId(6), ExecutionOutput::Probe(outputs.probe.clone())),
    ]);
    mirrored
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
