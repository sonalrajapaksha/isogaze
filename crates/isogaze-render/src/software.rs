use crate::{
    Association, Camera, EdgeKind, Field, Paint, Projection, RenderPoint, RenderQuality,
    RenderSnapshot, RepresentationMode, VectorDisplay, ViewStyle, axis_markers, cell_centroid_f64,
    cell_display_scalar, dot3,
};
use std::ops::Range;

pub const LIGHT: [f32; 3] = [0.450_586, 0.350_456, 0.821_068];
pub const AMBIENT: f32 = 0.38;
pub const PEELED_LAYERS: usize = 8;
const NO_PICK: u32 = u32::MAX;
const TRIANGLES_FOR_THREADS: usize = 20_000;

#[derive(Debug, Clone, PartialEq)]
pub struct PickResult {
    pub layer: usize,
    pub cell_id: u64,
    pub cell_type: u8,
    pub piece_of: Option<u64>,
    pub node: Option<PickedNode>,
    pub world_centroid_f64: [f64; 3],
    pub field_name: Option<String>,
    pub field_association: Option<Association>,
    pub field_value_f64: Option<f64>,
    pub vector_value_f64: Option<[f64; 3]>,
    pub source_generation: u64,
    pub from_preview: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickedNode {
    pub id: u64,
    pub is_middle: bool,
    pub place: [f64; 3],
}

impl PickedNode {
    pub fn label(&self) -> String {
        if self.is_middle {
            format!("{} (middle node)", self.id)
        } else {
            self.id.to_string()
        }
    }
}

impl PickResult {
    pub fn with_nearest_node(
        mut self,
        snapshot: &RenderSnapshot,
        camera: &Camera,
        at: [f32; 2],
        size: [usize; 2],
    ) -> Self {
        let dataset = match self.layer.checked_sub(1) {
            None => &snapshot.dataset,
            Some(layer) => match snapshot.layers.get(layer) {
                Some(layer) => &layer.dataset,
                None => return self,
            },
        };
        let projection = Projection::new(camera, snapshot.radius, size);
        let click: [f32; 2] = std::array::from_fn(|axis| at[axis] * size[axis] as f32);
        let corners = isogaze_core::shape::element(self.cell_type)
            .map_or(usize::MAX, |element| element.corners);
        self.node = crate::outer_faces::corners_of(&dataset.cells, self.cell_id as usize)
            .iter()
            .enumerate()
            .filter_map(|(index, &id)| {
                let place = dataset.points[id as usize];
                let [x, y, depth] = projection.pixel(std::array::from_fn(|axis| {
                    (place[axis] - snapshot.origin_f64[axis]) as f32
                }))?;
                let node = PickedNode {
                    id,
                    is_middle: index >= corners,
                    place,
                };
                Some(((x - click[0]).hypot(y - click[1]), depth, node))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
            .map(|(_, _, node)| node);
        self
    }
}

pub struct Framebuffer {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
    pub alpha: Vec<u8>,
    pub depth: Vec<f32>,
    pick_index: Vec<u32>,
    projected: Vec<Option<[f32; 3]>>,
    pub rasterized_pixels: usize,
}

impl Framebuffer {
    pub fn new(width: usize, height: usize) -> Self {
        let count = width * height;
        Self {
            width,
            height,
            rgb: vec![0; count * 3],
            alpha: vec![u8::MAX; count],
            depth: vec![f32::INFINITY; count],
            pick_index: vec![NO_PICK; count],
            projected: Vec::new(),
            rasterized_pixels: 0,
        }
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let pixels = width * height;
        self.width = width;
        self.height = height;
        self.rgb.resize(3 * pixels, 0);
        self.alpha.resize(pixels, u8::MAX);
        self.depth.resize(pixels, f32::INFINITY);
        self.pick_index.resize(pixels, NO_PICK);
    }

    pub fn clear(&mut self, [red, green, blue, alpha]: [u8; 4]) {
        for pixel in self.rgb.chunks_exact_mut(3) {
            pixel.copy_from_slice(&[red, green, blue]);
        }
        self.alpha.fill(alpha);
        self.depth.fill(f32::INFINITY);
        self.pick_index.fill(NO_PICK);
        self.rasterized_pixels = 0;
    }

    pub fn pick(&self, snapshot: &RenderSnapshot, x: usize, y: usize) -> Option<PickResult> {
        if x >= self.width || y >= self.height {
            return None;
        }
        pick_primitive(snapshot, self.primitive_at(x, y)?)
    }

    pub fn primitive_at(&self, x: usize, y: usize) -> Option<u32> {
        let index = self.pick_index[y * self.width + x];
        (index != NO_PICK).then_some(index)
    }

    pub fn fnv1a_hash(&self) -> u64 {
        hash_bytes(&self.rgb)
    }
}

pub fn hash_bytes(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

pub fn pick_primitive(snapshot: &RenderSnapshot, primitive: u32) -> Option<PickResult> {
    let index = primitive as usize;
    let (layer, cell_id) = match snapshot.triangles.get(index) {
        Some(triangle) => (triangle.layer, triangle.source_cell_id),
        None => {
            let point: &RenderPoint = snapshot.points.get(index - snapshot.triangles.len())?;
            (point.layer, point.source_cell_id)
        }
    };
    pick_cell(snapshot, layer as usize, cell_id)
}

pub fn pick_cell(snapshot: &RenderSnapshot, layer: usize, cell_id: u64) -> Option<PickResult> {
    let cell_idx = usize::try_from(cell_id).ok()?;
    let (dataset, shown_field, display) = match layer.checked_sub(1) {
        None => (
            &snapshot.dataset,
            snapshot.active_field.clone(),
            snapshot.vector_display,
        ),
        Some(index) => {
            let layer = snapshot.layers.get(index)?;
            match &layer.style.paint {
                Paint::Solid(_) => (&layer.dataset, None, snapshot.vector_display),
                Paint::Field {
                    association,
                    name,
                    display,
                    ..
                } => (&layer.dataset, Some((*association, name.clone())), *display),
            }
        }
    };
    if cell_idx >= dataset.cells.types.len() {
        return None;
    }
    let start = if cell_idx == 0 {
        0
    } else {
        dataset.cells.offsets[cell_idx - 1] as usize
    };
    let end = dataset.cells.offsets[cell_idx] as usize;
    let verts = &dataset.cells.connectivity[start..end];
    let world_centroid_f64 = cell_centroid_f64(dataset, cell_idx);

    let active_field = shown_field
        .as_ref()
        .and_then(|(assoc, name)| dataset.field(*assoc, name));

    let (field_name, field_association, field_value_f64, vector_value_f64) = match active_field {
        Some(f) => {
            let middle = crate::curved::cell_middle(dataset.cells.types[cell_idx])
                .filter(|_| f.association == Association::Point);
            let scalar = match &middle {
                Some((_, weights)) => crate::curved::scalar(f, verts, weights, display),
                None => cell_display_scalar(f, cell_idx, verts, display),
            };
            let vec3 = if f.components == 3 {
                match f.association {
                    Association::Cell => read_vec3_f64(f, cell_idx),
                    Association::Point => match &middle {
                        Some((_, weights)) => Some(
                            [VectorDisplay::X, VectorDisplay::Y, VectorDisplay::Z]
                                .map(|axis| crate::curved::scalar(f, verts, weights, axis)),
                        ),
                        None => average_vec3_f64(f, verts),
                    },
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
        layer,
        cell_id,
        cell_type: dataset.cells.types[cell_idx],
        piece_of: dataset
            .pieces_of
            .as_ref()
            .map(|cells| u64::from(cells[cell_idx])),
        node: None,
        world_centroid_f64,
        field_name,
        field_association,
        field_value_f64,
        vector_value_f64,
        source_generation: dataset.source_generation,
        from_preview: snapshot.quality == RenderQuality::Preview,
    })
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

pub fn render_snapshot(
    snapshot: &RenderSnapshot,
    camera: &Camera,
    representation: RepresentationMode,
    fb: &mut Framebuffer,
) {
    render_on_background(snapshot, camera, representation, fb, [18, 22, 28], false);
}

pub fn render_on_background(
    snapshot: &RenderSnapshot,
    camera: &Camera,
    representation: RepresentationMode,
    fb: &mut Framebuffer,
    [red, green, blue]: [u8; 3],
    moving: bool,
) {
    let style = ViewStyle {
        representation,
        background: [red, green, blue, u8::MAX],
        moving,
        ..ViewStyle::default()
    };
    render_view(snapshot, camera, &style, fb);
    draw_axes(fb, camera, style.has_light_background());
}

pub fn render_view(
    snapshot: &RenderSnapshot,
    camera: &Camera,
    style: &ViewStyle,
    fb: &mut Framebuffer,
) {
    let projection = Projection::new(camera, snapshot.radius, [fb.width, fb.height]);
    render_projected(snapshot, camera, &projection, style, 0, fb);
}

pub(crate) fn render_projected(
    snapshot: &RenderSnapshot,
    camera: &Camera,
    projection: &Projection,
    style: &ViewStyle,
    sample: u32,
    fb: &mut Framebuffer,
) {
    fb.clear(style.background);
    if snapshot.primitive_count() >= NO_PICK as usize || fb.width == 0 || fb.height == 0 {
        return;
    }
    let mut projected = std::mem::take(&mut fb.projected);
    projected.clear();
    projected.extend(
        snapshot
            .vertices
            .iter()
            .map(|&vertex| projection.pixel(vertex)),
    );
    let scene = Scene {
        snapshot,
        projection,
        style,
        projected: &projected,
        width: fb.width,
        height: fb.height,
        culls_backs: style.moving && camera.distance > snapshot.radius,
        march: march_steps(sample, style.moving),
    };
    let threads = if snapshot.triangles.len() >= TRIANGLES_FOR_THREADS {
        std::thread::available_parallelism().map_or(1, usize::from)
    } else {
        1
    };
    let rows = fb.height.div_ceil(threads);
    let has_surfaces = snapshot.has_see_through(style);
    let bands = fb
        .rgb
        .chunks_mut(rows * fb.width * 3)
        .zip(fb.alpha.chunks_mut(rows * fb.width))
        .zip(fb.depth.chunks_mut(rows * fb.width))
        .zip(fb.pick_index.chunks_mut(rows * fb.width))
        .enumerate()
        .map(|(index, (((rgb, alpha), depth), pick))| Band {
            rows: index * rows..((index + 1) * rows).min(scene.height),
            rgb,
            alpha,
            depth,
            pick,
        });
    let draw = |mut band: Band<'_>| {
        band.draw_solid(&scene);
        if has_surfaces || snapshot.volume.is_some() {
            band.draw_layers(&scene, has_surfaces);
        }
    };
    if threads == 1 {
        bands.for_each(draw);
    } else {
        std::thread::scope(|scope| {
            for band in bands {
                scope.spawn(|| draw(band));
            }
        });
    }
    fb.projected = projected;
    fb.rasterized_pixels = fb.depth.iter().filter(|depth| depth.is_finite()).count();
}

pub(crate) fn render_lines(
    snapshot: &RenderSnapshot,
    projection: &Projection,
    style: &ViewStyle,
    fb: &mut Framebuffer,
) {
    fb.clear([0; 4]);
    let projected: Vec<_> = snapshot
        .vertices
        .iter()
        .map(|&vertex| projection.pixel(vertex))
        .collect();
    let scene = Scene {
        snapshot,
        projection,
        style,
        projected: &projected,
        width: fb.width,
        height: fb.height,
        culls_backs: false,
        march: march_steps(0, false),
    };
    let rows = 0..fb.height;
    let mut put = |pixel: usize, fragment: Fragment| {
        let nearest = &mut fb.depth[pixel];
        if fragment.depth <= *nearest {
            *nearest = fragment.depth;
            fb.rgb[pixel * 3..pixel * 3 + 3].copy_from_slice(&fragment.color);
            fb.alpha[pixel] = (fragment.opacity * 255.0).round() as u8;
        }
    };
    for solid in [false, true] {
        scene.draw_edges(&rows, solid, &mut put);
        scene.draw_points(&rows, solid, &mut put);
    }
    scene.draw_overlays(&rows, &mut put);
}

struct Scene<'a> {
    snapshot: &'a RenderSnapshot,
    projection: &'a Projection,
    style: &'a ViewStyle,
    projected: &'a [Option<[f32; 3]>],
    width: usize,
    height: usize,
    culls_backs: bool,
    march: (f32, f32),
}

#[derive(Clone, Copy)]
struct Fragment {
    depth: f32,
    color: [u8; 3],
    opacity: f32,
    order: u32,
    wins_ties: bool,
}

struct Band<'a> {
    rows: Range<usize>,
    rgb: &'a mut [u8],
    alpha: &'a mut [u8],
    depth: &'a mut [f32],
    pick: &'a mut [u32],
}

#[derive(Clone, Copy)]
struct Layer {
    depth: f32,
    order: u32,
    color: [u8; 3],
    opacity: f32,
}

const NO_LAYER: Layer = Layer {
    depth: f32::INFINITY,
    order: NO_PICK,
    color: [0; 3],
    opacity: 0.0,
};

impl Band<'_> {
    fn draw_solid(&mut self, scene: &Scene<'_>) {
        let pickable = scene.snapshot.primitive_count() as u32;
        scene.draw(self.rows.clone(), true, |pixel, fragment| {
            let nearest = &mut self.depth[pixel];
            if fragment.depth < *nearest || (fragment.wins_ties && fragment.depth == *nearest) {
                *nearest = fragment.depth;
                self.rgb[pixel * 3..pixel * 3 + 3].copy_from_slice(&fragment.color);
                self.alpha[pixel] = u8::MAX;
                if fragment.order < pickable {
                    self.pick[pixel] = fragment.order;
                }
            }
        });
    }

    fn draw_layers(&mut self, scene: &Scene<'_>, has_surfaces: bool) {
        let pixels = self.depth.len();
        let pickable = scene.snapshot.primitive_count() as u32;
        let mut behind = vec![(f32::NEG_INFINITY, 0_u32); pixels];
        let mut found = vec![NO_LAYER; pixels];
        let mut front = vec![[0.0_f32; 4]; pixels];
        let mut picked = vec![false; pixels];
        let layers = if has_surfaces { PEELED_LAYERS } else { 0 };
        for _ in 0..layers {
            found.fill(NO_LAYER);
            scene.draw(self.rows.clone(), false, |pixel, fragment| {
                let key = (fragment.depth, fragment.order);
                let nearest = &mut found[pixel];
                if fragment.depth < self.depth[pixel]
                    && key > behind[pixel]
                    && key < (nearest.depth, nearest.order)
                {
                    *nearest = Layer {
                        depth: fragment.depth,
                        order: fragment.order,
                        color: fragment.color,
                        opacity: fragment.opacity,
                    };
                }
            });
            let mut any = false;
            for (pixel, layer) in found.iter().enumerate() {
                let start = behind[pixel].0;
                if start != f32::INFINITY {
                    self.march(scene, pixel, [start, layer.depth], &mut front[pixel]);
                }
                if layer.order == NO_PICK {
                    behind[pixel] = (f32::INFINITY, NO_PICK);
                    continue;
                }
                any = true;
                behind[pixel] = (layer.depth, layer.order);
                blend_under(&mut front[pixel], layer.color, layer.opacity);
                if !picked[pixel] && layer.order < pickable {
                    picked[pixel] = true;
                    self.pick[pixel] = layer.order;
                }
            }
            if !any {
                break;
            }
        }
        for (pixel, front) in front.iter_mut().enumerate() {
            let start = behind[pixel].0;
            if start != f32::INFINITY {
                self.march(scene, pixel, [start, f32::INFINITY], front);
            }
            self.put_in_front(pixel, *front);
        }
    }

    fn march(&self, scene: &Scene<'_>, pixel: usize, [from, to]: [f32; 2], front: &mut [f32; 4]) {
        if let Some(volume) = &scene.snapshot.volume {
            let x = (pixel % scene.width) as f32 + 0.5;
            let y = (self.rows.start + pixel / scene.width) as f32 + 0.5;
            let reach = [from.max(scene.projection.near), to.min(self.depth[pixel])];
            volume.march(scene.projection.ray(x, y), reach, scene.march, front);
        }
    }

    fn put_in_front(&mut self, pixel: usize, front: [f32; 4]) {
        if front[3] <= 0.0 {
            return;
        }
        let behind = f32::from(self.alpha[pixel]) / 255.0 * (1.0 - front[3]);
        let alpha = front[3] + behind;
        for (channel, front) in self.rgb[pixel * 3..pixel * 3 + 3].iter_mut().zip(front) {
            let mixed = (front + behind * f32::from(*channel) / 255.0) / alpha;
            *channel = (mixed * 255.0).round() as u8;
        }
        self.alpha[pixel] = (alpha * 255.0).round() as u8;
    }
}

pub(crate) fn march_steps(sample: u32, moving: bool) -> (f32, f32) {
    let offset = if sample == 0 {
        0.5
    } else {
        crate::gpu::radical_inverse(sample, 5)
    };
    (if moving { 2.0 } else { 1.0 }, offset)
}

pub(crate) fn blend_under(front: &mut [f32; 4], color: [u8; 3], opacity: f32) {
    let share = (1.0 - front[3]) * opacity;
    for (sum, channel) in front.iter_mut().zip(color) {
        *sum += share * f32::from(channel) / 255.0;
    }
    front[3] += share;
}

pub fn shade(color: [u8; 3], normal: [f32; 3]) -> [u8; 3] {
    let light = AMBIENT + (1.0 - AMBIENT) * dot3(normal, LIGHT).abs();
    color.map(|channel| (f32::from(channel) * light).min(255.0) as u8)
}

impl Scene<'_> {
    fn draw(&self, rows: Range<usize>, solid: bool, mut put: impl FnMut(usize, Fragment)) {
        self.draw_triangles(&rows, solid, &mut put);
        self.draw_edges(&rows, solid, &mut put);
        self.draw_points(&rows, solid, &mut put);
        if solid {
            self.draw_overlays(&rows, &mut put);
        }
    }

    fn opacity(&self, own: u8, solid: bool) -> Option<f32> {
        let opacity = f32::from(own) / 255.0 * self.style.opacity;
        (opacity > 0.0 && (opacity >= 1.0) == solid).then_some(opacity)
    }

    fn draw_triangles(
        &self,
        rows: &Range<usize>,
        solid: bool,
        put: &mut impl FnMut(usize, Fragment),
    ) {
        let types = &self.snapshot.dataset.cells.types;
        for (order, triangle) in self.snapshot.triangles.iter().enumerate() {
            if !self.style.representation.fills_faces()
                && order < self.snapshot.first_contour_triangle
            {
                continue;
            }
            let Some(opacity) = self.opacity(triangle.opacity, solid) else {
                continue;
            };
            let [Some(a), Some(b), Some(c)] = triangle
                .vertices
                .map(|vertex| self.projected[vertex as usize])
            else {
                continue;
            };
            let span = |axis: usize, last: usize| {
                let low = (a[axis].min(b[axis]).min(c[axis]) - 0.5).ceil().max(0.0);
                let high = (a[axis].max(b[axis]).max(c[axis]) - 0.5).floor();
                (low as usize, high.min(last as f32))
            };
            let (left, right) = span(0, self.width - 1);
            let (top, bottom) = span(1, self.height - 1);
            if right < left as f32 || bottom < top as f32 {
                continue;
            }
            let (right, bottom) = (right as usize, bottom as usize);
            let (top, bottom) = (top.max(rows.start), (bottom + 1).min(rows.end));
            if top >= bottom {
                continue;
            }
            let area = edge(a, b, c[0], c[1]);
            if area.abs() < 1e-4 {
                continue;
            }
            if self.culls_backs
                && solid
                && order < self.snapshot.first_contour_triangle
                && triangle.layer == 0
                && area < 0.0
                && matches!(
                    types.get(triangle.source_cell_id as usize),
                    Some(10 | 12 | 14)
                )
            {
                continue;
            }
            let inverse = 1.0 / area;
            let flat_color = shade(triangle.color, triangle.normal);
            let is_smooth = self.snapshot.smooth_normals.is_some();
            for y in top..bottom {
                let py = y as f32 + 0.5;
                for x in left..=right {
                    let px = x as f32 + 0.5;
                    let weights = [
                        edge(b, c, px, py) * inverse,
                        edge(c, a, px, py) * inverse,
                        edge(a, b, px, py) * inverse,
                    ];
                    if weights.iter().all(|&weight| weight >= 0.0) {
                        let depths = [a[2], b[2], c[2]];
                        let color = if is_smooth {
                            let weights = self.projection.surface_weights(weights, depths);
                            shade(triangle.color, self.snapshot.normal_at(order, weights))
                        } else {
                            flat_color
                        };
                        put(
                            (y - rows.start) * self.width + x,
                            Fragment {
                                depth: self.projection.weighted_depth(weights, depths),
                                color,
                                opacity,
                                order: order as u32,
                                wins_ties: false,
                            },
                        );
                    }
                }
            }
        }
    }

    fn draw_edges(&self, rows: &Range<usize>, solid: bool, put: &mut impl FnMut(usize, Fragment)) {
        let representation = self.style.representation;
        let first_order = self.snapshot.primitive_count() as u32;
        for (index, segment) in self.snapshot.edges.iter().enumerate() {
            if !self.snapshot.shows_edge(segment.kind, representation) {
                continue;
            }
            let Some(opacity) = self.opacity(segment.opacity, solid) else {
                continue;
            };
            let [Some(a), Some(b)] = segment
                .vertices
                .map(|vertex| self.projected[vertex as usize])
            else {
                continue;
            };
            let span = (a[0] - b[0]).abs().max((a[1] - b[1]).abs());
            if self.style.moving
                && segment.kind != EdgeKind::Line
                && representation == RepresentationMode::SurfaceWithEdges
                && span < 1.0
            {
                continue;
            }
            let lift =
                ((a[2] - b[2]).abs() / span.max(1.0) * 0.75).max(self.projection.least_edge_offset);
            let color = match self.style.wire_color() {
                Some(color) if segment.kind != EdgeKind::Line => color,
                _ => segment.color,
            };
            let width = f32::from(segment.width) / 8.0 * self.style.line_scale;
            self.draw_line(rows, [a, b], width, -lift, put, |depth| Fragment {
                depth,
                color,
                opacity,
                order: first_order + index as u32,
                wins_ties: true,
            });
        }
    }

    fn draw_points(&self, rows: &Range<usize>, solid: bool, put: &mut impl FnMut(usize, Fragment)) {
        for (index, point) in self.snapshot.points.iter().enumerate() {
            if !self.snapshot.shows_point(point, self.style.representation) {
                continue;
            }
            let Some(opacity) = self.opacity(point.opacity, solid) else {
                continue;
            };
            if let Some(at) = self.projected[point.vertex as usize] {
                let size = 5.0 * self.style.line_scale;
                self.draw_square(
                    rows,
                    at,
                    size,
                    put,
                    Fragment {
                        depth: at[2],
                        color: point.color,
                        opacity,
                        order: (self.snapshot.triangles.len() + index) as u32,
                        wins_ties: true,
                    },
                );
            }
        }
    }

    fn draw_overlays(&self, rows: &Range<usize>, put: &mut impl FnMut(usize, Fragment)) {
        let scale = self.projection.overlay_scale;
        let overlay = |color: [u8; 3]| {
            move |depth: f32| Fragment {
                depth,
                color,
                opacity: 1.0,
                order: NO_PICK,
                wins_ties: true,
            }
        };
        let width = self.style.line_scale;
        for glyph in &self.snapshot.glyphs {
            let ends = [glyph.a, glyph.b].map(|end| self.projection.pixel(end));
            if let [Some(a), Some(b)] = ends {
                let lift = -crate::GLYPH_LIFT * scale;
                self.draw_line(rows, [a, b], width, lift, put, overlay(glyph.color));
                let tip = overlay(crate::GLYPH_TIP)(b[2] + lift);
                self.draw_square(rows, b, 3.0 * width, put, tip);
            }
        }
        for segment in &self.snapshot.overlay_edges {
            let ends = [segment.a, segment.b].map(|end| self.projection.pixel(end));
            if let [Some(a), Some(b)] = ends {
                let lift = -crate::OVERLAY_LIFT * scale;
                self.draw_line(rows, [a, b], width, lift, put, overlay(segment.color));
            }
        }
    }

    fn draw_line(
        &self,
        rows: &Range<usize>,
        [a, b]: [[f32; 3]; 2],
        width: f32,
        lift: f32,
        put: &mut impl FnMut(usize, Fragment),
        fragment: impl Fn(f32) -> Fragment,
    ) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let span = dx.abs().max(dy.abs());
        let Some((from, to)) =
            visible_share([a, b], [self.width as f32, self.height as f32], width)
        else {
            return;
        };
        let is_steep = dy.abs() > dx.abs();
        let across = (width * (1.0 + (dx.abs().min(dy.abs()) / span.max(1e-6)).powi(2)).sqrt())
            .round()
            .max(1.0) as isize;
        let first = (from * span).floor() as usize;
        let last = (to * span).ceil() as usize;
        for step in first..=last {
            let t = if span > 0.0 {
                (step as f32 / span).min(1.0)
            } else {
                0.0
            };
            let depth = self
                .projection
                .weighted_depth([1.0 - t, t, 0.0], [a[2], b[2], 1.0])
                + lift;
            let (x, y) = (a[0] + dx * t, a[1] + dy * t);
            for side in 0..across {
                let shift = side as f32 - 0.5 * (across - 1) as f32;
                let (x, y) = if is_steep {
                    (x + shift, y)
                } else {
                    (x, y + shift)
                };
                self.put_pixel(rows, x.floor(), y.floor(), put, fragment(depth));
            }
        }
    }

    fn draw_square(
        &self,
        rows: &Range<usize>,
        at: [f32; 3],
        size: f32,
        put: &mut impl FnMut(usize, Fragment),
        fragment: Fragment,
    ) {
        let first = |center: f32| (center - 0.5 * size - 0.5).ceil().max(0.0);
        let last = |center: f32| (center + 0.5 * size - 0.5).ceil();
        let (left, right) = (first(at[0]), last(at[0]).min(self.width as f32));
        let (top, bottom) = (first(at[1]), last(at[1]).min(self.height as f32));
        for y in top as usize..bottom.max(0.0) as usize {
            for x in left as usize..right.max(0.0) as usize {
                self.put_pixel(rows, x as f32, y as f32, put, fragment);
            }
        }
    }

    fn put_pixel(
        &self,
        rows: &Range<usize>,
        x: f32,
        y: f32,
        put: &mut impl FnMut(usize, Fragment),
        fragment: Fragment,
    ) {
        if x < 0.0 || y < rows.start as f32 || x >= self.width as f32 || y >= rows.end as f32 {
            return;
        }
        put(
            (y as usize - rows.start) * self.width + x as usize,
            fragment,
        );
    }
}

fn visible_share([a, b]: [[f32; 3]; 2], size: [f32; 2], width: f32) -> Option<(f32, f32)> {
    let (mut from, mut to) = (0.0_f32, 1.0_f32);
    for axis in 0..2 {
        let (start, delta) = (a[axis], b[axis] - a[axis]);
        let (low, high) = (-width - 1.0, size[axis] + width + 1.0);
        if delta == 0.0 {
            if start < low || start > high {
                return None;
            }
            continue;
        }
        let (enter, leave) = ((low - start) / delta, (high - start) / delta);
        from = from.max(enter.min(leave));
        to = to.min(enter.max(leave));
    }
    (from <= to).then_some((from, to))
}

pub fn draw_axes(fb: &mut Framebuffer, camera: &Camera, light_canvas: bool) {
    if fb.width < 80 || fb.height < 80 {
        return;
    }
    let (origin, axes) = axis_markers(camera, fb.width, fb.height, light_canvas);
    for (end, color) in axes {
        let (dx, dy) = (end[0] - origin[0], end[1] - origin[1]);
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let x = (origin[0] + dx * t)
                .floor()
                .clamp(0.0, fb.width as f32 - 1.0) as usize;
            let y = (origin[1] + dy * t)
                .floor()
                .clamp(0.0, fb.height as f32 - 1.0) as usize;
            let pixel = y * fb.width + x;
            fb.rgb[pixel * 3..pixel * 3 + 3].copy_from_slice(&color);
            fb.alpha[pixel] = u8::MAX;
        }
    }
}

#[inline]
fn edge(a: [f32; 3], b: [f32; 3], px: f32, py: f32) -> f32 {
    (px - a[0]) * (b[1] - a[1]) - (py - a[1]) * (b[0] - a[0])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CameraMode, ColorMap, Dataset, VectorDisplay};
    use isogaze_core::vtk_xml::parse_vtu_ascii;
    use std::sync::Arc;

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

    fn nearest_cell(
        snapshot: &RenderSnapshot,
        projection: &Projection,
        [x, y]: [usize; 2],
        only: Option<u64>,
    ) -> Option<(f32, u64)> {
        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
        snapshot
            .triangles
            .iter()
            .filter(|triangle| only.is_none_or(|cell| triangle.source_cell_id == cell))
            .filter_map(|triangle| {
                let [a, b, c] = triangle.vertices.map(|vertex| {
                    projection
                        .pixel(snapshot.vertices[vertex as usize])
                        .unwrap()
                });
                let area = edge(a, b, c[0], c[1]);
                let weights = [
                    edge(b, c, px, py) / area,
                    edge(c, a, px, py) / area,
                    edge(a, b, px, py) / area,
                ];
                let least = if only.is_some() { -1e-3 } else { 1e-3 };
                (area.abs() > 1e-3 && weights.iter().all(|&weight| weight > least)).then(|| {
                    let depth = projection.weighted_depth(weights, [a[2], b[2], c[2]]);
                    (depth, triangle.source_cell_id)
                })
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    #[test]
    fn every_pixel_picks_the_nearest_cell_and_wide_ids_survive() {
        for fixture in [F_MESH, F_CUBE] {
            for opacity in [1.0, 0.4] {
                let snapshot = snapshot_of(fixture, "pressure");
                let mut camera = Camera::default();
                camera.reset_to_bounds(snapshot.radius);
                let mut fb = Framebuffer::new(160, 120);
                let style = ViewStyle {
                    opacity,
                    ..ViewStyle::default()
                };
                render_view(&snapshot, &camera, &style, &mut fb);
                let projection = Projection::new(&camera, snapshot.radius, [160, 120]);
                let mut checked = 0;
                for (x, y) in (0..160).flat_map(|x| (0..120).map(move |y| (x, y))) {
                    if let Some((depth, _)) = nearest_cell(&snapshot, &projection, [x, y], None) {
                        let cell = fb.pick(&snapshot, x, y).unwrap().cell_id;
                        let (found, _) =
                            nearest_cell(&snapshot, &projection, [x, y], Some(cell)).unwrap();
                        assert!(found - depth < 1e-5, "{x} {y}");
                        checked += 1;
                    }
                }
                assert!(checked > 1000, "{checked}");
            }
        }
        let mut snapshot = snapshot_of(F_CUBE, "pressure");
        let wide = u64::from(u32::MAX) + 17;
        for triangle in &mut Arc::make_mut(&mut snapshot).triangles {
            triangle.source_cell_id = wide;
        }
        assert_eq!(snapshot.triangles[0].source_cell_id, wide);
        assert_eq!(pick_primitive(&snapshot, 0), None);
    }

    fn snapshot_of(fixture: &str, field: &str) -> Arc<RenderSnapshot> {
        RenderSnapshot::build(
            Arc::new(parse_vtu_ascii(fixture, 1).unwrap()),
            None,
            1,
            RenderQuality::Exact,
            Some((Association::Point, field.into())),
            VectorDisplay::Magnitude,
            ColorMap::Viridis,
            false,
        )
    }

    #[test]
    fn two_see_through_faces_mix_in_order_of_depth() {
        let snapshot = snapshot_of(F_CUBE, "pressure");
        let mut camera = Camera {
            mode: CameraMode::Orthographic,
            ..Camera::default()
        };
        camera.reset_to_bounds(snapshot.radius);
        let projection = Projection::new(&camera, snapshot.radius, [80, 60]);
        let mut fb = Framebuffer::new(80, 60);
        let style = ViewStyle {
            opacity: 0.25,
            background: [200, 100, 50, 255],
            ..ViewStyle::default()
        };
        render_view(&snapshot, &camera, &style, &mut fb);
        let mut checked = 0;
        for (x, y) in (0..80).flat_map(|x| (0..60).map(move |y| (x, y))) {
            let mut hits: Vec<_> = snapshot
                .triangles
                .iter()
                .filter_map(|triangle| {
                    let mut single = (*snapshot).clone();
                    single.triangles = vec![*triangle];
                    nearest_cell(&single, &projection, [x, y], None)
                        .map(|(depth, _)| (depth, shade(triangle.color, triangle.normal)))
                })
                .collect();
            if hits.len() != 2 {
                continue;
            }
            hits.sort_by(|a, b| b.0.total_cmp(&a.0));
            let expected = hits
                .iter()
                .fold([200.0_f32, 100.0, 50.0], |under, (_, color)| {
                    std::array::from_fn(|i| 0.25 * f32::from(color[i]) + 0.75 * under[i])
                });
            let pixel = (y * 80 + x) * 3;
            for (channel, expected) in expected.iter().enumerate() {
                let found = f32::from(fb.rgb[pixel + channel]);
                assert!((found - expected).abs() <= 1.0, "{x} {y}");
            }
            checked += 1;
        }
        assert!(checked > 300, "{checked}");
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
