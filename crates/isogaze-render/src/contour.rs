use super::{
    CONTOUR_OUTLINE, ColorDomain, RenderSegment, RenderSnapshot, SLICE_OUTLINE, curved, is_solid,
    shaded_triangle,
};
use isogaze_core::{
    CellBlock, Dataset,
    execution::ExecutionOutput,
    operators::{ContourResult, model_outline},
    publication::GraphOutputs,
};
use std::sync::Arc;

const CREASE_DEGREES: f64 = 30.0;
pub(super) const MODEL_OUTLINE: [u8; 3] = [128, 132, 138];

#[derive(Default)]
pub struct OutlineCache {
    mesh: Option<(Arc<[[f64; 3]]>, CellBlock)>,
    edges: Vec<[[f64; 3]; 2]>,
}

impl OutlineCache {
    pub(super) fn of(&mut self, dataset: &Dataset) -> &[[[f64; 3]; 2]] {
        let is_known = self
            .mesh
            .as_ref()
            .is_some_and(|(points, cells)| *points == dataset.points && *cells == dataset.cells);
        if !is_known {
            self.edges = if curved::has_curves(&dataset.cells) {
                curved::outline(dataset, CREASE_DEGREES)
            } else {
                model_outline(dataset, CREASE_DEGREES)
                    .into_iter()
                    .map(|edge| edge.map(|point| dataset.points[point as usize]))
                    .collect()
            };
            self.mesh = Some((Arc::clone(&dataset.points), dataset.cells.clone()));
        }
        &self.edges
    }
}

impl RenderSnapshot {
    pub fn show_contours(
        self: Arc<Self>,
        outputs: &GraphOutputs,
        outlines: &mut OutlineCache,
    ) -> Arc<Self> {
        let contours: Vec<_> = outputs
            .iter()
            .filter_map(|(&node, output)| match output {
                ExecutionOutput::Contour(contour) if !contour.is_empty() => Some((node, contour)),
                _ => None,
            })
            .collect();
        let is_sliced = outputs
            .values()
            .any(|output| matches!(output, ExecutionOutput::Slice(slice) if !slice.is_empty()));
        let is_cut = is_sliced
            && self
                .overlay_edges
                .iter()
                .all(|segment| segment.color != SLICE_OUTLINE);
        if contours.is_empty() || self.decimation_stride > 1 || (is_sliced && !is_cut) {
            return self;
        }
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot
            .overlay_edges
            .retain(|segment| segment.color != CONTOUR_OUTLINE);
        let shows_through = snapshot.opacities.of_source() < u8::MAX;
        if !is_cut && !shows_through {
            let types = &snapshot.dataset.cells.types;
            snapshot
                .triangles
                .retain(|triangle| !is_solid(types[triangle.source_cell_id as usize]));
            snapshot.add_model_outline(outlines);
            snapshot.hides_skin = true;
        }
        snapshot.first_contour_triangle = snapshot.triangles.len();
        for (node, contour) in contours {
            snapshot.add_contour(contour, snapshot.opacities.of(node));
        }
        Arc::new(snapshot)
    }

    pub fn with_model_outline(self: Arc<Self>, outlines: &mut OutlineCache) -> Arc<Self> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot.add_model_outline(outlines);
        Arc::new(snapshot)
    }

    fn add_model_outline(&mut self, outlines: &mut OutlineCache) {
        let has_outline = self
            .overlay_edges
            .iter()
            .any(|segment| segment.color == MODEL_OUTLINE);
        if has_outline {
            return;
        }
        for edge in outlines.of(&self.dataset) {
            let [a, b] = edge.map(|point| self.relative(point));
            self.overlay_edges.push(RenderSegment {
                a,
                b,
                color: MODEL_OUTLINE,
            });
        }
    }

    fn relative(&self, point: [f64; 3]) -> [f32; 3] {
        std::array::from_fn(|axis| (point[axis] - self.origin_f64[axis]) as f32)
    }

    fn add_contour(&mut self, contour: &ContourResult, opacity: u8) {
        let domain = self.output_domain();
        for polygon in &contour.polygons {
            let color = self.output_color(
                (&contour.field_name, contour.isovalue),
                polygon.cell_index,
                domain,
            );
            let first = self.vertices.len() as u32;
            for point in &polygon.points {
                let vertex = self.relative(*point);
                self.vertices.push(vertex);
            }
            for last in 2..polygon.points.len() as u32 {
                let mut triangle = shaded_triangle(
                    &self.vertices,
                    [first, first + last - 1, first + last],
                    (color, polygon.cell_index as u64),
                );
                triangle.opacity = opacity;
                triangle.normal = polygon.unit_normal.map(|part| part as f32);
                self.triangles.push(triangle);
            }
        }
    }

    pub(super) fn output_domain(&self) -> ColorDomain {
        if curved::has_curves(&self.dataset.cells) {
            self.color_transfer.domain_between_nodes(self.color_domain)
        } else {
            self.color_domain
        }
    }

    pub(super) fn output_color(
        &self,
        (field, value): (&str, f64),
        cell_index: usize,
        domain: ColorDomain,
    ) -> [u8; 3] {
        let (Some((association, name)), Some(_)) = (&self.active_field, &self.field_stats) else {
            return [155, 175, 198];
        };
        let value = if *association == isogaze_core::Association::Point && name == field {
            value
        } else {
            let cells = &self.dataset.cells;
            let Some(&end) = cells.offsets.get(cell_index) else {
                return self.scalar_color(f64::NAN);
            };
            let start = cell_index
                .checked_sub(1)
                .map_or(0, |before| cells.offsets[before] as usize);
            let end = end as usize;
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
        self.color_transfer.lookup(value, domain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Camera, ColorMap, Framebuffer, RenderQuality, RepresentationMode, VectorDisplay,
        render_snapshot,
    };
    use isogaze_core::{
        execution::Filtered,
        graph::NodeId,
        operators::{Plane, contour_with_dataset, slice},
        vtk_xml::parse_vtu_ascii,
    };

    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    fn shown(with_slice: bool) -> Arc<RenderSnapshot> {
        let dataset = Arc::new(parse_vtu_ascii(F_CUBE, 1).unwrap());
        let mut outputs = GraphOutputs::from([(
            NodeId(2),
            ExecutionOutput::Contour(Filtered::new(
                contour_with_dataset(&dataset, "pressure", 135.0).unwrap(),
            )),
        )]);
        if with_slice {
            let plane = Plane {
                normal: [0.0, 0.0, 1.0],
                offset: 0.5,
            };
            outputs.insert(
                NodeId(3),
                ExecutionOutput::Slice(Filtered::new(slice(&dataset, plane, "pressure").unwrap())),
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
        .show_contours(&outputs, &mut OutlineCache::default())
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
                .map(|vertex| snapshot.vertices[vertex as usize][2])
                .fold(f32::MIN, f32::max)
        };
        let (model, surface) = snapshot.triangles.split_at(snapshot.first_contour_triangle);
        assert!(highest(model) < 1e-4);
        assert!(highest(surface) > 0.1);
    }

    #[test]
    fn shells_and_lines_stay_and_a_wireframe_keeps_its_mesh() {
        let mut dataset = parse_vtu_ascii(F_CUBE, 1).unwrap();
        dataset.cells.types = vec![12, 9, 3].into();
        dataset.cells.offsets = vec![8, 12, 14].into();
        let mut corners = dataset.cells.connectivity.to_vec();
        corners.extend([0, 1, 6, 7, 0, 6]);
        dataset.cells.connectivity = corners.into();
        dataset.fields = dataset
            .fields
            .iter()
            .filter(|field| field.association == isogaze_core::Association::Point)
            .cloned()
            .collect();
        let outputs = GraphOutputs::from([(
            NodeId(2),
            ExecutionOutput::Contour(Filtered::new(
                contour_with_dataset(&dataset, "pressure", 135.0).unwrap(),
            )),
        )]);
        let whole = RenderSnapshot::build(
            Arc::new(dataset),
            Some(&outputs),
            1,
            RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        );
        let opened = Arc::clone(&whole).show_contours(&outputs, &mut OutlineCache::default());
        assert_eq!(opened.first_contour_triangle, 2);
        assert_eq!(opened.edges.len(), whole.edges.len());
        assert_eq!(
            opened
                .edges
                .iter()
                .filter(|edge| edge.kind != crate::EdgeKind::Skin)
                .count(),
            5
        );
    }

    #[test]
    fn a_whole_model_stays_whole_when_slices_do_not_cut_it() {
        let dataset = Arc::new(parse_vtu_ascii(F_CUBE, 1).unwrap());
        let plane = Plane {
            normal: [0.0, 0.0, 1.0],
            offset: 0.5,
        };
        let outputs = GraphOutputs::from([
            (
                NodeId(2),
                ExecutionOutput::Contour(Filtered::new(
                    contour_with_dataset(&dataset, "pressure", 135.0).unwrap(),
                )),
            ),
            (
                NodeId(3),
                ExecutionOutput::Slice(Filtered::new(slice(&dataset, plane, "pressure").unwrap())),
            ),
        ]);
        let whole = RenderSnapshot::build(
            dataset,
            Some(&outputs),
            1,
            RenderQuality::Exact,
            None,
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        );
        let shown = Arc::clone(&whole).show_contours(&outputs, &mut OutlineCache::default());
        assert!(Arc::ptr_eq(&whole, &shown));
    }

    #[test]
    fn the_far_side_of_a_small_outline_stays_behind_the_contour() {
        let picture = |size: f64| {
            let mut dataset = parse_vtu_ascii(F_CUBE, 1).unwrap();
            dataset.points = dataset
                .points
                .iter()
                .map(|point| point.map(|part| part * size))
                .collect::<Vec<_>>()
                .into();
            let outputs = GraphOutputs::from([(
                NodeId(2),
                ExecutionOutput::Contour(Filtered::new(
                    contour_with_dataset(&dataset, "pressure", 135.0).unwrap(),
                )),
            )]);
            let snapshot = RenderSnapshot::build(
                Arc::new(dataset),
                Some(&outputs),
                1,
                RenderQuality::Exact,
                None,
                VectorDisplay::Magnitude,
                ColorMap::Viridis,
                false,
            )
            .show_contours(&outputs, &mut OutlineCache::default());
            let mut camera = Camera::default();
            camera.reset_to_bounds(snapshot.radius);
            let mut picture = Framebuffer::new(160, 120);
            render_snapshot(
                &snapshot,
                &camera,
                RepresentationMode::Surface,
                &mut picture,
            );
            picture.rgb
        };
        let (large, small) = (picture(1.0), picture(0.005));
        let different = large
            .chunks(3)
            .zip(small.chunks(3))
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 8))
            .count();
        assert!(different < 40, "{different}");
    }
}
