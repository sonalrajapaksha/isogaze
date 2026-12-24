use crate::{
    ColorDomain, ColorTransfer, RenderSnapshot, VectorDisplay, curved, evaluate_tuple_scalar,
    outer_faces::{corners_of, faces_of},
};
use isogaze_core::{
    Association, Dataset, Field,
    graph::CancellationToken,
    shape::{self, Element},
};
use std::sync::Arc;
use thiserror::Error;

pub const COLOR_STEPS: usize = 256;
pub const FEWEST_SAMPLES: usize = 8;
pub const MOST_SAMPLES: usize = 240;
const LEAST_COVER: f32 = 0.01;
const FULL: f32 = 0.995;
const INSIDE: f64 = -1e-7;
const CELLS_PER_CHECK: usize = 4096;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum VolumeError {
    #[error("the model has no solid cells, so there is no inside to show")]
    NoSolidCells,
    #[error("the dataset has no {association:?} field named '{name}'")]
    MissingField {
        association: Association,
        name: String,
    },
    #[error("the volume grid needs {FEWEST_SAMPLES} to {MOST_SAMPLES} samples along its long side")]
    Samples,
    #[error("cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VolumeRequest {
    pub association: Association,
    pub name: String,
    pub display: VectorDisplay,
    pub samples: usize,
}

impl VolumeRequest {
    pub fn most_bytes(&self) -> u64 {
        2 * (self.samples as u64).pow(3) * size_of::<[f32; 2]>() as u64
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VolumeGrid {
    pub size: [usize; 3],
    pub origin: [f64; 3],
    pub spacing: f64,
    values: Vec<f32>,
}

struct Tetrahedron {
    base: [f64; 3],
    inverse: [[f64; 3]; 3],
    values: [f64; 4],
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|axis| a[axis] - b[axis])
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Tetrahedron {
    fn new(corners: [[f64; 3]; 4], values: [f64; 4]) -> Option<Self> {
        let [a, b, c] = [1, 2, 3].map(|index| sub(corners[index], corners[0]));
        let volume = dot(a, cross(b, c));
        (volume != 0.0).then(|| Self {
            base: corners[0],
            inverse: [cross(b, c), cross(c, a), cross(a, b)].map(|row| row.map(|x| x / volume)),
            values,
        })
    }

    fn value(&self, point: [f64; 3]) -> Option<f64> {
        let relative = sub(point, self.base);
        let [u, v, w] = self.inverse.map(|row| dot(row, relative));
        let rest = 1.0 - u - v - w;
        (u.min(v).min(w).min(rest) >= INSIDE).then(|| {
            rest * self.values[0] + u * self.values[1] + v * self.values[2] + w * self.values[3]
        })
    }
}

struct Curved<'a> {
    element: &'static Element,
    nodes: &'a [u64],
    points: Vec<[f64; 3]>,
    field: &'a Field,
    display: VectorDisplay,
    cell: usize,
}

impl<'a> Curved<'a> {
    fn of(
        dataset: &'a Dataset,
        cell: usize,
        field: &'a Field,
        display: VectorDisplay,
    ) -> Option<Self> {
        let element =
            shape::element(dataset.cells.types[cell]).filter(|element| element.is_quadratic())?;
        let nodes = corners_of(&dataset.cells, cell);
        Some(Self {
            element,
            nodes,
            points: nodes
                .iter()
                .map(|&node| dataset.points[node as usize])
                .collect(),
            field,
            display,
            cell,
        })
    }

    fn value(&self, point: [f64; 3]) -> Option<f64> {
        let at = self.element.locate(&self.points, point)?;
        Some(match self.field.association {
            Association::Cell => evaluate_tuple_scalar(self.field, self.cell, self.display),
            Association::Point => {
                let weights = curved::weights_at(self.element, at);
                curved::scalar(self.field, self.nodes, &weights, self.display)
            }
        })
    }
}

fn cell_range(dataset: &Dataset, cell: usize, axis: usize) -> [f64; 2] {
    let along: Vec<f64> = corners_of(&dataset.cells, cell)
        .iter()
        .map(|&corner| dataset.points[corner as usize][axis])
        .collect();
    match shape::element(dataset.cells.types[cell]) {
        Some(element) if element.is_quadratic() => element.range(&along),
        _ => along
            .iter()
            .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], &x| {
                [low.min(x), high.max(x)]
            }),
    }
}

fn split(
    dataset: &Dataset,
    cell: usize,
    value: &impl Fn(usize, u64) -> f64,
    parts: &mut Vec<Tetrahedron>,
) {
    parts.clear();
    let corners = corners_of(&dataset.cells, cell);
    let apex = corners.iter().copied().min().unwrap_or(0);
    for face in faces_of(dataset.cells.types[cell]) {
        if face.iter().any(|&at| corners[at] == apex) {
            continue;
        }
        let lowest = (0..face.len())
            .min_by_key(|&at| corners[face[at]])
            .unwrap_or(0);
        let turned = |step: usize| corners[face[(lowest + step) % face.len()]];
        for last in 2..face.len() {
            let ends = [apex, turned(0), turned(last - 1), turned(last)];
            parts.extend(Tetrahedron::new(
                ends.map(|point| dataset.points[point as usize]),
                ends.map(|point| value(cell, point)),
            ));
        }
    }
}

impl VolumeGrid {
    pub fn resample(
        dataset: &Dataset,
        request: &VolumeRequest,
        cancellation: &CancellationToken,
    ) -> Result<Self, VolumeError> {
        if !(FEWEST_SAMPLES..=MOST_SAMPLES).contains(&request.samples) {
            return Err(VolumeError::Samples);
        }
        let field = dataset
            .field(request.association, &request.name)
            .ok_or_else(|| VolumeError::MissingField {
                association: request.association,
                name: request.name.clone(),
            })?;
        let (low, high) = solid_bounds(dataset).ok_or(VolumeError::NoSolidCells)?;
        let extent = sub(high, low);
        let spacing = extent.iter().copied().fold(0.0, f64::max) / request.samples as f64;
        if spacing <= 0.0 {
            return Err(VolumeError::NoSolidCells);
        }
        let size = extent.map(|side| ((side / spacing).round() as usize).clamp(1, request.samples));
        let origin = std::array::from_fn(|axis| {
            low[axis] + 0.5 * (extent[axis] - (size[axis] - 1) as f64 * spacing)
        });
        let mut grid = Self {
            size,
            origin,
            spacing,
            values: vec![f32::NAN; size.iter().product()],
        };
        grid.fill(dataset, field, request.display, cancellation);
        if cancellation.is_cancelled() {
            return Err(VolumeError::Cancelled);
        }
        Ok(grid)
    }

    fn fill(
        &mut self,
        dataset: &Dataset,
        field: &Field,
        display: VectorDisplay,
        cancellation: &CancellationToken,
    ) {
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(self.size[2]);
        let layer = self.size[0] * self.size[1];
        let depth = self.size[2].div_ceil(threads);
        let (size, origin, spacing) = (self.size, self.origin, self.spacing);
        let value = |cell: usize, point: u64| {
            evaluate_tuple_scalar(
                field,
                match field.association {
                    Association::Cell => cell,
                    Association::Point => point as usize,
                },
                display,
            )
        };
        std::thread::scope(|scope| {
            for (slab, values) in self.values.chunks_mut(layer * depth).enumerate() {
                let value = &value;
                scope.spawn(move || {
                    let first = slab * depth;
                    let last = first + values.len() / layer - 1;
                    let mut parts = Vec::with_capacity(6);
                    for cell in 0..dataset.cells.types.len() {
                        if cell % CELLS_PER_CHECK == 0 && cancellation.is_cancelled() {
                            return;
                        }
                        if faces_of(dataset.cells.types[cell]).is_empty() {
                            continue;
                        }
                        let Some(range) = samples_in_box(dataset, cell, size, origin, spacing)
                        else {
                            continue;
                        };
                        let (from, to) = (range[2].0.max(first), range[2].1.min(last));
                        if from > to {
                            continue;
                        }
                        let curved = Curved::of(dataset, cell, field, display);
                        if curved.is_none() {
                            split(dataset, cell, value, &mut parts);
                        }
                        for z in from..=to {
                            for y in range[1].0..=range[1].1 {
                                for x in range[0].0..=range[0].1 {
                                    let slot = &mut values[(z - first) * layer + y * size[0] + x];
                                    if !slot.is_nan() {
                                        continue;
                                    }
                                    let place = [x, y, z].map(|index| index as f64 * spacing);
                                    let point =
                                        std::array::from_fn(|axis| origin[axis] + place[axis]);
                                    let found = match &curved {
                                        Some(curved) => curved.value(point),
                                        None => parts.iter().find_map(|part| part.value(point)),
                                    };
                                    if let Some(found) = found {
                                        *slot = found as f32;
                                    }
                                }
                            }
                        }
                    }
                });
            }
        });
    }

    pub fn value(&self, [x, y, z]: [usize; 3]) -> Option<f32> {
        let value = self.values[x + self.size[0] * (y + self.size[1] * z)];
        value.is_finite().then_some(value)
    }

    pub fn point(&self, index: [usize; 3]) -> [f64; 3] {
        std::array::from_fn(|axis| self.origin[axis] + index[axis] as f64 * self.spacing)
    }

    pub fn label(&self) -> String {
        let [x, y, z] = self.size;
        format!("Volume sampled on {x} × {y} × {z}")
    }
}

fn solid_bounds(dataset: &Dataset) -> Option<([f64; 3], [f64; 3])> {
    let mut bounds: Option<([f64; 3], [f64; 3])> = None;
    for cell in 0..dataset.cells.types.len() {
        if faces_of(dataset.cells.types[cell]).is_empty() {
            continue;
        }
        let (low, high) = bounds.get_or_insert(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]));
        for axis in 0..3 {
            let [first, last] = cell_range(dataset, cell, axis);
            low[axis] = low[axis].min(first);
            high[axis] = high[axis].max(last);
        }
    }
    bounds
}

fn samples_in_box(
    dataset: &Dataset,
    cell: usize,
    size: [usize; 3],
    origin: [f64; 3],
    spacing: f64,
) -> Option<[(usize, usize); 3]> {
    let mut range = [(0, 0); 3];
    for axis in 0..3 {
        let [low, high] = cell_range(dataset, cell, axis);
        let first = ((low - origin[axis]) / spacing - 1e-6).ceil().max(0.0);
        let last = ((high - origin[axis]) / spacing + 1e-6)
            .floor()
            .min((size[axis] - 1) as f64);
        if first > last {
            return None;
        }
        range[axis] = (first as usize, last as usize);
    }
    Some(range)
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpacityCurve {
    points: Vec<[f32; 2]>,
}

impl Default for OpacityCurve {
    fn default() -> Self {
        Self {
            points: vec![[0.0, 0.0], [1.0, 0.6]],
        }
    }
}

impl OpacityCurve {
    pub fn new(mut points: Vec<[f32; 2]>) -> Option<Self> {
        let is_valid = points.len() >= 2
            && points
                .iter()
                .flatten()
                .all(|part| (0.0..=1.0).contains(part));
        points.sort_by(|a, b| a[0].total_cmp(&b[0]));
        is_valid.then_some(Self { points })
    }

    pub fn points(&self) -> &[[f32; 2]] {
        &self.points
    }

    pub fn at(&self, position: f32) -> f32 {
        let next = self.points.partition_point(|point| point[0] < position);
        let Some(&[right, high]) = self.points.get(next) else {
            return self.points[self.points.len() - 1][1];
        };
        let Some(&[left, low]) = next.checked_sub(1).and_then(|at| self.points.get(at)) else {
            return high;
        };
        if right <= left {
            return high;
        }
        low + (high - low) * (position - left) / (right - left)
    }
}

#[derive(Debug, Clone)]
pub struct Volume {
    pub grid: Arc<VolumeGrid>,
    pub(crate) origin: [f32; 3],
    pub(crate) spacing: f32,
    pub(crate) samples: Vec<[f32; 2]>,
    pub(crate) colors: Vec<[f32; 4]>,
}

impl Volume {
    fn new(
        grid: Arc<VolumeGrid>,
        model_origin: [f64; 3],
        radius: f32,
        colors: &ColorTransfer,
        domain: ColorDomain,
        opacity: &OpacityCurve,
    ) -> Self {
        let unit = 0.2 * radius;
        let samples = grid
            .values
            .iter()
            .map(|&value| {
                let value = f64::from(value);
                if value.is_finite() && !(domain.log && value <= 0.0) {
                    [domain.fraction(value).clamp(0.0, 1.0) as f32, 1.0]
                } else {
                    [0.0, 0.0]
                }
            })
            .collect();
        let colors = (0..COLOR_STEPS)
            .map(|step| {
                let position = step as f64 / (COLOR_STEPS - 1) as f64;
                let [red, green, blue] = colors
                    .lookup(domain.value(position), domain)
                    .map(|channel| f32::from(channel) / 255.0);
                let opacity = opacity.at(position as f32).min(0.999);
                [red, green, blue, -(1.0 - opacity).ln() / unit]
            })
            .collect();
        Self {
            origin: std::array::from_fn(|axis| (grid.origin[axis] - model_origin[axis]) as f32),
            spacing: grid.spacing as f32,
            grid,
            samples,
            colors,
        }
    }

    fn sample(&self, at: [f32; 3]) -> [f32; 2] {
        let size = self.grid.size;
        let floor = at.map(f32::floor);
        let share: [f32; 3] = std::array::from_fn(|axis| at[axis] - floor[axis]);
        let mut sum = [0.0; 2];
        for corner in 0..8_usize {
            let step: [usize; 3] = std::array::from_fn(|axis| (corner >> axis) & 1);
            let weight: f32 = (0..3)
                .map(|axis| {
                    if step[axis] == 1 {
                        share[axis]
                    } else {
                        1.0 - share[axis]
                    }
                })
                .product();
            let index: [f32; 3] = std::array::from_fn(|axis| floor[axis] + step[axis] as f32);
            if (0..3).any(|axis| index[axis] < 0.0 || index[axis] >= size[axis] as f32) {
                continue;
            }
            let [x, y, z] = index.map(|index| index as usize);
            let [value, cover] = self.samples[x + size[0] * (y + size[1] * z)];
            sum[0] += weight * value * cover;
            sum[1] += weight * cover;
        }
        sum
    }

    fn color(&self, position: f32) -> [f32; 4] {
        let at = position.clamp(0.0, 1.0) * (COLOR_STEPS - 1) as f32;
        let first = (at as usize).min(COLOR_STEPS - 2);
        let share = at - first as f32;
        std::array::from_fn(|channel| {
            self.colors[first][channel] * (1.0 - share) + self.colors[first + 1][channel] * share
        })
    }

    fn crossing(&self, origin: [f32; 3], direction: [f32; 3]) -> Option<(f32, f32)> {
        let mut share = (0.0_f32, f32::INFINITY);
        for axis in 0..3 {
            let low = self.origin[axis] - self.spacing;
            let high = self.origin[axis] + self.grid.size[axis] as f32 * self.spacing;
            if direction[axis] == 0.0 {
                if origin[axis] < low || origin[axis] > high {
                    return None;
                }
                continue;
            }
            let a = (low - origin[axis]) / direction[axis];
            let b = (high - origin[axis]) / direction[axis];
            share = (share.0.max(a.min(b)), share.1.min(a.max(b)));
        }
        (share.0 < share.1).then_some(share)
    }

    pub(crate) fn march(
        &self,
        (origin, direction): ([f32; 3], [f32; 3]),
        [from, to]: [f32; 2],
        (stride, offset): (f32, f32),
        front: &mut [f32; 4],
    ) {
        let Some((enter, leave)) = self.crossing(origin, direction) else {
            return;
        };
        let length = crate::dot3(direction, direction).sqrt();
        let step = self.spacing * stride;
        let along = step / length;
        let end = to.min(leave);
        let mut index = (from.max(enter) / along - offset).ceil();
        while (index + offset) * along < end && front[3] < FULL {
            let distance = (index + offset) * along;
            index += 1.0;
            let at = std::array::from_fn(|axis| {
                (origin[axis] + distance * direction[axis] - self.origin[axis]) / self.spacing
            });
            let [value, cover] = self.sample(at);
            if cover < LEAST_COVER {
                continue;
            }
            let color = self.color(value / cover);
            let opacity = 1.0 - (-color[3] * cover * step).exp();
            let share = (1.0 - front[3]) * opacity;
            for channel in 0..3 {
                front[channel] += share * color[channel];
            }
            front[3] += share;
        }
    }
}

impl RenderSnapshot {
    pub fn with_volume(
        self: Arc<Self>,
        grid: Arc<VolumeGrid>,
        opacity: &OpacityCurve,
    ) -> Arc<Self> {
        let mut snapshot = Arc::unwrap_or_clone(self);
        snapshot.volume = Some(Arc::new(Volume::new(
            grid,
            snapshot.origin_f64,
            snapshot.radius,
            &snapshot.color_transfer,
            snapshot.color_domain,
            opacity,
        )));
        Arc::new(snapshot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use isogaze_core::{CellBlock, NumericBuffer};

    fn linear([x, y, z]: [f64; 3]) -> f64 {
        3.0 + 2.0 * x - y + 0.5 * z
    }

    fn mesh(points: Vec<[f64; 3]>, kind: u8, connectivity: Vec<u64>, scale: f64) -> Dataset {
        let arity = match kind {
            10 => 4,
            12 => 8,
            13 => 6,
            _ => 5,
        };
        let values: Vec<f64> = points.iter().map(|&point| linear(point)).collect();
        let cells = connectivity.len() / arity;
        Dataset::new(
            1,
            points
                .iter()
                .map(|point| point.map(|x| x * scale))
                .collect(),
            CellBlock {
                types: vec![kind; cells].into(),
                offsets: (1..=cells).map(|cell| (cell * arity) as u64).collect(),
                connectivity: connectivity.into(),
            },
            vec![Field {
                name: "linear".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(values.into()),
            }],
        )
        .unwrap()
    }

    fn request(samples: usize) -> VolumeRequest {
        VolumeRequest {
            association: Association::Point,
            name: "linear".into(),
            display: VectorDisplay::Magnitude,
            samples,
        }
    }

    #[test]
    fn a_linear_field_is_exact_in_every_solid_shape_and_size() {
        let corners = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let mut with_center = corners.clone();
        with_center.push([0.5; 3]);
        let shapes = [
            (12, corners.clone(), (0..8).collect(), 1.0),
            (
                13,
                corners.clone(),
                vec![0, 1, 2, 4, 5, 6, 0, 2, 3, 4, 6, 7],
                1.0,
            ),
            (
                14,
                with_center,
                vec![
                    0, 1, 2, 3, 8, 4, 7, 6, 5, 8, 0, 4, 5, 1, 8, 1, 5, 6, 2, 8, 2, 6, 7, 3, 8, 3,
                    7, 4, 0, 8,
                ],
                1.0,
            ),
            (10, corners[..5].to_vec(), vec![0, 1, 3, 4], 1.0 / 6.0),
        ];
        for (kind, points, connectivity, filled) in shapes {
            for scale in [1e-6, 1.0, 1e3] {
                let dataset = mesh(points.clone(), kind, connectivity.clone(), scale);
                let grid =
                    VolumeGrid::resample(&dataset, &request(24), &CancellationToken::default())
                        .unwrap();
                let mut covered = 0;
                for z in 0..grid.size[2] {
                    for y in 0..grid.size[1] {
                        for x in 0..grid.size[0] {
                            if let Some(value) = grid.value([x, y, z]) {
                                let place = grid.point([x, y, z]).map(|part| part / scale);
                                assert!((f64::from(value) - linear(place)).abs() < 1e-5);
                                covered += 1;
                            }
                        }
                    }
                }
                let share = f64::from(covered) / 24.0_f64.powi(3);
                assert!((share - filled).abs() < 0.03, "{kind} {scale} {share}");
            }
        }
    }

    #[test]
    fn a_uniform_volume_has_the_opacity_of_beer_and_lambert() {
        let mut points = Vec::new();
        for z in [0.0, 1.0] {
            points.extend([[0.0, 0.0, z], [1.0, 0.0, z], [1.0, 1.0, z], [0.0, 1.0, z]]);
        }
        let dataset = mesh(points, 12, (0..8).collect(), 1.0);
        let grid = Arc::new(
            VolumeGrid::resample(&dataset, &request(64), &CancellationToken::default()).unwrap(),
        );
        let curve = OpacityCurve::new(vec![[0.0, 0.3], [1.0, 0.3]]).unwrap();
        let volume = Volume::new(
            grid,
            [0.5; 3],
            1.0,
            &ColorTransfer::default(),
            ColorTransfer::default().domain(Some([1.0, 6.0]), None),
            &curve,
        );
        let mut front = [0.0; 4];
        let ray = ([-3.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        volume.march(ray, [0.0, f32::INFINITY], (0.25, 0.5), &mut front);
        let expected = 1.0 - 0.7_f32.powf(1.0 / 0.2);
        assert!(
            (front[3] - expected).abs() < 0.01,
            "{} {expected}",
            front[3]
        );
        let mut parts = [0.0; 4];
        for piece in [[0.0, 2.7], [2.7, 3.1], [3.1, 9.0]] {
            volume.march(ray, piece, (0.25, 0.5), &mut parts);
        }
        assert!((parts[3] - front[3]).abs() < 1e-5);
    }

    #[test]
    fn a_volume_without_solids_or_with_a_cancel_is_refused() {
        let shell = Dataset::new(
            1,
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            CellBlock {
                types: vec![5].into(),
                offsets: vec![3].into(),
                connectivity: vec![0, 1, 2].into(),
            },
            vec![Field {
                name: "linear".into(),
                association: Association::Point,
                components: 1,
                values: NumericBuffer::F64(vec![0.0; 3].into()),
            }],
        )
        .unwrap();
        let resample = |request: &VolumeRequest, cancellation: &CancellationToken| {
            VolumeGrid::resample(&shell, request, cancellation).unwrap_err()
        };
        let running = CancellationToken::default();
        assert_eq!(resample(&request(16), &running), VolumeError::NoSolidCells);
        assert_eq!(resample(&request(1000), &running), VolumeError::Samples);
        let missing = VolumeRequest {
            name: "other".into(),
            ..request(16)
        };
        assert!(matches!(
            resample(&missing, &running),
            VolumeError::MissingField { .. }
        ));
        let cube = crate::outer_faces::tests::box_of_hexahedra([2, 2, 2], 1.0);
        let field = Field {
            name: "linear".into(),
            association: Association::Cell,
            components: 1,
            values: NumericBuffer::F64(vec![1.0; 8].into()),
        };
        let cube = Dataset::new(1, cube.points.to_vec(), cube.cells, vec![field]).unwrap();
        let stopped = CancellationToken::default();
        stopped.cancel();
        let by_cell = VolumeRequest {
            association: Association::Cell,
            ..request(16)
        };
        assert_eq!(
            VolumeGrid::resample(&cube, &by_cell, &stopped),
            Err(VolumeError::Cancelled)
        );
        assert!(VolumeGrid::resample(&cube, &by_cell, &running).is_ok());
    }
}
