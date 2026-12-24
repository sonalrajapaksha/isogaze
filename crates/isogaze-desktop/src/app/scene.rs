use super::*;
use crate::graph_room::too_little_memory;
use crate::render::{
    Opacities, OpacityCurve, OutlineCache, SnapshotRequest, VolumeGrid, VolumeRequest,
};
use crate::render::{TimeStep, whole_range};
use isogaze_core::{
    admission::ProductBudgets,
    execution::{
        AdmittedExecution, ExecutionError, estimate_filter_bytes, execute_graph_partial_admitted,
    },
    graph::CancellationToken,
    resources::ResourceError,
};

#[derive(Clone)]
pub(super) struct SceneLook {
    pub(super) outline: PipelineOutline,
    pub(super) colors: ColorTransfer,
    committed: Option<Vec<Node>>,
    revision: u64,
    quality: RenderQuality,
    pub(super) field: Option<(Association, String)>,
    pub(super) display: VectorDisplay,
    shows_glyphs: bool,
    cut_open: bool,
    contours_inside: bool,
    streamlines_inside: bool,
    pub(super) opacities: Opacities,
    volume: Option<(usize, OpacityCurve)>,
}

#[derive(Clone, PartialEq)]
pub(super) struct FiltersShown {
    nodes: Vec<Node>,
    visible: Vec<NodeId>,
}

impl DesktopApp {
    pub(super) fn scene_look(&self) -> SceneLook {
        SceneLook {
            outline: self.outline.clone(),
            committed: self
                .committed_outputs
                .as_ref()
                .and_then(|_| self.outline.committed_revision())
                .map(|graph| graph.nodes().to_vec()),
            colors: self.colormap.clone(),
            revision: self
                .committed_outputs
                .as_ref()
                .map_or(0, |committed| committed.revision),
            quality: self.committed_quality,
            field: self.active_field.clone(),
            display: self.vector_display,
            shows_glyphs: self.show_velocity_glyphs,
            cut_open: self.cut_open,
            contours_inside: self.contours_inside,
            streamlines_inside: self.streamlines_inside,
            opacities: self.inside.opacities.clone(),
            volume: self
                .inside
                .shows_volume
                .then(|| (self.inside.samples, self.inside.curve.clone())),
        }
    }
}

impl SceneLook {
    pub(super) fn build(
        &self,
        source: &Arc<Dataset>,
        chosen: filter_chain::Picture,
        flow: Option<Dataset>,
        outlines: &mut OutlineCache,
        is_rough: bool,
        cancellation: &CancellationToken,
    ) -> Option<Arc<RenderSnapshot>> {
        let filter_chain::Picture {
            shown: Some(mesh),
            cuts,
            layers,
        } = chosen
        else {
            return None;
        };
        let display = if self
            .field
            .as_ref()
            .and_then(|(association, name)| mesh.field(*association, name))
            .is_some_and(|field| field.components > 3)
        {
            VectorDisplay::Magnitude
        } else {
            self.display
        };
        let mut snapshot = SnapshotRequest {
            frame: dataset_bounds(source),
            dataset: mesh,
            outputs: Some(&cuts),
            project_revision: self.revision,
            quality: self.quality,
            active_field: self.field.clone(),
            vector_display: display,
            color_transfer: self.colors.clone(),
            show_velocity_glyphs: self.shows_glyphs,
            is_rough,
        }
        .build(cancellation)?
        .with_opacities(self.opacities.clone());
        if self.cut_open {
            snapshot = snapshot.cut_open(&cuts);
        }
        if self.contours_inside {
            snapshot = snapshot.show_contours(&cuts, outlines);
        }
        snapshot = snapshot.show_streamlines(&cuts, outlines, self.streamlines_inside);
        snapshot = filter_chain::with_layers(snapshot, layers, &self.opacities);
        if let Some(geometry) = flow {
            let is_cut = self.cut_open
                && cuts.values().any(
                    |output| matches!(output, ExecutionOutput::Slice(slice) if !slice.is_empty()),
                );
            snapshot = snapshot.with_temporal_flow(
                Arc::new(geometry),
                outlines,
                self.streamlines_inside && !is_cut,
            );
        }
        Some(snapshot)
    }

    pub(super) fn filters_shown(&self) -> FiltersShown {
        FiltersShown {
            nodes: self
                .committed
                .iter()
                .flatten()
                .filter(|node| !matches!(node.operation, Operation::Source { .. }))
                .cloned()
                .collect(),
            visible: self
                .outline
                .rows()
                .iter()
                .filter(|row| row.visible)
                .map(|row| row.node.id)
                .collect(),
        }
    }

    fn run_step(
        &self,
        source: &Arc<Dataset>,
        budgets: &ProductBudgets,
        cancellation: &CancellationToken,
    ) -> Result<Option<AdmittedExecution>, String> {
        let Some(mut nodes) = self.committed.clone() else {
            return Ok(None);
        };
        for node in &mut nodes {
            if let Operation::Source { generation } = &mut node.operation {
                *generation = source.source_generation;
            }
        }
        let graph = isogaze_core::graph::GraphRevision::build(self.revision, nodes)
            .map_err(|error| error.to_string())?;
        let needed = estimate_filter_bytes(&graph, source);
        execute_graph_partial_admitted(
            &graph,
            Arc::clone(source),
            graph.revision,
            cancellation,
            budgets.budget(),
            needed,
        )
        .map(Some)
        .map_err(|error| match error {
            ExecutionError::Resource(ResourceError::TooLarge | ResourceError::Busy) => {
                too_little_memory(&graph, needed, budgets.budget().available().memory)
            }
            error => error.to_string(),
        })
    }

    pub(super) fn whole_range(
        &self,
        steps: &[TimeStep],
        association: Association,
        name: &str,
        budgets: &ProductBudgets,
        cancellation: &CancellationToken,
    ) -> Result<Option<[f64; 2]>, String> {
        let field = (association, name.to_owned());
        let mut range: Option<[f64; 2]> = None;
        for (index, (time, source)) in steps.iter().enumerate() {
            if cancellation.is_cancelled() {
                return Err("The color range was stopped".into());
            }
            let run = self.run_step(source, budgets, cancellation)?;
            let outputs = run.as_ref().map(|run| &run.outputs);
            let chosen = filter_chain::chosen_layers(&self.outline, source, outputs, Some(&field));
            let Some(mesh) = chosen.shown else { continue };
            if index == 0 && Arc::ptr_eq(&mesh, source) {
                return Ok(whole_range(steps, association, name, self.display));
            }
            let step = whole_range(&[(*time, mesh)], association, name, self.display);
            range = match (range, step) {
                (Some([low, high]), Some([least, most])) => Some([low.min(least), high.max(most)]),
                (known, step) => known.or(step),
            };
        }
        Ok(range)
    }

    pub(super) fn build_step(
        &self,
        source: &Arc<Dataset>,
        budgets: &ProductBudgets,
        cancellation: &CancellationToken,
    ) -> Result<Arc<RenderSnapshot>, String> {
        let run = self.run_step(source, budgets, cancellation)?;
        let outputs = run.as_ref().map(|run| &run.outputs);
        let chosen =
            filter_chain::chosen_layers(&self.outline, source, outputs, self.field.as_ref());
        let mut outlines = OutlineCache::default();
        let mut snapshot = self
            .build(source, chosen, None, &mut outlines, false, cancellation)
            .ok_or("There is nothing to show at this time step")?;
        if let Some(outputs) = outputs {
            let before = filter_chain::outlines_before_warp(&self.outline, outputs);
            snapshot = filter_chain::with_outlines(snapshot, before);
        }
        if self.opacities.source == 0.0 {
            snapshot = snapshot.with_model_outline(&mut outlines);
        }
        if let Some((samples, curve)) = &self.volume
            && let Some((association, name)) = snapshot.active_field.clone()
        {
            let request = VolumeRequest {
                association,
                name,
                display: self.display,
                samples: *samples,
            };
            let grid = VolumeGrid::resample(&snapshot.dataset, &request, cancellation)
                .map_err(|error| error.to_string())?;
            snapshot = snapshot.with_volume(Arc::new(grid), curve);
        }
        Ok(snapshot)
    }

    pub(super) fn volume_bytes(&self) -> u64 {
        self.volume.as_ref().map_or(0, |(samples, _)| {
            VolumeRequest {
                association: Association::Point,
                name: String::new(),
                display: self.display,
                samples: *samples,
            }
            .most_bytes()
        })
    }
}
