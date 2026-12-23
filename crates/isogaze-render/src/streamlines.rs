use std::sync::Arc;

use isogaze_core::{Association, Dataset, execution::ExecutionOutput, publication::GraphOutputs};

use super::{
    EdgeKind, ONE_PIXEL, OutlineCache, RenderEdge, RenderSegment, RenderSnapshot,
    contour::MODEL_OUTLINE, evaluate_tuple_scalar, is_solid,
};

pub(crate) const FLOW_COLOR: [u8; 3] = [238, 170, 44];

impl RenderSnapshot {
    pub fn show_streamlines(
        self: Arc<Self>,
        outputs: &GraphOutputs,
        outline: &mut OutlineCache,
        see_inside: bool,
    ) -> Arc<Self> {
        let traces: Vec<_> = outputs
            .values()
            .filter_map(|output| match output {
                ExecutionOutput::Filtered(filtered)
                    if filtered.filter == "streamlines"
                        && !filtered.dataset.cells.types.is_empty() =>
                {
                    Some(&filtered.dataset)
                }
                _ => None,
            })
            .collect();
        if traces.is_empty() {
            return self;
        }
        let mut snapshot = Arc::unwrap_or_clone(self);
        let previous_segments = snapshot.overlay_edges.len();
        let previous_vertices = snapshot.vertices.len();
        let previous_edges = snapshot.edges.len();
        let is_cut = outputs
            .values()
            .any(|output| matches!(output, ExecutionOutput::Slice(slice) if !slice.is_empty()))
            && snapshot
                .overlay_edges
                .iter()
                .all(|segment| segment.color != super::SLICE_OUTLINE);
        if see_inside && !is_cut {
            snapshot.hide_flow_skin(outline);
        }
        for trace in traces {
            snapshot.collect_streamlines(trace);
        }
        snapshot.estimated_bytes += (snapshot.overlay_edges.len() - previous_segments)
            * size_of::<RenderSegment>()
            + (snapshot.vertices.len() - previous_vertices) * size_of::<[f32; 3]>()
            + (snapshot.edges.len() - previous_edges) * size_of::<RenderEdge>();
        Arc::new(snapshot)
    }

    pub fn with_temporal_flow(
        self: Arc<Self>,
        geometry: Arc<Dataset>,
        outline: &mut OutlineCache,
        see_inside: bool,
    ) -> Arc<Self> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        if see_inside {
            snapshot.hide_flow_skin(outline);
        }
        let mut style = crate::Style::solid(FLOW_COLOR);
        style.lines = crate::LineLook::Pixels(2.0);
        Arc::new(snapshot)
            .with_layer(geometry, style)
            .expect("temporal flow uses a valid solid style")
    }

    fn hide_flow_skin(&mut self, outline: &mut OutlineCache) {
        if !self.hides_skin {
            let source_cells = &self.dataset.cells.types;
            let solid = |cell: u64| {
                source_cells
                    .get(cell as usize)
                    .is_some_and(|kind| is_solid(*kind))
            };
            let end_of_base = self.first_contour_triangle;
            let mut index = 0;
            let mut kept_base = 0;
            self.triangles.retain(|triangle| {
                let base = index < end_of_base;
                index += 1;
                let keep = !base || triangle.layer != 0 || !solid(triangle.source_cell_id);
                kept_base += usize::from(base && keep);
                keep
            });
            self.points
                .retain(|point| point.layer != 0 || !solid(point.source_cell_id));
            self.first_contour_triangle = kept_base;
            self.hides_skin = true;
            let origin = self.origin_f64;
            for edge in outline.of(&self.dataset) {
                let [a, b] = edge.map(|id| relative(self.dataset.points[id as usize], origin));
                self.overlay_edges.push(RenderSegment {
                    a,
                    b,
                    color: MODEL_OUTLINE,
                });
            }
        }
    }

    fn collect_streamlines(&mut self, trace: &Dataset) {
        let field = self
            .active_field
            .as_ref()
            .and_then(|(association, name)| trace.field(*association, name));
        let mut start = 0;
        for (cell, (&end, &kind)) in trace
            .cells
            .offsets
            .iter()
            .zip(trace.cells.types.iter())
            .enumerate()
        {
            let end = end as usize;
            let vertices = &trace.cells.connectivity[start..end];
            start = end;
            if !matches!(kind, 3 | 4) {
                continue;
            }
            let start_vertex = self.vertices.len() as u32;
            self.vertices.extend(
                vertices
                    .iter()
                    .map(|&point| relative(trace.points[point as usize], self.origin_f64)),
            );
            for (edge, pair) in vertices.windows(2).enumerate() {
                let a = pair[0] as usize;
                let b = pair[1] as usize;
                let color = field.map_or([240, 190, 84], |field| {
                    let scalar = |index| evaluate_tuple_scalar(field, index, self.vector_display);
                    let value = match field.association {
                        Association::Cell => scalar(cell),
                        Association::Point => scalar(a).midpoint(scalar(b)),
                    };
                    self.scalar_color(value)
                });
                let left = start_vertex + edge as u32;
                self.edges.push(RenderEdge {
                    vertices: [left, left + 1],
                    kind: EdgeKind::Line,
                    width: 2 * ONE_PIXEL,
                    opacity: u8::MAX,
                    color,
                });
            }
        }
    }
}

fn relative(point: [f64; 3], origin: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (point[i] - origin[i]) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Camera, ColorMap, Framebuffer, RenderQuality, RepresentationMode, VectorDisplay,
        render_snapshot,
    };
    use isogaze_core::{CellBlock, synthetic::unit_cube_pressure};

    #[test]
    fn temporal_geometry_renders_on_the_model_outline() {
        let model = Arc::new(unit_cube_pressure(1).unwrap());
        let snapshot = RenderSnapshot::build(
            model,
            None,
            1,
            RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        );
        let path = Arc::new(
            Dataset::new(
                1,
                vec![[0.2, 0.5, 0.5], [0.8, 0.5, 0.5]],
                CellBlock {
                    types: vec![4, 1].into(),
                    offsets: vec![2, 3].into(),
                    connectivity: vec![0, 1, 1].into(),
                },
                Vec::new(),
            )
            .unwrap(),
        );
        let snapshot = snapshot.with_temporal_flow(path, &mut OutlineCache::default(), true);
        assert!(snapshot.hides_skin);
        assert_eq!(snapshot.layers.len(), 1);
        let mut framebuffer = Framebuffer::new(160, 120);
        render_snapshot(
            &snapshot,
            &Camera::default(),
            RepresentationMode::Surface,
            &mut framebuffer,
        );
        assert!(
            framebuffer
                .rgb
                .chunks_exact(3)
                .any(|pixel| pixel == [238, 170, 44])
        );
    }
}
