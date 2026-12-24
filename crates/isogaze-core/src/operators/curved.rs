use super::{
    ContourResult, OperatorError, Plane, SliceResult,
    cell_contour::tetrahedron_count,
    cell_slice::plane_distances,
    contour_scalar_field, contour_with_dataset,
    derived::{cell_corners, empty_like, gathered_field},
    filter::{component, keep_going},
    finite_value,
    flat_section::{cell_dimension, dimension},
    norm, slice, slice_scalar_field, validate_plane,
};
use crate::{
    Association, CellBlock, Dataset, Field, NumericBuffer,
    graph::CancellationToken,
    graph_memory::Tuples,
    shape::{self, Element, MAX_LEVEL, Place, is_quadratic},
};
use std::collections::HashMap;

const WANTED_ON_A_CUT: f64 = 1e-3;
const WANTED_IN_A_CLIP: f64 = 4e-3;
const ROUNDING: f64 = 1e-12;
const MOST_BYTES: u64 = 512 << 20;
const MOST_BYTES_FOR_ACCURACY: u64 = 128 << 20;
const PLACE_WEIGHTS: u64 = 400;
const TETRAHEDRON_CORNERS: u64 = 4;
const PIECE_NODES: u64 = 8;
const VEC_GROWTH: u64 = 2;
const PIECES_ON_A_CUT: u64 = 8;
const MARGIN: f64 = 1e-9;
const UNUSED: u64 = u64::MAX;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Approximation {
    pub parts_per_edge: u32,
    pub largest_place_error: f64,
    pub largest_value_error: Option<f64>,
}

pub(crate) fn first_curved(dataset: &Dataset) -> Option<usize> {
    dataset
        .cells
        .types
        .iter()
        .position(|&kind| is_quadratic(kind))
}

pub(super) fn needs_straight_cells(dataset: &Dataset) -> Result<(), OperatorError> {
    first_curved(dataset).map_or(Ok(()), |cell_index| {
        Err(OperatorError::CurvedCell {
            cell_index,
            cell_type: dataset.cells.types[cell_index],
        })
    })
}

pub(super) fn curved_element(cell_type: u8) -> Option<&'static Element> {
    shape::element(cell_type).filter(|element| element.is_quadratic())
}

pub(super) fn cell_points(dataset: &Dataset, ids: &[u64]) -> Vec<[f64; 3]> {
    ids.iter().map(|&id| dataset.points[id as usize]).collect()
}

pub(super) fn refuse_turned(
    dataset: &Dataset,
    cells: impl IntoIterator<Item = usize>,
    stop: &CancellationToken,
) -> Result<(), OperatorError> {
    for (count, cell) in cells.into_iter().enumerate() {
        keep_going(count, stop)?;
        let cell_type = dataset.cells.types[cell];
        if let Some(element) = curved_element(cell_type)
            && element.is_turned(&cell_points(dataset, cell_corners(&dataset.cells, cell)))
        {
            return Err(OperatorError::TurnedCell {
                cell_index: cell,
                cell_type,
            });
        }
    }
    Ok(())
}

pub(super) fn value_range(cell_type: u8, values: &[f64]) -> [f64; 2] {
    curved_element(cell_type).map_or_else(
        || {
            values
                .iter()
                .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], &value| {
                    [low.min(value), high.max(value)]
                })
        },
        |element| element.range(values),
    )
}

pub(super) fn reached_range(cell_type: u8, values: &[f64]) -> [f64; 2] {
    let widen = |[low, high]: [f64; 2], value: f64| [low.min(value), high.max(value)];
    let nothing = [f64::INFINITY, f64::NEG_INFINITY];
    curved_element(cell_type).map_or_else(
        || values.iter().copied().fold(nothing, widen),
        |element| {
            element
                .split(MAX_LEVEL)
                .places
                .iter()
                .map(|place| blend(place.weights.iter().copied(), |node| values[node]))
                .fold(nothing, widen)
        },
    )
}

pub(super) fn cell_box(dataset: &Dataset, cell: usize) -> [[f64; 2]; 3] {
    let ids = cell_corners(&dataset.cells, cell);
    std::array::from_fn(|axis| {
        let parts: Vec<f64> = ids
            .iter()
            .map(|&id| dataset.points[id as usize][axis])
            .collect();
        value_range(dataset.cells.types[cell], &parts)
    })
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Pieces {
    pub(crate) points: u64,
    pub(crate) cells: u64,
    pub(crate) tetrahedra: u64,
}

impl Pieces {
    pub(crate) fn bytes(self, tuples: &Tuples) -> u64 {
        let points = self.points.saturating_mul(tuples.point + PLACE_WEIGHTS);
        let cells = self.cells.saturating_mul(tuples.cell);
        let corners = self.tetrahedra.saturating_mul(TETRAHEDRON_CORNERS * 8);
        points
            .saturating_add(cells)
            .saturating_add(corners)
            .saturating_mul(VEC_GROWTH)
    }
}

#[derive(Clone, Copy, Default)]
struct Limit {
    regular: f64,
    at_a_tip: f64,
}

impl Limit {
    fn include(&mut self, corners: usize, error: f64) {
        let slot = if corners == 5 {
            &mut self.at_a_tip
        } else {
            &mut self.regular
        };
        *slot = slot.max(error);
    }

    fn at(self, level: u32) -> f64 {
        let parts = f64::from(1_u32 << level);
        (self.regular / (parts * parts)).max(self.at_a_tip / parts)
    }
}

pub(super) struct Plan {
    pub(super) level: u32,
    place: Limit,
    values: Vec<Limit>,
    counts: [u64; 30],
    others: u64,
    known_points: u64,
}

impl Plan {
    pub(super) fn new(
        dataset: &Dataset,
        cells: &[usize],
        fields: &[&Field],
        cuts: bool,
        bulge: &dyn Fn(usize) -> f64,
        stop: &CancellationToken,
    ) -> Result<Self, OperatorError> {
        let mut plan = Self {
            level: 0,
            place: Limit::default(),
            values: vec![Limit::default(); fields.len()],
            counts: [0; 30],
            others: 0,
            known_points: dataset.points.len() as u64,
        };
        let mut parts = Vec::new();
        for (count, &cell) in cells.iter().enumerate() {
            keep_going(count, stop)?;
            let Some(element) = curved_element(dataset.cells.types[cell]) else {
                plan.others += 1;
                continue;
            };
            plan.counts[usize::from(element.cell_type)] += 1;
            let ids = cell_corners(&dataset.cells, cell);
            let mut error = |value: &dyn Fn(usize) -> f64| {
                parts.clear();
                parts.extend(ids.iter().map(|&id| value(id as usize)));
                element.flat_error(&parts, 0)
            };
            let place: [f64; 3] = std::array::from_fn(|axis| {
                let origin = dataset.points[ids[0] as usize][axis];
                error(&|id| dataset.points[id][axis] - origin)
            });
            plan.place
                .include(element.corners, norm(place) + bulge(cell));
            for (field, limit) in fields.iter().zip(&mut plan.values) {
                for part in 0..field.components {
                    limit.include(element.corners, error(&|id| component(field, id, part)));
                }
            }
        }
        let size = dataset
            .bounds()
            .map_or(0.0, |bounds| norm(bounds.map(|[low, high]| high - low)));
        let mut wanted = vec![(plan.place, size)];
        for (field, &limit) in fields.iter().zip(&plan.values) {
            if matches!(field.values, NumericBuffer::F32(_) | NumericBuffer::F64(_)) {
                wanted.push((limit, spread(field)));
            }
        }
        let tuples = Tuples::of(dataset);
        let bytes_at = |plan: &Self, level: u32| plan.pieces_at(level, cuts).bytes(&tuples);
        if wanted
            .iter()
            .any(|(limit, scale)| limit.at(0) > ROUNDING * scale)
            && bytes_at(&plan, 1) <= MOST_BYTES
        {
            plan.level = 1;
        }
        let share = if cuts {
            WANTED_ON_A_CUT
        } else {
            WANTED_IN_A_CLIP
        };
        while plan.level > 0
            && plan.level < MAX_LEVEL
            && bytes_at(&plan, plan.level + 1) <= MOST_BYTES_FOR_ACCURACY
            && wanted
                .iter()
                .any(|(limit, scale)| limit.at(plan.level) > share * scale)
        {
            plan.level += 1;
        }
        Ok(plan)
    }

    fn pieces_at(&self, level: u32, cuts: bool) -> Pieces {
        let parts = 1_u64 << level;
        let mut nodes = self.others.saturating_mul(PIECE_NODES);
        let mut sum = Pieces {
            points: 0,
            cells: self.others,
            tetrahedra: self.others.saturating_mul(tetrahedron_count(8)),
        };
        for (kind, &count) in (0_u8..).zip(&self.counts) {
            let Some(element) = shape::element(kind).filter(|_| count > 0) else {
                continue;
            };
            let split = element.split(level);
            let pieces = &split.pieces;
            let between = split
                .places
                .iter()
                .filter(|place| place.weights.len() > 1)
                .count() as u64;
            let cells = pieces.len() as u64;
            let tetrahedra: u64 = pieces
                .iter()
                .map(|piece| tetrahedron_count(piece.places.len()))
                .sum();
            let across = PIECES_ON_A_CUT * parts.pow(element.dimension as u32 - 1);
            let kept = if cuts { cells.min(across) } else { cells };
            nodes = nodes.saturating_add(count.saturating_mul(element.nodes as u64));
            let between = between.min(kept * PIECE_NODES);
            sum.points = sum.points.saturating_add(count.saturating_mul(between));
            sum.cells = sum.cells.saturating_add(count.saturating_mul(kept));
            sum.tetrahedra = sum
                .tetrahedra
                .saturating_add(count.saturating_mul((tetrahedra * kept).div_ceil(cells)));
        }
        sum.points = sum.points.saturating_add(nodes.min(self.known_points));
        sum
    }

    pub(super) fn pieces(&self, cuts: bool) -> Pieces {
        self.pieces_at(self.level, cuts)
    }

    pub(super) fn pieces_of(&self, dataset: &Dataset, cells: &[usize]) -> Pieces {
        let mut part = Self {
            level: self.level,
            place: self.place,
            values: Vec::new(),
            counts: [0; 30],
            others: 0,
            known_points: self.known_points,
        };
        for &cell in cells {
            match curved_element(dataset.cells.types[cell]) {
                Some(element) => part.counts[usize::from(element.cell_type)] += 1,
                None => part.others += 1,
            }
        }
        part.pieces(true)
    }

    pub(super) fn place_error(&self) -> f64 {
        self.place.at(self.level)
    }

    pub(super) fn value_error(&self, field: usize) -> f64 {
        self.values[field].at(self.level)
    }

    pub(super) fn parts_per_edge(&self) -> u32 {
        1 << self.level
    }

    fn approximation(&self, has_a_field: bool) -> Approximation {
        Approximation {
            parts_per_edge: self.parts_per_edge(),
            largest_place_error: self.place_error(),
            largest_value_error: has_a_field.then(|| self.value_error(0)),
        }
    }
}

fn spread(field: &Field) -> f64 {
    (0..field.components)
        .map(|part| {
            let [low, high] = (0..field.values.len() / field.components)
                .map(|tuple| component(field, tuple, part))
                .filter(|value| value.is_finite())
                .fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], value| {
                    [low.min(value), high.max(value)]
                });
            (high - low).max(0.0)
        })
        .fold(0.0, f64::max)
}

pub(super) struct Straight {
    pub(super) dataset: Dataset,
    pub(super) parents: Vec<usize>,
}

struct Builder<'a> {
    source: &'a Dataset,
    renumbered: Vec<u64>,
    shared: HashMap<Vec<(u64, u64)>, u64>,
    starts: Vec<usize>,
    mix: Vec<(u64, f64)>,
    types: Vec<u8>,
    offsets: Vec<u64>,
    connectivity: Vec<u64>,
    parents: Vec<usize>,
}

impl Builder<'_> {
    fn node(&mut self, id: u64) -> u64 {
        let known = self.renumbered[id as usize];
        if known != UNUSED {
            return known;
        }
        let new = self.point(&[(id, 1.0)]);
        self.renumbered[id as usize] = new;
        new
    }

    fn point(&mut self, mix: &[(u64, f64)]) -> u64 {
        self.starts.push(self.mix.len());
        self.mix.extend_from_slice(mix);
        self.starts.len() as u64 - 1
    }

    fn place(&mut self, place: &Place, ids: &[u64]) -> u64 {
        if let [(node, _)] = place.weights[..] {
            return self.node(ids[node]);
        }
        let mut mix: Vec<(u64, f64)> = place
            .weights
            .iter()
            .map(|&(node, weight)| (ids[node], weight))
            .collect();
        if place.inside {
            return self.point(&mix);
        }
        mix.sort_unstable_by_key(|&(id, weight)| (id, weight.to_bits()));
        let key: Vec<(u64, u64)> = mix
            .iter()
            .map(|&(id, weight)| (id, weight.to_bits()))
            .collect();
        if let Some(&known) = self.shared.get(&key) {
            return known;
        }
        let new = self.point(&mix);
        self.shared.insert(key, new);
        new
    }

    fn cell(&mut self, cell_type: u8, ids: impl IntoIterator<Item = u64>, parent: usize) {
        self.connectivity.extend(ids);
        self.types.push(cell_type);
        self.offsets.push(self.connectivity.len() as u64);
        self.parents.push(parent);
    }

    fn mixed(&self, value: impl Fn(usize) -> f64) -> impl Iterator<Item = f64> {
        (0..self.starts.len()).map(move |point| {
            let end = self
                .starts
                .get(point + 1)
                .copied()
                .unwrap_or(self.mix.len());
            let mix = &self.mix[self.starts[point]..end];
            blend(
                mix.iter().map(|&(id, weight)| (id as usize, weight)),
                &value,
            )
        })
    }

    fn finish(self) -> Result<Straight, OperatorError> {
        let [x, y, z] = [0, 1, 2].map(|axis| {
            self.mixed(|id| self.source.points[id][axis])
                .collect::<Vec<_>>()
        });
        let points = (0..x.len())
            .map(|point| [x[point], y[point], z[point]])
            .collect();
        let fields = self
            .source
            .fields
            .iter()
            .map(|field| match field.association {
                Association::Cell => gathered_field(field, &self.parents),
                Association::Point => {
                    let mut values = vec![0.0; self.starts.len() * field.components];
                    for part in 0..field.components {
                        let column = self.mixed(|id| component(field, id, part));
                        for (tuple, value) in column.enumerate() {
                            values[tuple * field.components + part] = value;
                        }
                    }
                    Field {
                        values: NumericBuffer::F64(values.into()),
                        ..field.clone()
                    }
                }
            })
            .collect();
        let dataset = Dataset::new(
            self.source.source_generation,
            points,
            CellBlock {
                types: self.types.into(),
                offsets: self.offsets.into(),
                connectivity: self.connectivity.into(),
            },
            fields,
        )?
        .with_pieces_of(self.source.pieces_among(&self.parents).or_else(|| {
            let parents = self.parents.iter().map(|&cell| u32::try_from(cell).ok());
            parents.collect()
        }));
        Ok(Straight {
            dataset,
            parents: self.parents,
        })
    }
}

fn blend(mut mix: impl Iterator<Item = (usize, f64)>, value: impl Fn(usize) -> f64) -> f64 {
    let Some((first, _)) = mix.next() else {
        return 0.0;
    };
    let first = value(first);
    let rest: f64 = mix.map(|(id, weight)| weight * (value(id) - first)).sum();
    first + rest
}

pub(super) fn straighten(
    dataset: &Dataset,
    cells: &[usize],
    level: u32,
    signed: Option<&[f64]>,
    stop: &CancellationToken,
) -> Result<Straight, OperatorError> {
    let mut builder = Builder {
        source: dataset,
        renumbered: vec![UNUSED; dataset.points.len()],
        shared: HashMap::new(),
        starts: Vec::new(),
        mix: Vec::new(),
        types: Vec::new(),
        offsets: Vec::new(),
        connectivity: Vec::new(),
        parents: Vec::new(),
    };
    for (count, &cell) in cells.iter().enumerate() {
        keep_going(count.saturating_mul(64), stop)?;
        let kind = dataset.cells.types[cell];
        let ids = cell_corners(&dataset.cells, cell);
        let Some(element) = curved_element(kind) else {
            for &id in ids {
                builder.node(id);
            }
            let ids: Vec<u64> = ids
                .iter()
                .map(|&id| builder.renumbered[id as usize])
                .collect();
            builder.cell(kind, ids, cell);
            continue;
        };
        let split = element.split(level);
        let levels: Option<Vec<f64>> = signed.map(|signed| {
            split
                .places
                .iter()
                .map(|place| {
                    blend(place.weights.iter().copied(), |node| {
                        signed[ids[node] as usize]
                    })
                })
                .collect()
        });
        let margin = levels.as_ref().map_or(0.0, |_| {
            MARGIN
                * ids
                    .iter()
                    .filter_map(|&id| Some(signed?[id as usize].abs()))
                    .fold(0.0, f64::max)
        });
        let mut placed = vec![UNUSED; split.places.len()];
        for piece in &split.pieces {
            if let Some(levels) = &levels {
                let reaches = |side: f64| {
                    piece
                        .places
                        .iter()
                        .any(|&place| levels[place] * side >= -margin)
                };
                if !reaches(1.0) || !reaches(-1.0) {
                    continue;
                }
            }
            for &place in &piece.places {
                if placed[place] == UNUSED {
                    placed[place] = builder.place(&split.places[place], ids);
                }
            }
            builder.cell(
                piece.cell_type,
                piece.places.iter().map(|&place| placed[place]),
                cell,
            );
        }
    }
    builder.finish()
}

fn reached_cells(dataset: &Dataset, signed: &[f64], tolerance: f64) -> Vec<usize> {
    let of = dimension(dataset);
    let mut values = Vec::new();
    (0..dataset.cells.types.len())
        .filter(|&cell| {
            let kind = dataset.cells.types[cell];
            if Some(cell_dimension(kind)) != of {
                return false;
            }
            values.clear();
            values.extend(
                cell_corners(&dataset.cells, cell)
                    .iter()
                    .map(|&id| signed[id as usize]),
            );
            let [low, high] = value_range(kind, &values);
            low <= tolerance && high >= -tolerance
        })
        .collect()
}

pub(super) fn slice_curved(
    dataset: &Dataset,
    plane: Plane,
    scalar_point_field: &str,
    stop: &CancellationToken,
) -> Result<(SliceResult, Dataset), OperatorError> {
    let (unit_normal, _) = validate_plane(plane)?;
    let field = slice_scalar_field(dataset, scalar_point_field)?;
    let (distances, tolerance) = plane_distances(dataset, plane)?;
    let cells = reached_cells(dataset, &distances, tolerance.length);
    let whole = SliceResult::new(plane, unit_normal, field);
    if cells.is_empty() {
        return Ok((whole, empty_like(dataset)?));
    }
    refuse_turned(dataset, cells.iter().copied(), stop)?;
    if let Some(field) = field {
        for &cell in &cells {
            for &id in cell_corners(&dataset.cells, cell) {
                finite_value(field, id)?;
            }
        }
    }
    let fields = carried_fields(dataset, field);
    let plan = Plan::new(dataset, &cells, &fields, true, &|_| 0.0, stop)?;
    let straight = straighten(dataset, &cells, plan.level, Some(&distances), stop)?;
    if straight.parents.is_empty() {
        return Ok((whole, empty_like(dataset)?));
    }
    let (mut result, output) = slice(&straight.dataset, plane, scalar_point_field)?;
    for polygon in &mut result.polygons {
        polygon.cell_index = straight.parents[polygon.cell_index];
    }
    result.source_dtype = whole.source_dtype;
    result.approximation = Some(plan.approximation(field.is_some()));
    Ok((result, output))
}

pub(super) fn contour_curved(
    dataset: &Dataset,
    scalar_point_field: &str,
    isovalue: f64,
    stop: &CancellationToken,
) -> Result<(ContourResult, Dataset), OperatorError> {
    let field = contour_scalar_field(dataset, scalar_point_field)?;
    let of = dimension(dataset);
    let mut signed = vec![f64::NAN; dataset.points.len()];
    let [mut low, mut high] = [f64::INFINITY, f64::NEG_INFINITY];
    for (cell, &kind) in dataset.cells.types.iter().enumerate() {
        if Some(cell_dimension(kind)) != of {
            continue;
        }
        for &id in cell_corners(&dataset.cells, cell) {
            let value = finite_value(field, id)?;
            [low, high] = [low.min(value), high.max(value)];
            signed[id as usize] = value - isovalue;
        }
    }
    if low == high {
        return Err(OperatorError::DegenerateConstantField {
            name: field.name.clone(),
        });
    }
    let empty = || {
        let result = ContourResult::empty(field, isovalue);
        Ok((result, empty_like(dataset)?))
    };
    let cells = reached_cells(dataset, &signed, 0.0);
    if cells.is_empty() {
        return empty();
    }
    refuse_turned(dataset, cells.iter().copied(), stop)?;
    let fields = carried_fields(dataset, Some(field));
    let plan = Plan::new(dataset, &cells, &fields, true, &|_| 0.0, stop)?;
    let straight = straighten(dataset, &cells, plan.level, Some(&signed), stop)?;
    if straight.parents.is_empty() {
        return empty();
    }
    let (mut result, output) =
        match contour_with_dataset(&straight.dataset, scalar_point_field, isovalue) {
            Err(OperatorError::DegenerateConstantField { .. }) => return empty(),
            result => result?,
        };
    for polygon in &mut result.polygons {
        polygon.cell_index = straight.parents[polygon.cell_index];
    }
    result.source_dtype = field.values.dtype();
    result.approximation = Some(plan.approximation(true));
    Ok((result, output))
}

pub(crate) fn curved_slice_pieces(dataset: &Dataset, plane: Plane, field: &str) -> Pieces {
    let Ok((distances, tolerance)) = plane_distances(dataset, plane) else {
        return Pieces::default();
    };
    let field = dataset.field(Association::Point, field);
    planned_pieces(dataset, &distances, tolerance.length, field)
}

pub(crate) fn curved_contour_pieces(dataset: &Dataset, field: &str, isovalue: f64) -> Pieces {
    let Some(field) = dataset
        .field(Association::Point, field)
        .filter(|field| field.components == 1)
    else {
        return Pieces::default();
    };
    let signed: Vec<f64> = (0..dataset.points.len())
        .map(|point| component(field, point, 0) - isovalue)
        .collect();
    planned_pieces(dataset, &signed, 0.0, Some(field))
}

fn carried_fields<'a>(dataset: &'a Dataset, chosen: Option<&'a Field>) -> Vec<&'a Field> {
    let others = dataset
        .fields
        .iter()
        .filter(|field| field.association == Association::Point)
        .filter(|field| chosen.is_none_or(|chosen| chosen.name != field.name));
    chosen.into_iter().chain(others).collect()
}

fn planned_pieces(
    dataset: &Dataset,
    signed: &[f64],
    tolerance: f64,
    field: Option<&Field>,
) -> Pieces {
    let cells = reached_cells(dataset, signed, tolerance);
    let fields = carried_fields(dataset, field);
    Plan::new(
        dataset,
        &cells,
        &fields,
        true,
        &|_| 0.0,
        &CancellationToken::default(),
    )
    .map_or_else(|_| Pieces::default(), |plan| plan.pieces(true))
}
