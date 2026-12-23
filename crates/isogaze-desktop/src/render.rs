//! Camera-relative 3D pressure/velocity renderer, color mapping, glyph projection, and exact picking.
//!
//! Operates directly on immutable [`isogaze_core::Dataset`] snapshots and optional committed
//! [`isogaze_core::publication::GraphOutputs`] overlays (slice/contour polygons).
//! Coordinates are shifted by the dataset `f64` centroid before converting to `f32` so meshes
//! located at extreme world coordinates (e.g. `1e7`) retain sub-millimeter precision.
//! Quantitative picking reads the pixel's cell ID only and evaluates exact `f64` centroid and
//! field values from the source [`Dataset`] (`docs/visualization/viewport.md`).

use std::{collections::HashMap, sync::Arc};

mod colors;
pub use colors::{ColorDomain, ColorMap, ColorStop, ColorTransfer, RangeMode, field_unit};
mod contour;
mod cut;
mod streamlines;

pub use contour::OutlineCache;

use isogaze_core::{
    Association, Dataset, Field, VtkDtype, execution::ExecutionOutput, publication::GraphOutputs,
};

/// Render resolution/quality state visibly distinguished in the viewport (`plans/03-preview.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderQuality {
    Exact,
    Preview,
}

impl RenderQuality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Exact => "Exact (Full Resolution)",
            Self::Preview => "Preview (Decimated)",
        }
    }
}

/// Camera projection mode (`docs/visualization/viewport.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Perspective,
    Orthographic,
}

impl CameraMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Perspective => "Perspective",
            Self::Orthographic => "Orthographic",
        }
    }
}

/// Surface representation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepresentationMode {
    Surface,
    SurfaceWithEdges,
    Wireframe,
    Points,
}

impl RepresentationMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Surface => "Surface",
            Self::SurfaceWithEdges => "Surface + Edges",
            Self::Wireframe => "Wireframe",
            Self::Points => "Points",
        }
    }
}

/// How multi-component vector fields (such as `velocity`) map to scalar color values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VectorDisplay {
    Magnitude,
    X,
    Y,
    Z,
}

impl VectorDisplay {
    pub fn label(self) -> &'static str {
        match self {
            Self::Magnitude => "Magnitude |v|",
            Self::X => "Component X",
            Self::Y => "Component Y",
            Self::Z => "Component Z",
        }
    }
}

/// Interactive orbit/zoom camera centered on the snapshot's camera-relative origin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y_rad: f32,
    pub mode: CameraMode,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.65,
            pitch: 0.50,
            distance: 3.1,
            fov_y_rad: 45.0_f32.to_radians(),
            mode: CameraMode::Perspective,
        }
    }
}

impl Camera {
    pub fn orbit(&mut self, d_yaw: f32, d_pitch: f32) {
        self.yaw += d_yaw;
        self.pitch = (self.pitch + d_pitch).clamp(-1.45, 1.45);
    }

    pub fn zoom(&mut self, factor: f32, radius: f32) {
        let nearest = (radius * 0.4).min(0.35);
        let farthest = (radius * 25.0).max(50.0);
        self.distance = (self.distance * factor).clamp(nearest, farthest);
    }

    pub fn reset_to_bounds(&mut self, radius: f32) {
        self.yaw = 0.65;
        self.pitch = 0.50;
        self.distance = radius * 2.4;
    }
}

/// Summary statistics for a scalar or vector-derived field range.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldStats {
    pub field_name: String,
    pub association: Association,
    pub dtype: VtkDtype,
    pub components: usize,
    pub tuple_count: usize,
    pub finite_count: usize,
    pub non_finite_count: usize,
    pub min: f64,
    pub max: f64,
    pub is_constant: bool,
}

/// Axis-aligned bounding box and centroid computed in `f64`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DatasetBounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub centroid: [f64; 3],
    pub radius: f32,
}

pub fn thinnest_axis(bounds: &DatasetBounds) -> usize {
    let extent = |axis: usize| bounds.max[axis] - bounds.min[axis];
    (1..3).fold(0, |thinnest, axis| {
        if extent(axis) < extent(thinnest) * 0.99 {
            axis
        } else {
            thinnest
        }
    })
}

/// Computes `f64` axis-aligned bounds and centroid of `dataset`.
pub fn dataset_bounds(dataset: &Dataset) -> Option<DatasetBounds> {
    let first = *dataset.points.first()?;
    let mut min = first;
    let mut max = first;
    for p in dataset.points.iter().skip(1) {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let centroid = [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ];
    let dx = (max[0] - min[0]) as f32;
    let dy = (max[1] - min[1]) as f32;
    let dz = (max[2] - min[2]) as f32;
    let half_diagonal = 0.5 * dx.hypot(dy).hypot(dz);
    let radius = if half_diagonal > 0.0 {
        half_diagonal
    } else {
        0.25
    };
    Some(DatasetBounds {
        min,
        max,
        centroid,
        radius,
    })
}

/// Computes finite/NaN/Inf counts and min/max for `field` under `vector_display`.
pub fn field_stats(field: &Field, vector_display: VectorDisplay) -> FieldStats {
    let tuples = field
        .values
        .len()
        .checked_div(field.components)
        .unwrap_or(0);
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut finite_count = 0usize;
    let mut non_finite_count = 0usize;

    for tuple_idx in 0..tuples {
        let val = evaluate_tuple_scalar(field, tuple_idx, vector_display);
        if val.is_finite() {
            finite_count += 1;
            min = min.min(val);
            max = max.max(val);
        } else {
            non_finite_count += 1;
        }
    }
    if finite_count == 0 {
        min = 0.0;
        max = 0.0;
    }
    let is_constant = finite_count > 0 && (max - min).abs() < 1e-12;
    FieldStats {
        field_name: field.name.clone(),
        association: field.association,
        dtype: field.values.dtype(),
        components: field.components,
        tuple_count: tuples,
        finite_count,
        non_finite_count,
        min,
        max,
        is_constant,
    }
}

/// Evaluates a field tuple as a single scalar (`f64`) honoring `vector_display` for vectors.
pub fn evaluate_tuple_scalar(
    field: &Field,
    tuple_idx: usize,
    vector_display: VectorDisplay,
) -> f64 {
    let base = tuple_idx * field.components;
    if field.components == 1 {
        return field.values.value_f64(base).unwrap_or(f64::NAN);
    }
    match vector_display {
        VectorDisplay::X => field.values.value_f64(base).unwrap_or(f64::NAN),
        VectorDisplay::Y => field.values.value_f64(base + 1).unwrap_or(f64::NAN),
        VectorDisplay::Z => field.values.value_f64(base + 2).unwrap_or(f64::NAN),
        VectorDisplay::Magnitude => {
            let mut sum_sq = 0.0_f64;
            for c in 0..field.components {
                let v = field.values.value_f64(base + c).unwrap_or(f64::NAN);
                if !v.is_finite() {
                    return f64::NAN;
                }
                sum_sq += v * v;
            }
            sum_sq.sqrt()
        }
    }
}

/// Selects a default field favoring `pressure`, then `velocity`, then the first available field.
pub fn default_field_choice(dataset: &Dataset) -> Option<(Association, String)> {
    for target in ["pressure", "p", "velocity", "U"] {
        if let Some(f) = dataset.field(Association::Point, target) {
            return Some((f.association, f.name.clone()));
        }
        if let Some(f) = dataset.field(Association::Cell, target) {
            return Some((f.association, f.name.clone()));
        }
    }
    dataset
        .fields
        .first()
        .map(|f| (f.association, f.name.clone()))
}

#[derive(Debug, Clone, Copy)]
pub struct RenderTri {
    vertices: [usize; 3],
    pub normal: [f32; 3],
    pub color: [u8; 3],
    pub source_cell_id: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderSegment {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub color: [u8; 3],
}

#[derive(Debug, Clone, Copy)]
struct RenderEdge {
    vertices: [usize; 2],
    color: [u8; 3],
    is_skin: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderPoint {
    vertex: usize,
    pub color: [u8; 3],
    pub source_cell_id: u64,
}

/// Immutable camera-relative render snapshot tagged with revision, source generation, and quality.
#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub project_revision: u64,
    pub source_generation: u64,
    pub quality: RenderQuality,
    pub decimation_stride: usize,
    pub origin_f64: [f64; 3],
    pub radius: f32,
    pub dataset: Arc<Dataset>,
    pub active_field: Option<(Association, String)>,
    pub field_stats: Option<FieldStats>,
    pub vector_display: VectorDisplay,
    pub color_transfer: ColorTransfer,
    pub color_domain: ColorDomain,
    pub triangles: Vec<RenderTri>,
    first_contour_triangle: usize,
    hides_skin: bool,
    vertices: Vec<[f32; 3]>,
    edges: Vec<RenderEdge>,
    pub glyphs: Vec<RenderSegment>,
    pub overlay_edges: Vec<RenderSegment>,
    pub points: Vec<RenderPoint>,
    pub estimated_bytes: usize,
}

impl RenderSnapshot {
    /// Builds a camera-relative render snapshot from a validated [`Dataset`] and optional
    /// committed [`GraphOutputs`].
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        dataset: Arc<Dataset>,
        outputs: Option<&GraphOutputs>,
        project_revision: u64,
        quality: RenderQuality,
        active_field: Option<(Association, String)>,
        vector_display: VectorDisplay,
        color_transfer: impl Into<ColorTransfer>,
        show_velocity_glyphs: bool,
    ) -> Arc<Self> {
        let bounds = dataset_bounds(&dataset).unwrap_or(DatasetBounds {
            min: [0.0; 3],
            max: [0.0; 3],
            centroid: [0.0; 3],
            radius: 1.0,
        });
        let origin = bounds.centroid;
        let cell_count = dataset.cells.types.len();
        let stride = match quality {
            RenderQuality::Exact => 1,
            RenderQuality::Preview => {
                if cell_count > 128 {
                    (cell_count / 64).max(2)
                } else if cell_count > 2 {
                    2
                } else {
                    1
                }
            }
        };

        let resolved_field_key = active_field
            .filter(|(assoc, name)| dataset.field(*assoc, name).is_some())
            .or_else(|| default_field_choice(&dataset));
        let field_ref = resolved_field_key
            .as_ref()
            .and_then(|(assoc, name)| dataset.field(*assoc, name));
        let stats = field_ref.map(|f| field_stats(f, vector_display));
        let color_transfer = color_transfer.into();
        let data_range = stats
            .as_ref()
            .filter(|stats| stats.finite_count > 0)
            .map(|stats| [stats.min, stats.max]);
        let visible_range = field_ref
            .filter(|_| color_transfer.range_mode == RangeMode::Visible)
            .and_then(|field| {
                let slices = if stride == 1 && color_transfer.visible_cut {
                    outputs
                        .into_iter()
                        .flat_map(|outputs| outputs.values())
                        .filter_map(|output| match output {
                            ExecutionOutput::Slice(slice) if !slice.is_empty() => {
                                Some(&slice.result)
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                visible_range(&dataset, field, vector_display, stride, &slices)
            });
        let color_domain = color_transfer.domain(data_range, visible_range);

        let to_rel = |pt: [f64; 3]| -> [f32; 3] {
            [
                (pt[0] - origin[0]) as f32,
                (pt[1] - origin[1]) as f32,
                (pt[2] - origin[2]) as f32,
            ]
        };

        let mut preview_indices = HashMap::new();
        let positions: Vec<_> = if stride == 1 {
            dataset.points.iter().copied().map(to_rel).collect()
        } else {
            let mut sampled = Vec::new();
            for cell in (0..cell_count).step_by(stride) {
                let start = dataset.cells.offsets[..cell].last().copied().unwrap_or(0) as usize;
                let end = dataset.cells.offsets[cell] as usize;
                for &index in &dataset.cells.connectivity[start..end] {
                    preview_indices.entry(index).or_insert_with(|| {
                        let vertex = sampled.len();
                        sampled.push(to_rel(dataset.points[index as usize]));
                        vertex
                    });
                }
            }
            sampled
        };
        let position_index = |index: u64| {
            if stride == 1 {
                index as usize
            } else {
                preview_indices[&index]
            }
        };
        let mut triangles = Vec::new();
        let mut edges = Vec::new();
        let mut points = Vec::new();

        for cell_idx in (0..cell_count).step_by(stride) {
            let start = if cell_idx == 0 {
                0
            } else {
                dataset.cells.offsets[cell_idx - 1] as usize
            };
            let end = dataset.cells.offsets[cell_idx] as usize;
            let verts = &dataset.cells.connectivity[start..end];
            let cell_type = dataset.cells.types[cell_idx];

            let color = match (field_ref, &stats) {
                (Some(f), Some(_)) => {
                    let val = cell_display_scalar(f, cell_idx, verts, vector_display);
                    color_transfer.lookup(val, color_domain)
                }
                _ => [155, 175, 198],
            };

            let vertex = |local_i: usize| position_index(verts[local_i]);
            let first_edge = edges.len();

            match cell_type {
                1 => {
                    let p0 = vertex(0);
                    points.push(RenderPoint {
                        vertex: p0,
                        color,
                        source_cell_id: cell_idx as u64,
                    });
                }
                3 | 4 => {
                    for seg in 0..verts.len().saturating_sub(1) {
                        edges.push(RenderEdge {
                            vertices: [vertex(seg), vertex(seg + 1)],
                            color,
                            is_skin: false,
                        });
                    }
                }
                5 => {
                    let (a, b, c) = (vertex(0), vertex(1), vertex(2));
                    push_tri(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [a, b, c],
                        (color, cell_idx as u64),
                    );
                }
                9 => {
                    let (a, b, c, d) = (vertex(0), vertex(1), vertex(2), vertex(3));
                    push_quad(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [a, b, c, d],
                        (color, cell_idx as u64),
                    );
                }
                10 => {
                    // VTK_TETRA: 4 triangular faces
                    let v = [vertex(0), vertex(1), vertex(2), vertex(3)];
                    const TET_FACES: [[usize; 3]; 4] = [[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]];
                    for f in TET_FACES {
                        push_tri(
                            &mut triangles,
                            &mut edges,
                            &positions,
                            [v[f[0]], v[f[1]], v[f[2]]],
                            (color, cell_idx as u64),
                        );
                    }
                }
                12 => {
                    // VTK_HEXAHEDRON: 6 outward quads (color each face by average face scalar for rich point-field shading)
                    const HEX_FACES: [[usize; 4]; 6] = [
                        [0, 3, 2, 1],
                        [4, 5, 6, 7],
                        [0, 1, 5, 4],
                        [3, 7, 6, 2],
                        [0, 4, 7, 3],
                        [1, 2, 6, 5],
                    ];
                    for face in HEX_FACES {
                        let face_color = match (field_ref, &stats) {
                            (Some(f), Some(_)) if f.association == Association::Point => {
                                let face_pts = [
                                    verts[face[0]],
                                    verts[face[1]],
                                    verts[face[2]],
                                    verts[face[3]],
                                ];
                                let val = average_point_scalar(f, &face_pts, vector_display);
                                color_transfer.lookup(val, color_domain)
                            }
                            _ => color,
                        };
                        push_quad(
                            &mut triangles,
                            &mut edges,
                            &positions,
                            [
                                vertex(face[0]),
                                vertex(face[1]),
                                vertex(face[2]),
                                vertex(face[3]),
                            ],
                            (face_color, cell_idx as u64),
                        );
                    }
                }
                13 => {
                    // VTK_WEDGE: 2 triangles + 3 quads
                    let v = [
                        vertex(0),
                        vertex(1),
                        vertex(2),
                        vertex(3),
                        vertex(4),
                        vertex(5),
                    ];
                    push_tri(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [v[0], v[1], v[2]],
                        (color, cell_idx as u64),
                    );
                    push_tri(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [v[3], v[5], v[4]],
                        (color, cell_idx as u64),
                    );
                    push_quad(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [v[0], v[3], v[4], v[1]],
                        (color, cell_idx as u64),
                    );
                    push_quad(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [v[1], v[4], v[5], v[2]],
                        (color, cell_idx as u64),
                    );
                    push_quad(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [v[2], v[5], v[3], v[0]],
                        (color, cell_idx as u64),
                    );
                }
                14 => {
                    // VTK_PYRAMID: 1 quad base + 4 triangular sides
                    let v = [vertex(0), vertex(1), vertex(2), vertex(3), vertex(4)];
                    push_quad(
                        &mut triangles,
                        &mut edges,
                        &positions,
                        [v[0], v[3], v[2], v[1]],
                        (color, cell_idx as u64),
                    );
                    for side in [[0, 1, 4], [1, 2, 4], [2, 3, 4], [3, 0, 4]] {
                        push_tri(
                            &mut triangles,
                            &mut edges,
                            &positions,
                            [v[side[0]], v[side[1]], v[side[2]]],
                            (color, cell_idx as u64),
                        );
                    }
                }
                _ => {}
            }
            for edge in &mut edges[first_edge..] {
                edge.is_skin = is_solid(cell_type);
            }
            for &pt_idx in verts {
                points.push(RenderPoint {
                    vertex: position_index(pt_idx),
                    color,
                    source_cell_id: cell_idx as u64,
                });
            }
        }

        // Build 3D velocity/vector glyph arrows if requested and a 3-component vector field exists.
        let mut glyphs = Vec::new();
        if show_velocity_glyphs && let Some(vec_field) = select_vector_field(&dataset, field_ref) {
            let vec_stats = field_stats(vec_field, VectorDisplay::Magnitude);
            let max_mag = vec_stats.max.max(1e-9) as f32;
            let arrow_scale = (bounds.radius * 0.35) / max_mag;
            match vec_field.association {
                Association::Point => {
                    let pt_stride = (dataset.points.len() / 256).max(1);
                    for pt_idx in (0..dataset.points.len()).step_by(pt_stride) {
                        if let Some(vec3) = read_vec3(vec_field, pt_idx) {
                            let start = to_rel(dataset.points[pt_idx]);
                            let tip = [
                                start[0] + vec3[0] * arrow_scale,
                                start[1] + vec3[1] * arrow_scale,
                                start[2] + vec3[2] * arrow_scale,
                            ];
                            glyphs.push(RenderSegment {
                                a: start,
                                b: tip,
                                color: [255, 224, 102],
                            });
                        }
                    }
                }
                Association::Cell => {
                    for cell_idx in (0..cell_count).step_by(stride) {
                        if let Some(vec3) = read_vec3(vec_field, cell_idx) {
                            let start = to_rel(cell_centroid_f64(&dataset, cell_idx));
                            let tip = [
                                start[0] + vec3[0] * arrow_scale,
                                start[1] + vec3[1] * arrow_scale,
                                start[2] + vec3[2] * arrow_scale,
                            ];
                            glyphs.push(RenderSegment {
                                a: start,
                                b: tip,
                                color: [255, 224, 102],
                            });
                        }
                    }
                }
            }
        }

        // Overlay committed Slice and Contour polygons from GraphOutputs (supports multi-cell hex slices).
        let mut overlay_edges = Vec::new();
        if let Some(outs) = outputs {
            for output in outs.values() {
                match output {
                    ExecutionOutput::Slice(slice) => {
                        for poly in &slice.polygons {
                            if poly.points.len() >= 2 {
                                for i in 0..poly.points.len() {
                                    let a = to_rel(poly.points[i]);
                                    let b = to_rel(poly.points[(i + 1) % poly.points.len()]);
                                    overlay_edges.push(RenderSegment {
                                        a,
                                        b,
                                        color: SLICE_OUTLINE,
                                    });
                                }
                            }
                        }
                    }
                    ExecutionOutput::Contour(contour) => {
                        for poly in &contour.polygons {
                            if poly.points.len() >= 2 {
                                for i in 0..poly.points.len() {
                                    let a = to_rel(poly.points[i]);
                                    let b = to_rel(poly.points[(i + 1) % poly.points.len()]);
                                    overlay_edges.push(RenderSegment {
                                        a,
                                        b,
                                        color: CONTOUR_OUTLINE,
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let estimated_bytes = triangles.len() * std::mem::size_of::<RenderTri>()
            + positions.len() * std::mem::size_of::<[f32; 3]>()
            + edges.len() * std::mem::size_of::<RenderEdge>()
            + (glyphs.len() + overlay_edges.len()) * std::mem::size_of::<RenderSegment>()
            + points.len() * std::mem::size_of::<RenderPoint>();

        Arc::new(Self {
            project_revision,
            source_generation: dataset.source_generation,
            quality,
            decimation_stride: stride,
            origin_f64: origin,
            radius: bounds.radius,
            dataset,
            active_field: resolved_field_key,
            field_stats: stats,
            vector_display,
            color_transfer,
            color_domain,
            first_contour_triangle: triangles.len(),
            hides_skin: false,
            triangles,
            vertices: positions,
            edges,
            glyphs,
            overlay_edges,
            points,
            estimated_bytes,
        })
    }

    pub fn scalar_color(&self, value: f64) -> [u8; 3] {
        self.color_transfer.lookup(value, self.color_domain)
    }
}

fn visible_range(
    dataset: &Dataset,
    field: &Field,
    display: VectorDisplay,
    stride: usize,
    slices: &[&isogaze_core::operators::SliceResult],
) -> Option<[f64; 2]> {
    let mut range = [f64::INFINITY, f64::NEG_INFINITY];
    let mut include = |value: f64| {
        if value.is_finite() {
            range[0] = range[0].min(value);
            range[1] = range[1].max(value);
        }
    };
    let inside = |point: [f64; 3]| {
        slices.iter().all(|slice| {
            let along = |vector: [f64; 3]| {
                slice
                    .unit_normal
                    .into_iter()
                    .zip(vector)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
            };
            along(point) <= slice.plane.offset / along(slice.plane.normal)
        })
    };
    for cell in (0..dataset.cells.types.len()).step_by(stride) {
        let start = if cell == 0 {
            0
        } else {
            dataset.cells.offsets[cell - 1] as usize
        };
        let end = dataset.cells.offsets[cell] as usize;
        let points = dataset.cells.connectivity[start..end]
            .iter()
            .map(|&i| i as usize);
        match field.association {
            Association::Cell => {
                if points.clone().any(|i| inside(dataset.points[i])) {
                    include(evaluate_tuple_scalar(field, cell, display));
                }
            }
            Association::Point => {
                for i in points.filter(|&i| inside(dataset.points[i])) {
                    include(evaluate_tuple_scalar(field, i, display));
                }
            }
        }
    }
    for slice in slices
        .iter()
        .filter(|slice| field.association == Association::Point && slice.field_name == field.name)
    {
        for (&point, &value) in slice.points.iter().zip(&slice.values) {
            if inside(point) {
                include(value);
            }
        }
    }
    range[0].is_finite().then_some(range)
}

fn select_vector_field<'a>(dataset: &'a Dataset, active: Option<&'a Field>) -> Option<&'a Field> {
    if let Some(f) = active
        && f.components == 3
    {
        return Some(f);
    }
    for name in [
        "velocity",
        "velocity_m_s",
        "U",
        "displacement_m",
        "grad_pressure",
    ] {
        if let Some(f) = dataset.field(Association::Point, name)
            && f.components == 3
        {
            return Some(f);
        }
        if let Some(f) = dataset.field(Association::Cell, name)
            && f.components == 3
        {
            return Some(f);
        }
    }
    dataset.fields.iter().find(|f| f.components == 3)
}

fn read_vec3(field: &Field, tuple_idx: usize) -> Option<[f32; 3]> {
    if field.components != 3 {
        return None;
    }
    let base = tuple_idx * 3;
    let x = field.values.value_f64(base)?;
    let y = field.values.value_f64(base + 1)?;
    let z = field.values.value_f64(base + 2)?;
    if !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return None;
    }
    Some([x as f32, y as f32, z as f32])
}

fn is_solid(cell_type: u8) -> bool {
    matches!(cell_type, 10 | 12 | 13 | 14)
}

fn cell_display_scalar(
    field: &Field,
    cell_idx: usize,
    verts: &[u64],
    vector_display: VectorDisplay,
) -> f64 {
    match field.association {
        Association::Cell => evaluate_tuple_scalar(field, cell_idx, vector_display),
        Association::Point => average_point_scalar(field, verts, vector_display),
    }
}

fn average_point_scalar(field: &Field, verts: &[u64], vector_display: VectorDisplay) -> f64 {
    if verts.is_empty() {
        return f64::NAN;
    }
    let mut sum = 0.0;
    for &pt in verts {
        let v = evaluate_tuple_scalar(field, pt as usize, vector_display);
        if !v.is_finite() {
            return f64::NAN;
        }
        sum += v;
    }
    sum / verts.len() as f64
}

fn cell_centroid_f64(dataset: &Dataset, cell_idx: usize) -> [f64; 3] {
    let start = if cell_idx == 0 {
        0
    } else {
        dataset.cells.offsets[cell_idx - 1] as usize
    };
    let end = dataset.cells.offsets[cell_idx] as usize;
    let verts = &dataset.cells.connectivity[start..end];
    if verts.is_empty() {
        return [0.0; 3];
    }
    let mut sum = [0.0_f64; 3];
    for &vid in verts {
        let p = dataset.points[vid as usize];
        sum[0] += p[0];
        sum[1] += p[1];
        sum[2] += p[2];
    }
    let inv = 1.0 / verts.len() as f64;
    [sum[0] * inv, sum[1] * inv, sum[2] * inv]
}

fn shaded_triangle(
    positions: &[[f32; 3]],
    vertices: [usize; 3],
    (color, source_cell_id): ([u8; 3], u64),
) -> RenderTri {
    let [a, b, c] = vertices.map(|vertex| positions[vertex]);
    RenderTri {
        vertices,
        normal: tri_normal(a, b, c),
        color,
        source_cell_id,
    }
}

fn push_tri(
    triangles: &mut Vec<RenderTri>,
    edges: &mut Vec<RenderEdge>,
    positions: &[[f32; 3]],
    [a, b, c]: [usize; 3],
    material: ([u8; 3], u64),
) {
    triangles.push(shaded_triangle(positions, [a, b, c], material));
    edges.extend([[a, b], [b, c], [c, a]].map(mesh_edge));
}

fn push_quad(
    triangles: &mut Vec<RenderTri>,
    edges: &mut Vec<RenderEdge>,
    positions: &[[f32; 3]],
    [a, b, c, d]: [usize; 4],
    material: ([u8; 3], u64),
) {
    triangles.push(shaded_triangle(positions, [a, b, c], material));
    triangles.push(shaded_triangle(positions, [a, c, d], material));
    edges.extend([[a, b], [b, c], [c, d], [d, a]].map(mesh_edge));
}

fn mesh_edge(vertices: [usize; 2]) -> RenderEdge {
    RenderEdge {
        vertices,
        color: [32, 38, 48],
        is_skin: true,
    }
}

#[cfg(test)]
pub fn map_scalar_color(val: f64, min: f64, max: f64, colormap: ColorMap) -> [u8; 3] {
    ColorTransfer::from(colormap).lookup(
        val,
        ColorDomain {
            range: [min, max],
            log: false,
            message: None,
        },
    )
}

/// Quantitative pick readout resolved from exact `f64` dataset arrays (never from display RGB).
#[derive(Debug, Clone, PartialEq)]
pub struct PickResult {
    pub cell_id: u64,
    pub cell_type: u8,
    pub world_centroid_f64: [f64; 3],
    pub field_name: Option<String>,
    pub field_association: Option<Association>,
    pub field_value_f64: Option<f64>,
    pub vector_value_f64: Option<[f64; 3]>,
    pub source_generation: u64,
    pub from_preview: bool,
}

/// CPU Z-buffered framebuffer + cell-ID pick buffer uploaded as a `wgpu` texture in `eframe`.
const NO_PICK: u32 = u32::MAX;

pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub depth: Vec<f32>,
    pick_index: Vec<u32>,
    projected: Vec<Option<[f32; 3]>>,
    #[cfg(test)]
    legacy_picks: Option<Vec<Option<u64>>>,
    pub rasterized_pixels: usize,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        let count = width * height;
        Self {
            width,
            height,
            rgb: vec![0; count * 3],
            depth: vec![f32::INFINITY; count],
            pick_index: vec![NO_PICK; count],
            projected: Vec::new(),
            #[cfg(test)]
            legacy_picks: None,
            rasterized_pixels: 0,
        }
    }

    pub(crate) fn resize(&mut self, width: usize, height: usize) {
        let pixels = width * height;
        self.width = width;
        self.height = height;
        self.rgb.resize(3 * pixels, 0);
        self.depth.resize(pixels, f32::INFINITY);
        self.pick_index.resize(pixels, NO_PICK);
        #[cfg(test)]
        if let Some(legacy) = &mut self.legacy_picks {
            legacy.resize(pixels, None);
        }
    }

    pub fn clear(&mut self, bg: [u8; 3]) {
        for px in self.rgb.chunks_exact_mut(3) {
            px[0] = bg[0];
            px[1] = bg[1];
            px[2] = bg[2];
        }
        self.depth.fill(f32::INFINITY);
        self.pick_index.fill(NO_PICK);
        #[cfg(test)]
        if let Some(legacy) = &mut self.legacy_picks {
            legacy.fill(None);
        }
        self.rasterized_pixels = 0;
    }

    /// Resolves pixel `(x, y)` to its source cell ID and queries exact `f64` values from `snapshot.dataset`.
    pub fn pick(&self, snapshot: &RenderSnapshot, x: usize, y: usize) -> Option<PickResult> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let cell_id = self.source_cell_at(snapshot, y * self.width + x)?;
        Self::pick_cell(snapshot, cell_id)
    }

    fn source_cell_at(&self, snapshot: &RenderSnapshot, pixel: usize) -> Option<u64> {
        let index = self.pick_index[pixel];
        if index == NO_PICK {
            return None;
        }
        let index = index as usize;
        if let Some(triangle) = snapshot.triangles.get(index) {
            return Some(triangle.source_cell_id);
        }
        snapshot
            .points
            .get(index - snapshot.triangles.len())
            .map(|point| point.source_cell_id)
    }

    fn pick_cell(snapshot: &RenderSnapshot, cell_id: u64) -> Option<PickResult> {
        let cell_idx = usize::try_from(cell_id).ok()?;
        if cell_idx >= snapshot.dataset.cells.types.len() {
            return None;
        }
        let start = if cell_idx == 0 {
            0
        } else {
            snapshot.dataset.cells.offsets[cell_idx - 1] as usize
        };
        let end = snapshot.dataset.cells.offsets[cell_idx] as usize;
        let verts = &snapshot.dataset.cells.connectivity[start..end];
        let world_centroid_f64 = cell_centroid_f64(&snapshot.dataset, cell_idx);

        let active_field = snapshot
            .active_field
            .as_ref()
            .and_then(|(assoc, name)| snapshot.dataset.field(*assoc, name));

        let (field_name, field_association, field_value_f64, vector_value_f64) = match active_field
        {
            Some(f) => {
                let scalar = cell_display_scalar(f, cell_idx, verts, snapshot.vector_display);
                let vec3 = if f.components == 3 {
                    match f.association {
                        Association::Cell => read_vec3_f64(f, cell_idx),
                        Association::Point => average_vec3_f64(f, verts),
                    }
                } else {
                    None
                };
                (
                    Some(f.name.clone()),
                    Some(f.association),
                    Some(scalar),
                    vec3,
                )
            }
            None => (None, None, None, None),
        };

        Some(PickResult {
            cell_id,
            cell_type: snapshot.dataset.cells.types[cell_idx],
            world_centroid_f64,
            field_name,
            field_association,
            field_value_f64,
            vector_value_f64,
            source_generation: snapshot.source_generation,
            from_preview: snapshot.quality == RenderQuality::Preview,
        })
    }

    pub fn fnv1a_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for &b in &self.rgb {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }
}

fn read_vec3_f64(field: &Field, tuple_idx: usize) -> Option<[f64; 3]> {
    let base = tuple_idx * 3;
    Some([
        field.values.value_f64(base)?,
        field.values.value_f64(base + 1)?,
        field.values.value_f64(base + 2)?,
    ])
}

fn average_vec3_f64(field: &Field, verts: &[u64]) -> Option<[f64; 3]> {
    if verts.is_empty() {
        return None;
    }
    let mut sum = [0.0_f64; 3];
    for &v in verts {
        let vec = read_vec3_f64(field, v as usize)?;
        sum[0] += vec[0];
        sum[1] += vec[1];
        sum[2] += vec[2];
    }
    let inv = 1.0 / verts.len() as f64;
    Some([sum[0] * inv, sum[1] * inv, sum[2] * inv])
}

/// Rasterizes `snapshot` into `fb` under `cam` and `representation`.
///
/// `shortcut: CPU Z-buffered rasterizer uploaded as a wgpu texture; upgrade to native wgpu mesh pipeline in Phase 05/B07.`
pub fn render_snapshot(
    snapshot: &RenderSnapshot,
    cam: &Camera,
    representation: RepresentationMode,
    fb: &mut Framebuffer,
) {
    render_on_background(snapshot, cam, representation, fb, [18, 22, 28], false);
}

pub(super) fn world_projection(
    camera: &Camera,
    origin: [f64; 3],
    size: [f32; 2],
) -> impl Fn([f64; 3]) -> Option<[f32; 2]> {
    let project = camera_projection(camera, size[0], size[1]);
    move |point| {
        let [x, y, _] = project(std::array::from_fn(|axis| {
            (point[axis] - origin[axis]) as f32
        }))?;
        Some([x, y])
    }
}

fn camera_projection(cam: &Camera, w_f: f32, h_f: f32) -> impl Fn([f32; 3]) -> Option<[f32; 3]> {
    let eye = [
        cam.distance * cam.pitch.cos() * cam.yaw.cos(),
        cam.distance * cam.pitch.cos() * cam.yaw.sin(),
        cam.distance * cam.pitch.sin(),
    ];
    let forward = norm3([-eye[0], -eye[1], -eye[2]]);
    let right = norm3(cross3(forward, [0.0, 0.0, 1.0]));
    let up = cross3(right, forward);

    let f = 1.0 / (0.5 * cam.fov_y_rad).tan();
    let aspect = (w_f / h_f.max(1.0)).max(0.1);
    let ortho_scale = cam.distance * (0.5 * cam.fov_y_rad).tan();
    let near = (cam.distance * 0.05).min(0.05);

    move |p: [f32; 3]| -> Option<[f32; 3]> {
        let rel = sub3(p, eye);
        let cx = dot3(rel, right);
        let cy = dot3(rel, up);
        let cz = dot3(rel, forward);
        if cz <= near {
            return None;
        }
        let (ndc_x, ndc_y) = match cam.mode {
            CameraMode::Perspective => ((cx * f / aspect) / cz, (cy * f) / cz),
            CameraMode::Orthographic => (cx / (ortho_scale * aspect), cy / ortho_scale),
        };
        let sx = (ndc_x * 0.5 + 0.5) * w_f;
        let sy = (0.5 - ndc_y * 0.5) * h_f;
        Some([sx, sy, cz])
    }
}

pub(crate) fn render_on_background(
    snapshot: &RenderSnapshot,
    cam: &Camera,
    representation: RepresentationMode,
    fb: &mut Framebuffer,
    background: [u8; 3],
    moving: bool,
) {
    fb.clear(background);
    let light_canvas = background.iter().all(|channel| *channel >= 128);
    if snapshot
        .triangles
        .len()
        .saturating_add(snapshot.points.len())
        >= NO_PICK as usize
    {
        return;
    }

    let light_dir = norm3([0.45, 0.35, 0.82]);
    let overlay_scale = (cam.distance * 0.5).min(1.0);
    let least_edge_offset = (cam.distance * 0.0001).min(0.0001);
    let w_f = fb.width as f32;
    let h_f = fb.height as f32;
    let project = camera_projection(cam, w_f, h_f);

    fb.projected.clear();
    fb.projected
        .extend(snapshot.vertices.iter().copied().map(&project));

    let first_solid_triangle = match representation {
        RepresentationMode::Surface | RepresentationMode::SurfaceWithEdges => 0,
        _ => snapshot.first_contour_triangle,
    };
    for (primitive, tri) in snapshot
        .triangles
        .iter()
        .enumerate()
        .skip(first_solid_triangle)
    {
        let [Some(s0), Some(s1), Some(s2)] = tri.vertices.map(|vertex| fb.projected[vertex]) else {
            continue;
        };
        let min_x_f = (s0[0].min(s1[0]).min(s2[0]) - 0.5).ceil().max(0.0);
        let max_x_f = (s0[0].max(s1[0]).max(s2[0]) - 0.5).floor().min(w_f - 1.0);
        let min_y_f = (s0[1].min(s1[1]).min(s2[1]) - 0.5).ceil().max(0.0);
        let max_y_f = (s0[1].max(s1[1]).max(s2[1]) - 0.5).floor().min(h_f - 1.0);
        if min_x_f > max_x_f || min_y_f > max_y_f {
            continue;
        }
        let area = edge(s0, s1, s2[0], s2[1]);
        if area.abs() < 1e-4 {
            continue;
        }
        if moving
            && primitive < snapshot.first_contour_triangle
            && cam.distance > snapshot.radius
            && area < 0.0
            && matches!(
                snapshot
                    .dataset
                    .cells
                    .types
                    .get(tri.source_cell_id as usize),
                Some(10 | 12 | 14)
            )
        {
            continue;
        }
        let inv_area = 1.0 / area;
        let (min_x, max_x) = (min_x_f as usize, max_x_f as usize);
        let (min_y, max_y) = (min_y_f as usize, max_y_f as usize);

        let diffuse = dot3(tri.normal, light_dir).abs();
        let shade = 0.38 + 0.62 * diffuse;
        let shaded = [
            (tri.color[0] as f32 * shade).min(255.0) as u8,
            (tri.color[1] as f32 * shade).min(255.0) as u8,
            (tri.color[2] as f32 * shade).min(255.0) as u8,
        ];

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let w0 = edge(s1, s2, fx, fy) * inv_area;
                let w1 = edge(s2, s0, fx, fy) * inv_area;
                let w2 = edge(s0, s1, fx, fy) * inv_area;
                if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                    let z = w0 * s0[2] + w1 * s1[2] + w2 * s2[2];
                    let idx = py * fb.width + px;
                    if z < fb.depth[idx] {
                        if fb.depth[idx].is_infinite() {
                            fb.rasterized_pixels += 1;
                        }
                        fb.depth[idx] = z;
                        fb.pick_index[idx] = primitive as u32;
                        #[cfg(test)]
                        if let Some(legacy) = &mut fb.legacy_picks {
                            legacy[idx] = Some(tri.source_cell_id);
                        }
                        let off = idx * 3;
                        fb.rgb[off] = shaded[0];
                        fb.rgb[off + 1] = shaded[1];
                        fb.rgb[off + 2] = shaded[2];
                    }
                }
            }
        }
    }

    if matches!(
        representation,
        RepresentationMode::SurfaceWithEdges | RepresentationMode::Wireframe
    ) {
        let wire_override = if representation == RepresentationMode::Wireframe {
            Some(if light_canvas {
                [64, 73, 82]
            } else {
                [180, 210, 240]
            })
        } else {
            None
        };
        let hides_skin =
            snapshot.hides_skin && representation == RepresentationMode::SurfaceWithEdges;
        for seg in snapshot
            .edges
            .iter()
            .filter(|edge| !(hides_skin && edge.is_skin))
        {
            if let [Some(a), Some(b)] = seg.vertices.map(|vertex| fb.projected[vertex]) {
                let screen_span = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
                if moving
                    && representation == RepresentationMode::SurfaceWithEdges
                    && screen_span < 1.0
                {
                    continue;
                }
                let face_offset =
                    ((a[2] - b[2]).abs() / screen_span.max(1.0) * 0.75).max(least_edge_offset);
                draw_line(fb, a, b, wire_override.unwrap_or(seg.color), -face_offset);
            }
        }
    }

    if representation == RepresentationMode::Points || snapshot.triangles.is_empty() {
        for (primitive, pt) in snapshot.points.iter().enumerate() {
            if let Some(s) = fb.projected[pt.vertex] {
                draw_point(fb, s, pt, (snapshot.triangles.len() + primitive) as u32);
            }
        }
    }

    for glyph in &snapshot.glyphs {
        if let (Some(a), Some(b)) = (project(glyph.a), project(glyph.b)) {
            draw_line(fb, a, b, glyph.color, -0.02 * overlay_scale);
            draw_point_marker(fb, b, [255, 160, 48]);
        }
    }

    for seg in &snapshot.overlay_edges {
        if let (Some(a), Some(b)) = (project(seg.a), project(seg.b)) {
            draw_line(fb, a, b, seg.color, -0.03 * overlay_scale);
        }
    }

    if fb.width >= 80 && fb.height >= 80 {
        let (origin, axes) = axis_markers(cam, fb.width, fb.height, light_canvas);
        for (end, color) in axes {
            draw_line(fb, origin, end, color, -1000.0);
        }
    }
}

fn draw_line(fb: &mut Framebuffer, a: [f32; 3], b: [f32; 3], color: [u8; 3], z_bias: f32) {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let steps = dx.abs().max(dy.abs()).ceil() as usize;
    if steps == 0 {
        return;
    }
    let steps = steps.min(fb.width.max(fb.height) * 2);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = (a[0] + dx * t).round() as isize;
        let y = (a[1] + dy * t).round() as isize;
        if x < 0 || y < 0 || x >= fb.width as isize || y >= fb.height as isize {
            continue;
        }
        let z = a[2] + (b[2] - a[2]) * t + z_bias;
        let idx = (y as usize) * fb.width + (x as usize);
        if z <= fb.depth[idx] {
            if fb.depth[idx].is_infinite() {
                fb.rasterized_pixels += 1;
            }
            fb.depth[idx] = z;
            let off = idx * 3;
            fb.rgb[off] = color[0];
            fb.rgb[off + 1] = color[1];
            fb.rgb[off + 2] = color[2];
        }
    }
}

fn draw_point(fb: &mut Framebuffer, s: [f32; 3], point: &RenderPoint, primitive: u32) {
    let cx = s[0].round() as isize;
    let cy = s[1].round() as isize;
    for dy in -2..=2 {
        for dx in -2..=2 {
            let x = cx + dx;
            let y = cy + dy;
            if x < 0 || y < 0 || x >= fb.width as isize || y >= fb.height as isize {
                continue;
            }
            let idx = (y as usize) * fb.width + (x as usize);
            if s[2] <= fb.depth[idx] {
                if fb.depth[idx].is_infinite() {
                    fb.rasterized_pixels += 1;
                }
                fb.depth[idx] = s[2];
                fb.pick_index[idx] = primitive;
                #[cfg(test)]
                if let Some(legacy) = &mut fb.legacy_picks {
                    legacy[idx] = Some(point.source_cell_id);
                }
                let off = idx * 3;
                fb.rgb[off] = point.color[0];
                fb.rgb[off + 1] = point.color[1];
                fb.rgb[off + 2] = point.color[2];
            }
        }
    }
}

fn draw_point_marker(fb: &mut Framebuffer, s: [f32; 3], color: [u8; 3]) {
    let cx = s[0].round() as isize;
    let cy = s[1].round() as isize;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let x = cx + dx;
            let y = cy + dy;
            if x >= 0 && y >= 0 && x < fb.width as isize && y < fb.height as isize {
                let off = ((y as usize) * fb.width + (x as usize)) * 3;
                fb.rgb[off] = color[0];
                fb.rgb[off + 1] = color[1];
                fb.rgb[off + 2] = color[2];
            }
        }
    }
}

const SLICE_OUTLINE: [u8; 3] = [255, 96, 64];
const CONTOUR_OUTLINE: [u8; 3] = [80, 240, 255];

type AxisEndpoint = ([f32; 3], [u8; 3]);

pub(crate) fn axis_markers(
    camera: &Camera,
    width: usize,
    height: usize,
    light_canvas: bool,
) -> ([f32; 3], [AxisEndpoint; 3]) {
    let eye = [
        camera.distance * camera.pitch.cos() * camera.yaw.cos(),
        camera.distance * camera.pitch.cos() * camera.yaw.sin(),
        camera.distance * camera.pitch.sin(),
    ];
    let forward = norm3([-eye[0], -eye[1], -eye[2]]);
    let right = norm3(cross3(forward, [0.0, 0.0, 1.0]));
    let up = cross3(right, forward);
    let scale = (width as f32 / 1000.0).clamp(1.0, 2.0);
    let inset = (28.0 * scale) as usize;
    let origin = [inset as f32, height.saturating_sub(inset) as f32, 0.0];
    let len = 23.0 * scale;
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let colors = if light_canvas {
        [[148, 42, 39], [39, 104, 61], [34, 80, 149]]
    } else {
        [[235, 85, 85], [95, 220, 110], [95, 155, 245]]
    };
    let endpoints = std::array::from_fn(|index| {
        let direction = axes[index];
        (
            [
                origin[0] + dot3(direction, right) * len,
                origin[1] - dot3(direction, up) * len,
                0.0,
            ],
            colors[index],
        )
    });
    (origin, endpoints)
}

fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm3(a: [f32; 3]) -> [f32; 3] {
    let l = dot3(a, a).sqrt();
    if l > 1e-8 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

fn tri_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    norm3(cross3(sub3(b, a), sub3(c, a)))
}

#[inline]
fn edge(a: [f32; 3], b: [f32; 3], px: f32, py: f32) -> f32 {
    (px - a[0]) * (b[1] - a[1]) - (py - a[1]) * (b[0] - a[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::vtk_xml::parse_vtu_ascii;

    const F_MESH: &str = include_str!("../../../fixtures/phase-02/f-mesh.vtu");
    const F_CUBE: &str = include_str!("../../../fixtures/phase-02/f-cube.vtu");

    #[test]
    fn renders_pressure_and_velocity_on_f_mesh_with_distinct_hashes_and_exact_pick() {
        let ds = Arc::new(parse_vtu_ascii(F_MESH, 1).unwrap());
        let snap_pressure = RenderSnapshot::build(
            ds.clone(),
            None,
            1,
            RenderQuality::Exact,
            Some((Association::Point, "pressure".into())),
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        );
        let snap_velocity = RenderSnapshot::build(
            ds,
            None,
            1,
            RenderQuality::Exact,
            Some((Association::Point, "velocity".into())),
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            true,
        );
        assert!(!snap_velocity.glyphs.is_empty());

        let mut cam = Camera::default();
        cam.reset_to_bounds(snap_pressure.radius);
        let mut fb = Framebuffer::new(320, 240);

        render_snapshot(
            &snap_pressure,
            &cam,
            RepresentationMode::SurfaceWithEdges,
            &mut fb,
        );
        let hash_p = fb.fnv1a_hash();
        assert!(fb.rasterized_pixels > 500);
        let pick_p = fb.pick(&snap_pressure, 160, 120).expect("center hit");
        assert_eq!(pick_p.field_name.as_deref(), Some("pressure"));
        assert!(pick_p.field_value_f64.unwrap().is_finite());

        render_snapshot(
            &snap_velocity,
            &cam,
            RepresentationMode::SurfaceWithEdges,
            &mut fb,
        );
        let hash_v = fb.fnv1a_hash();
        assert_ne!(hash_p, hash_v, "pressure and velocity renders must differ");
        let pick_v = fb.pick(&snap_velocity, 160, 120).expect("center hit");
        assert_eq!(pick_v.field_name.as_deref(), Some("velocity"));
        assert!(pick_v.vector_value_f64.is_some());
    }

    #[test]
    fn moving_surface_keeps_the_visible_faces_and_exact_source_ids() {
        let dataset = Arc::new(parse_vtu_ascii(F_CUBE, 1).unwrap());
        let snapshot = RenderSnapshot::build(
            dataset,
            None,
            1,
            RenderQuality::Exact,
            Some((Association::Point, "pressure".into())),
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        );
        let mut camera = Camera::default();
        camera.reset_to_bounds(snapshot.radius);
        let mut exact = Framebuffer::new(240, 160);
        let mut moving = Framebuffer::new(240, 160);
        for _ in 0..8 {
            render_snapshot(&snapshot, &camera, RepresentationMode::Surface, &mut exact);
            render_on_background(
                &snapshot,
                &camera,
                RepresentationMode::Surface,
                &mut moving,
                [18, 22, 28],
                true,
            );
            assert_eq!(exact.rgb, moving.rgb);
            assert_eq!(exact.pick_index, moving.pick_index);
            camera.orbit(0.45, 0.05);
        }
    }

    #[test]
    fn mesh_edge_pixels_are_continuous_and_nearer_surfaces_occlude_them() {
        let mut fb = Framebuffer::new(32, 8);
        let color = [17, 23, 29];
        for y in 0..fb.height {
            for x in 0..fb.width {
                let z = 3.0 + (x as f32 + 0.5) * 0.01;
                fb.depth[y * fb.width + x] = if (14..20).contains(&x) { z - 0.5 } else { z };
            }
        }
        draw_line(&mut fb, [1.0, 4.0, 3.01], [30.0, 4.0, 3.30], color, -0.0075);
        for x in 1..=30 {
            let offset = (4 * fb.width + x) * 3;
            assert_eq!(fb.rgb[offset..offset + 3] == color, !(14..20).contains(&x));
        }
    }

    #[test]
    fn compact_picking_matches_legacy_for_every_pixel_and_keeps_wide_ids() {
        let wide_id = u64::from(u32::MAX) + 17;
        let mut fb = Framebuffer::new(560, 400);
        fb.legacy_picks = Some(vec![None; fb.width * fb.height]);
        for fixture in [F_MESH, F_CUBE] {
            for (field, glyphs, representation, wide_ids) in [
                (
                    "pressure",
                    false,
                    RepresentationMode::SurfaceWithEdges,
                    false,
                ),
                (
                    "velocity",
                    true,
                    RepresentationMode::SurfaceWithEdges,
                    false,
                ),
                ("velocity", true, RepresentationMode::Points, false),
                ("pressure", false, RepresentationMode::Surface, true),
                ("pressure", false, RepresentationMode::Points, true),
            ] {
                let dataset = Arc::new(parse_vtu_ascii(fixture, 1).unwrap());
                let mut snapshot = RenderSnapshot::build(
                    dataset,
                    None,
                    1,
                    RenderQuality::Exact,
                    Some((Association::Point, field.into())),
                    VectorDisplay::Magnitude,
                    ColorMap::Viridis,
                    glyphs,
                );
                if wide_ids {
                    let snapshot = Arc::make_mut(&mut snapshot);
                    for triangle in &mut snapshot.triangles {
                        triangle.source_cell_id = wide_id;
                    }
                    for point in &mut snapshot.points {
                        point.source_cell_id = wide_id;
                    }
                }
                let mut camera = Camera::default();
                camera.reset_to_bounds(snapshot.radius);
                render_snapshot(&snapshot, &camera, representation, &mut fb);
                let legacy = fb.legacy_picks.as_ref().unwrap();
                assert!(
                    legacy
                        .iter()
                        .flatten()
                        .any(|&id| !wide_ids || id == wide_id)
                );
                for (pixel, &expected) in legacy.iter().enumerate() {
                    assert_eq!(fb.source_cell_at(&snapshot, pixel), expected);
                    if expected.is_some() {
                        let old = expected.and_then(|id| Framebuffer::pick_cell(&snapshot, id));
                        let new = fb.pick(&snapshot, pixel % fb.width, pixel / fb.width);
                        assert_eq!(new, old);
                    }
                }
            }
        }
    }

    #[test]
    fn camera_relative_rendering_preserves_exact_f64_pick_at_extreme_offset() {
        let base = parse_vtu_ascii(F_CUBE, 1).unwrap();
        let offset = 1.0e7_f64;
        let shifted_points: Vec<[f64; 3]> = base
            .points
            .iter()
            .map(|p| [p[0] + offset, p[1] + offset, p[2]])
            .collect();
        let shifted = Arc::new(
            Dataset::new(2, shifted_points, base.cells.clone(), base.fields.to_vec()).unwrap(),
        );
        let snap = RenderSnapshot::build(
            shifted,
            None,
            2,
            RenderQuality::Exact,
            Some((Association::Point, "pressure".into())),
            VectorDisplay::Magnitude,
            ColorMap::Cividis,
            false,
        );
        let mut cam = Camera::default();
        cam.reset_to_bounds(snap.radius);
        let mut fb = Framebuffer::new(240, 180);
        render_snapshot(&snap, &cam, RepresentationMode::Surface, &mut fb);
        let pick = fb.pick(&snap, 120, 90).expect("cube hit at 1e7 offset");
        assert!((pick.world_centroid_f64[0] - (offset + 0.5)).abs() < 1e-9);
        assert!((pick.world_centroid_f64[1] - (offset + 0.5)).abs() < 1e-9);
        assert!((pick.field_value_f64.unwrap() - 135.0).abs() < 1e-9);
    }

    #[test]
    fn a_model_fills_the_view_at_any_size() {
        let covered = |scale: f64, mode: CameraMode| {
            let mut dataset = parse_vtu_ascii(F_CUBE, 1).unwrap();
            dataset.points = dataset
                .points
                .iter()
                .map(|point| point.map(|coordinate| coordinate * scale))
                .collect();
            let snapshot = RenderSnapshot::build(
                Arc::new(dataset),
                None,
                1,
                RenderQuality::Exact,
                Some((Association::Point, "pressure".into())),
                VectorDisplay::Magnitude,
                ColorMap::Viridis,
                false,
            );
            let mut camera = Camera {
                mode,
                ..Camera::default()
            };
            camera.reset_to_bounds(snapshot.radius);
            let mut pixels = Framebuffer::new(320, 240);
            render_snapshot(
                &snapshot,
                &camera,
                RepresentationMode::SurfaceWithEdges,
                &mut pixels,
            );
            let fitted = camera.distance;
            camera.zoom(0.5, snapshot.radius);
            assert!(camera.distance < fitted);
            pixels.rasterized_pixels as f64
        };
        for mode in [CameraMode::Perspective, CameraMode::Orthographic] {
            let unit = covered(1.0, mode);
            assert!(unit > 5_000.0);
            for scale in [0.001, 0.05, 1_000.0] {
                assert!((covered(scale, mode) / unit - 1.0).abs() < 0.02, "{scale}");
            }
        }
    }
}
