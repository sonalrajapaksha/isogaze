use std::sync::Arc;

use isogaze_core::{Association, Dataset, execution::ExecutionOutput, publication::GraphOutputs};

use super::{
    OutlineCache, RenderSegment, RenderSnapshot, contour::MODEL_OUTLINE, evaluate_tuple_scalar,
    is_solid,
};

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
        let is_cut = outputs
            .values()
            .any(|output| matches!(output, ExecutionOutput::Slice(slice) if !slice.is_empty()))
            && snapshot
                .overlay_edges
                .iter()
                .all(|segment| segment.color != super::SLICE_OUTLINE);
        if see_inside && !snapshot.hides_skin && !is_cut {
            let source_cells = &snapshot.dataset.cells.types;
            snapshot
                .triangles
                .retain(|triangle| !is_solid(source_cells[triangle.source_cell_id as usize]));
            snapshot
                .points
                .retain(|point| !is_solid(source_cells[point.source_cell_id as usize]));
            snapshot.first_contour_triangle = snapshot.triangles.len();
            snapshot.hides_skin = true;
            let origin = snapshot.origin_f64;
            for edge in outline.of(&snapshot.dataset) {
                let [a, b] = edge.map(|id| relative(snapshot.dataset.points[id as usize], origin));
                snapshot.overlay_edges.push(RenderSegment {
                    a,
                    b,
                    color: MODEL_OUTLINE,
                });
            }
        }
        for trace in traces {
            snapshot.collect_streamlines(trace);
        }
        Arc::new(snapshot)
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
            for pair in vertices.windows(2) {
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
                self.overlay_edges.push(RenderSegment {
                    a: relative(trace.points[a], self.origin_f64),
                    b: relative(trace.points[b], self.origin_f64),
                    color,
                });
            }
        }
    }
}

fn relative(point: [f64; 3], origin: [f64; 3]) -> [f32; 3] {
    std::array::from_fn(|i| (point[i] - origin[i]) as f32)
}
