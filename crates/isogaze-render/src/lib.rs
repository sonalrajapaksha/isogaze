use std::sync::Arc;

mod bvh;
mod colors;
mod contour;
mod curved;
mod cut;
mod encode;
pub mod gpu;
mod layers;
mod legend;
mod look;
mod mesh;
mod movie;
mod outer_faces;
mod painter;
mod particles;
mod pieces;
mod projection;
mod simpler;
mod smooth;
mod software;
mod streamlines;
mod text;
mod traced;
mod volume;

pub mod appearance;

pub use colors::{ColorDomain, ColorMap, ColorStop, ColorTransfer, RangeMode, field_unit};
pub use contour::OutlineCache;
pub use encode::png_bytes;
pub use layers::{Layer, LayerError, LineLook, Paint, Style};
pub use legend::draw_axis_lines;
pub use look::Opacities;
use mesh::{Coloring, MESH_EDGE, MeshRequest, PLAIN_COLOR};
pub use movie::{
    DEFAULT_MOVIE_FPS, DEFAULT_MOVIE_SECONDS, Movie, MovieFormat, Scene, find_ffmpeg, orbit,
    write_picture,
};
pub use painter::{MOST_PICTURE_SIDE, Painter, Picture, PictureError, PictureRequest};
pub use particles::{
    PARTICLE_FIELD, Particles, TimeStep, opacity_around_particles, step_at, whole_range,
};
pub use projection::{Projection, Tile, world_projection};
pub use smooth::MOST_SMOOTH_TRIANGLES;
pub use software::{
    Framebuffer, PickResult, PickedNode, draw_axes, hash_bytes, pick_primitive,
    render_on_background, render_snapshot, render_view,
};
pub use traced::{StillPicture, TracedModel};
pub use volume::{MOST_SAMPLES, OpacityCurve, Volume, VolumeError, VolumeGrid, VolumeRequest};

use isogaze_core::{
    Association, Dataset, Field, VtkDtype, execution::ExecutionOutput, graph::CancellationToken,
    publication::GraphOutputs,
};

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

impl RepresentationMode {
    pub(crate) fn fills_faces(self) -> bool {
        matches!(self, Self::Surface | Self::SurfaceWithEdges)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lighting {
    pub occlusion: bool,
    pub shadows: bool,
}

impl Lighting {
    pub fn is_on(self) -> bool {
        self.occlusion || self.shadows
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewStyle {
    pub representation: RepresentationMode,
    pub opacity: f32,
    pub background: [u8; 4],
    pub moving: bool,
    pub line_scale: f32,
    pub lighting: Lighting,
}

impl Default for ViewStyle {
    fn default() -> Self {
        Self {
            representation: RepresentationMode::Surface,
            opacity: 1.0,
            background: appearance::LIGHT_VIEWPORT,
            moving: false,
            line_scale: 1.0,
            lighting: Lighting::default(),
        }
    }
}

impl ViewStyle {
    pub fn has_light_background(&self) -> bool {
        self.background[..3].iter().all(|&channel| channel >= 128)
    }

    pub(crate) fn wire_color(&self) -> Option<[u8; 3]> {
        (self.representation == RepresentationMode::Wireframe).then(|| {
            if self.has_light_background() {
                [64, 73, 82]
            } else {
                [180, 210, 240]
            }
        })
    }
}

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

    pub fn fits(self, components: usize) -> bool {
        match self {
            Self::Magnitude | Self::X => true,
            Self::Y => components >= 2,
            Self::Z => components >= 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y_rad: f32,
    pub screen_offset: [f32; 2],
    pub mode: CameraMode,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.65,
            pitch: 0.50,
            distance: 3.1,
            fov_y_rad: 45.0_f32.to_radians(),
            screen_offset: [0.0; 2],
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
        self.screen_offset = [0.0; 2];
    }

    pub fn fit_to_picture(&mut self, radius: f32, [width, height]: [usize; 2]) {
        let half_view = 0.5 * self.fov_y_rad;
        let across = (half_view.tan() * width as f32 / height as f32).atan();
        self.distance = 1.03 * radius / half_view.min(across).sin();
    }
}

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

pub fn evaluate_tuple_scalar(
    field: &Field,
    tuple_idx: usize,
    vector_display: VectorDisplay,
) -> f64 {
    let base = tuple_idx * field.components;
    evaluate_components(field.components, vector_display, |component| {
        field.values.value_f64(base + component).unwrap_or(f64::NAN)
    })
}

pub(crate) fn evaluate_components(
    components: usize,
    vector_display: VectorDisplay,
    value: impl Fn(usize) -> f64,
) -> f64 {
    if components == 1 {
        return value(0);
    }
    if !vector_display.fits(components) {
        return f64::NAN;
    }
    match vector_display {
        VectorDisplay::X => value(0),
        VectorDisplay::Y => value(1),
        VectorDisplay::Z => value(2),
        VectorDisplay::Magnitude => {
            let mut sum_sq = 0.0_f64;
            for component in 0..components {
                let v = value(component);
                if !v.is_finite() {
                    return f64::NAN;
                }
                sum_sq += v * v;
            }
            sum_sq.sqrt()
        }
    }
}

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

pub(crate) const ONE_PIXEL: u8 = 8;

#[derive(Debug, Clone, Copy)]
pub struct RenderTri {
    vertices: [u32; 3],
    pub normal: [f32; 3],
    pub color: [u8; 3],
    pub opacity: u8,
    pub layer: u32,
    pub source_cell_id: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderSegment {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub color: [u8; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeKind {
    Skin,
    Shell,
    Line,
}

#[derive(Debug, Clone, Copy)]
struct RenderEdge {
    vertices: [u32; 2],
    color: [u8; 3],
    opacity: u8,
    kind: EdgeKind,
    width: u8,
}

#[derive(Debug, Clone, Copy)]
pub struct RenderPoint {
    vertex: u32,
    pub color: [u8; 3],
    pub opacity: u8,
    pub layer: u32,
    pub source_cell_id: u64,
}

#[derive(Debug, Clone)]
pub struct RenderSnapshot {
    pub project_revision: u64,
    pub source_generation: u64,
    pub quality: RenderQuality,
    pub decimation_stride: usize,
    pub origin_f64: [f64; 3],
    pub radius: f32,
    pub bounds: Option<DatasetBounds>,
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
    pub layers: Vec<Layer>,
    pub opacities: Opacities,
    pub volume: Option<Arc<Volume>>,
    pub(crate) smooth_normals: Option<Arc<Vec<[u32; 3]>>>,
    is_simpler: bool,
    simpler: Option<Arc<RenderSnapshot>>,
    pub estimated_bytes: usize,
}

impl RenderSnapshot {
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
        let frame = dataset_bounds(&dataset);
        Self::build_in_frame(
            frame,
            dataset,
            outputs,
            project_revision,
            quality,
            active_field,
            vector_display,
            color_transfer,
            show_velocity_glyphs,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn build_in_frame(
        frame: Option<DatasetBounds>,
        dataset: Arc<Dataset>,
        outputs: Option<&GraphOutputs>,
        project_revision: u64,
        quality: RenderQuality,
        active_field: Option<(Association, String)>,
        vector_display: VectorDisplay,
        color_transfer: impl Into<ColorTransfer>,
        show_velocity_glyphs: bool,
    ) -> Arc<Self> {
        SnapshotRequest {
            frame,
            dataset,
            outputs,
            project_revision,
            quality,
            active_field,
            vector_display,
            color_transfer: color_transfer.into(),
            show_velocity_glyphs,
            is_rough: false,
        }
        .build(&CancellationToken::default())
        .expect("a build that nobody can cancel ends with a snapshot")
    }
}

pub struct SnapshotRequest<'a> {
    pub frame: Option<DatasetBounds>,
    pub dataset: Arc<Dataset>,
    pub outputs: Option<&'a GraphOutputs>,
    pub project_revision: u64,
    pub quality: RenderQuality,
    pub active_field: Option<(Association, String)>,
    pub vector_display: VectorDisplay,
    pub color_transfer: ColorTransfer,
    pub show_velocity_glyphs: bool,
    pub is_rough: bool,
}

impl SnapshotRequest<'_> {
    pub fn build(self, cancellation: &CancellationToken) -> Option<Arc<RenderSnapshot>> {
        let Self {
            frame,
            dataset,
            outputs,
            project_revision,
            quality,
            active_field,
            vector_display,
            color_transfer,
            show_velocity_glyphs,
            is_rough,
        } = self;
        let bounds = frame.unwrap_or(DatasetBounds {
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

        let mesh = MeshRequest {
            dataset: &dataset,
            origin,
            stride,
            coloring: match field_ref {
                Some(field) => Coloring::Field {
                    field,
                    display: vector_display,
                    colors: &color_transfer,
                    domain: color_domain,
                },
                None => Coloring::Solid(PLAIN_COLOR),
            },
            opacity: u8::MAX,
            line_width: ONE_PIXEL,
            layer: 0,
            rough_radius: is_rough.then_some(f64::from(bounds.radius)),
            cancellation: Some(cancellation),
        }
        .build();
        if cancellation.is_cancelled() {
            return None;
        }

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

        let mesh::Mesh {
            vertices: positions,
            triangles,
            edges,
            points,
        } = mesh;
        let mut snapshot = RenderSnapshot {
            project_revision,
            source_generation: dataset.source_generation,
            quality,
            decimation_stride: stride,
            origin_f64: origin,
            radius: bounds.radius,
            bounds: dataset_bounds(&dataset),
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
            layers: Vec::new(),
            opacities: Opacities::default(),
            volume: None,
            smooth_normals: None,
            is_simpler: is_rough,
            simpler: None,
            estimated_bytes: 0,
        };
        snapshot.count_bytes();
        Some(Arc::new(snapshot))
    }
}

impl RenderSnapshot {
    pub fn visible_color_range_is_sampled(&self) -> bool {
        self.color_transfer.range_mode == RangeMode::Visible && self.decimation_stride > 1
    }

    pub fn scalar_color(&self, value: f64) -> [u8; 3] {
        self.color_transfer.lookup(value, self.color_domain)
    }

    pub(crate) fn primitive_count(&self) -> usize {
        self.triangles.len() + self.points.len()
    }

    pub(crate) fn has_see_through(&self, style: &ViewStyle) -> bool {
        style.opacity < 1.0 || self.is_see_through()
    }

    pub(crate) fn is_see_through(&self) -> bool {
        let partly = 1..u8::MAX;
        self.triangles
            .iter()
            .any(|triangle| partly.contains(&triangle.opacity))
            || self.edges.iter().any(|edge| partly.contains(&edge.opacity))
            || self
                .points
                .iter()
                .any(|point| partly.contains(&point.opacity))
    }

    fn shows_edge(&self, kind: EdgeKind, representation: RepresentationMode) -> bool {
        match representation {
            RepresentationMode::Points => false,
            RepresentationMode::Surface => kind == EdgeKind::Line,
            RepresentationMode::SurfaceWithEdges => {
                kind == EdgeKind::Line
                    || !(self.is_simpler || self.hides_skin && kind == EdgeKind::Skin)
            }
            RepresentationMode::Wireframe => true,
        }
    }

    fn is_vertex_cell(&self, point: &RenderPoint) -> bool {
        let shown = match (point.layer as usize).checked_sub(1) {
            None => &self.dataset,
            Some(layer) if self.layers[layer].style.point_radius.is_none() => {
                &self.layers[layer].dataset
            }
            Some(_) => return false,
        };
        shown.cells.types.get(point.source_cell_id as usize) == Some(&1)
    }

    fn shows_point(&self, point: &RenderPoint, representation: RepresentationMode) -> bool {
        representation == RepresentationMode::Points || self.is_vertex_cell(point)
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
    !outer_faces::faces_of(cell_type).is_empty()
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
    if let Some((_, weights)) = curved::cell_middle(dataset.cells.types[cell_idx]) {
        return curved::place(dataset, verts, &weights);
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
    vertices: [u32; 3],
    (color, source_cell_id): ([u8; 3], u64),
) -> RenderTri {
    let [a, b, c] = vertices.map(|vertex| positions[vertex as usize]);
    RenderTri {
        vertices,
        normal: tri_normal(a, b, c),
        color,
        opacity: u8::MAX,
        layer: 0,
        source_cell_id,
    }
}

fn mesh_edge(vertices: [u32; 2]) -> RenderEdge {
    RenderEdge {
        vertices,
        color: MESH_EDGE,
        opacity: u8::MAX,
        kind: EdgeKind::Skin,
        width: ONE_PIXEL,
    }
}

#[cfg(test)]
pub fn map_scalar_color(val: f64, min: f64, max: f64, colormap: ColorMap) -> [u8; 3] {
    ColorTransfer::from(colormap).lookup(
        val,
        ColorDomain {
            range: [min, max],
            log: false,
            ends_hold: false,
            message: None,
        },
    )
}

pub(crate) const GLYPH_LIFT: f32 = 0.02;
pub(crate) const OVERLAY_LIFT: f32 = 0.03;
pub(crate) const GLYPH_TIP: [u8; 3] = [255, 160, 48];
const SLICE_OUTLINE: [u8; 3] = [255, 96, 64];
const CONTOUR_OUTLINE: [u8; 3] = [80, 240, 255];

type AxisEndpoint = ([f32; 3], [u8; 3]);

pub fn axis_markers(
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
    let largest = a
        .iter()
        .fold(0.0_f32, |largest, part| largest.max(part.abs()));
    if largest <= 0.0 || !largest.is_finite() {
        return [0.0, 0.0, 1.0];
    }
    let scaled = a.map(|part| part / largest);
    let length = dot3(scaled, scaled).sqrt();
    scaled.map(|part| part / length)
}

fn tri_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f32; 3] {
    norm3(cross3(norm3(sub3(b, a)), norm3(sub3(c, a))))
}
