use super::*;
use crate::render::{Opacities, OpacityCurve, OutlineCache, VolumeGrid, VolumeRequest};
use isogaze_core::graph::CancellationToken;

#[derive(Clone)]
pub(super) struct SceneLook {
    pub(super) outline: PipelineOutline,
    pub(super) colors: ColorTransfer,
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

impl DesktopApp {
    pub(super) fn scene_look(&self) -> SceneLook {
        SceneLook {
            outline: self.outline.clone(),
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
        let mut snapshot = RenderSnapshot::build_in_frame(
            dataset_bounds(source),
            mesh,
            Some(&cuts),
            self.revision,
            self.quality,
            self.field.clone(),
            display,
            self.colors.clone(),
            self.shows_glyphs,
        )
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

    pub(super) fn build_step(
        &self,
        source: &Arc<Dataset>,
        cancellation: &CancellationToken,
    ) -> Result<Arc<RenderSnapshot>, String> {
        let mut outline = self.outline.clone();
        outline.sync_source_generation(source.source_generation);
        let graph = outline
            .build_next_revision_after(self.revision)
            .map_err(|error| error.to_string())?;
        let outputs = isogaze_core::execution::execute_graph(
            &graph,
            Arc::clone(source),
            graph.revision,
            cancellation,
        )
        .map_err(|error| error.to_string())?;
        let chosen =
            filter_chain::chosen_layers(&self.outline, source, Some(&outputs), self.field.as_ref());
        let mut outlines = OutlineCache::default();
        let mut snapshot = self
            .build(source, chosen, None, &mut outlines)
            .ok_or("There is nothing to show at this time step")?;
        let before = filter_chain::outlines_before_warp(&self.outline, &outputs);
        snapshot = filter_chain::with_outlines(snapshot, before);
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
