use super::{
    CONTOUR_OUTLINE, RenderSegment, RenderSnapshot, SLICE_OUTLINE, map_scalar_color,
    shaded_triangle,
};
use isogaze_core::{
    execution::ExecutionOutput,
    operators::{ContourResult, model_outline},
    publication::GraphOutputs,
};
use std::sync::Arc;

const CREASE_DEGREES: f64 = 30.0;
const MODEL_OUTLINE: [u8; 3] = [128, 132, 138];

impl RenderSnapshot {
    pub fn show_contours(self: Arc<Self>, outputs: &GraphOutputs) -> Arc<Self> {
        let contours: Vec<_> = outputs
            .values()
            .filter_map(|output| match output {
                ExecutionOutput::Contour(contour) if !contour.is_empty() => Some(contour),
                _ => None,
            })
            .collect();
        if contours.is_empty() || self.decimation_stride > 1 {
            return self;
        }
        let mut snapshot = Arc::unwrap_or_clone(self);
        let is_cut = outputs
            .values()
            .any(|output| matches!(output, ExecutionOutput::Slice(slice) if !slice.is_empty()))
            && snapshot
                .overlay_edges
                .iter()
                .all(|segment| segment.color != SLICE_OUTLINE);
        snapshot
            .overlay_edges
            .retain(|segment| segment.color != CONTOUR_OUTLINE);
        if !is_cut {
            snapshot.triangles.clear();
            snapshot.edges.clear();
            let outline = model_outline(&snapshot.dataset, CREASE_DEGREES)
                .into_iter()
                .map(|edge| {
                    let [a, b] = edge
                        .map(|point| snapshot.relative(snapshot.dataset.points[point as usize]));
                    RenderSegment {
                        a,
                        b,
                        color: MODEL_OUTLINE,
                    }
                });
            let outline: Vec<_> = outline.collect();
            snapshot.overlay_edges.extend(outline);
        }
        snapshot.first_contour_triangle = snapshot.triangles.len();
        for contour in contours {
            snapshot.add_contour(contour);
        }
        Arc::new(snapshot)
    }

    fn relative(&self, point: [f64; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| (point[axis] - self.origin_f64[axis]) as f32)
    }

    fn add_contour(&mut self, contour: &ContourResult) {
        for polygon in &contour.polygons {
            let color =
                self.output_color(&contour.field_name, contour.isovalue, polygon.cell_index);
            let first = self.vertices.len();
            for point in &polygon.points {
                let vertex = self.relative(*point);
                self.vertices.push(vertex);
            }
            for last in 2..polygon.points.len() {
                let mut triangle = shaded_triangle(
                    &self.vertices,
                    [first, first + last - 1, first + last],
                    (color, polygon.cell_index as u64),
                );
                triangle.normal = polygon.unit_normal.map(|part| part as f32);
                self.triangles.push(triangle);
            }
        }
    }

    pub(super) fn output_color(&self, field: &str, value: f64, cell_index: usize) -> [u8; 3] {
        let (Some((association, name)), Some(stats)) = (&self.active_field, &self.field_stats)
        else {
            return [155, 175, 198];
        };
        let value = if *association == isogaze_core::Association::Point && name == field {
            value
        } else {
            let cells = &self.dataset.cells;
            let start = cell_index
                .checked_sub(1)
                .map_or(0, |before| cells.offsets[before] as usize);
            let end = cells.offsets[cell_index] as usize;
            self.dataset
                .field(*association, name)
                .map_or(f64::NAN, |field| {
                    super::cell_display_scalar(
                        field,
                        cell_index,
                        &cells.connectivity[start..end],
                        self.vector_display,
                    )
                })
        };
        map_scalar_color(value, stats.min, stats.max, self.colormap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{
        Camera, ColorMap, Framebuffer, RenderQuality, RepresentationMode, VectorDisplay,
        render_snapshot,
    };
    use isogaze_core::{
        graph::NodeId,
        operators::{Plane, contour, slice_cells},
        vtk_xml::parse_vtu_ascii,
    };

    const F_CUBE: &str = include_str!("../../../../fixtures/phase-02/f-cube.vtu");

    fn shown(with_slice: bool) -> Arc<RenderSnapshot> {
        let dataset = Arc::new(parse_vtu_ascii(F_CUBE, 1).unwrap());
        let mut outputs = GraphOutputs::from([(
            NodeId(2),
            ExecutionOutput::Contour(contour(&dataset, "pressure", 135.0).unwrap()),
        )]);
        if with_slice {
            let plane = Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            };
            outputs.insert(
                NodeId(3),
                ExecutionOutput::Slice(slice_cells(&dataset, plane, "pressure").unwrap()),
            );
        }
        RenderSnapshot::build(
            dataset,
            Some(&outputs),
            1,
            RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        )
        .cut_open(&outputs)
        .show_contours(&outputs)
    }

    #[test]
    fn a_contour_shows_as_a_surface_inside_the_outline_of_the_model() {
        let snapshot = shown(false);
        assert_eq!(snapshot.first_contour_triangle, 0);
        assert!(!snapshot.triangles.is_empty());
        assert_eq!(snapshot.overlay_edges.len(), 12);
        assert!(
            snapshot
                .overlay_edges
                .iter()
                .all(|segment| segment.color == MODEL_OUTLINE)
        );
        for representation in [RepresentationMode::Surface, RepresentationMode::Wireframe] {
            let mut camera = Camera::default();
            camera.reset_to_bounds(snapshot.radius);
            let mut picture = Framebuffer::new(120, 90);
            render_snapshot(&snapshot, &camera, representation, &mut picture);
            assert!(picture.pick(&snapshot, 60, 45).is_some());
        }
    }

    #[test]
    fn a_contour_stands_on_the_part_that_a_slice_leaves() {
        let snapshot = shown(true);
        assert!(snapshot.first_contour_triangle > 0);
        let highest = |triangles: &[super::super::RenderTri]| {
            triangles
                .iter()
                .flat_map(|triangle| triangle.vertices)
                .map(|vertex| snapshot.vertices[vertex][2])
                .fold(f32::MIN, f32::max)
        };
        let (model, surface) = snapshot.triangles.split_at(snapshot.first_contour_triangle);
        assert!(highest(model) < 1e-4);
        assert!(highest(surface) > 0.1);
    }
}
