use super::{
    OperatorError, Plane,
    cell_contour::tetrahedra,
    cell_shape::cell_shape,
    cross,
    curved::{
        Pieces, Plan, cell_box, first_curved, reached_range, refuse_turned, straighten, value_range,
    },
    derived::{Blend, DerivedMesh, POLYLINE, TRIANGLE, cell_corners, extract_cells},
    dot,
    filter::{FilterOutput, keep_going, measure},
    flat_section::{Dimension, cell_dimension, quad_halves},
    integrate::sizes,
    lerp3, norm, sub, validate_plane,
};
use crate::{
    Association, Dataset, Field,
    clip_memory::MeshSize,
    execution::{FilterResult, Measure},
    graph::CancellationToken,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const ON_THE_LEVEL: f64 = 1e-10;
const TETRA: u8 = 10;
const WEDGE: u8 = 13;
const PYRAMID: u8 = 14;

#[derive(Debug, Clone, Copy, PartialEq, JsonSchema, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClipShape {
    Plane { normal: [f64; 3], offset: f64 },
    Box { low: [f64; 3], high: [f64; 3] },
    Sphere { center: [f64; 3], radius: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, JsonSchema, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipSide {
    Inside,
    Outside,
}

#[derive(Debug, Clone, Copy, PartialEq, JsonSchema, Serialize, Deserialize)]
pub struct Clip {
    pub shape: ClipShape,
    pub side: ClipSide,
    #[serde(default)]
    pub whole_cells: bool,
}

#[derive(Clone, Copy)]
enum Level {
    Flat { unit: [f64; 3], offset: f64 },
    Round { center: [f64; 3], radius: f64 },
}

impl Level {
    fn of(&self, point: [f64; 3]) -> f64 {
        match *self {
            Self::Flat { unit, offset } => dot(unit, point) - offset,
            Self::Round { center, radius } => norm(sub(point, center)) - radius,
        }
    }

    fn over(&self, dataset: &Dataset, cell: usize) -> [f64; 2] {
        match *self {
            Self::Flat { .. } => {
                let distances: Vec<f64> = cell_corners(&dataset.cells, cell)
                    .iter()
                    .map(|&id| self.of(dataset.points[id as usize]))
                    .collect();
                value_range(dataset.cells.types[cell], &distances)
            }
            Self::Round { center, radius } => {
                let parts = cell_box(dataset, cell);
                let near: [f64; 3] = std::array::from_fn(|axis| {
                    let [low, high] = parts[axis];
                    (low - center[axis]).max(center[axis] - high).max(0.0)
                });
                let far: [f64; 3] = std::array::from_fn(|axis| {
                    let [low, high] = parts[axis];
                    (center[axis] - low).abs().max((high - center[axis]).abs())
                });
                [norm(near) - radius, norm(far) - radius]
            }
        }
    }

    fn share(&self, from: [f64; 3], to: [f64; 3]) -> f64 {
        let (low, high) = (self.of(from), self.of(to));
        match *self {
            Self::Flat { .. } => low / (low - high),
            Self::Round { center, radius } => {
                let along = sub(to, from);
                let start = sub(from, center);
                let square = dot(along, along);
                let half = dot(start, along);
                let rest = dot(start, start) - radius * radius;
                let root = (half * half - square * rest).max(0.0).sqrt();
                let share = if low < 0.0 {
                    if half > 0.0 {
                        -rest / (half + root)
                    } else {
                        (root - half) / square
                    }
                } else if half < 0.0 {
                    rest / (root - half)
                } else {
                    (-half - root) / square
                };
                share.clamp(0.0, 1.0)
            }
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct CurvedPieces {
    pub(crate) all: Pieces,
    pub(crate) cut_tetrahedra: u64,
}

#[derive(Clone, Copy, PartialEq)]
enum Keep {
    Below,
    Above,
    Both,
}

struct Split {
    dataset: Dataset,
    parents: Vec<usize>,
    above: Vec<bool>,
}

pub(crate) struct ClipReach {
    pub(crate) kept: MeshSize,
    pub(crate) cut_cells: u64,
}

impl Clip {
    pub fn validate(&self) -> Result<(), OperatorError> {
        match self.shape {
            ClipShape::Plane { normal, offset } => {
                validate_plane(Plane { normal, offset }).map(drop)
            }
            ClipShape::Box { low, high } => {
                let is_box = (0..3).all(|axis| {
                    low[axis].is_finite() && high[axis].is_finite() && low[axis] < high[axis]
                });
                is_box.then_some(()).ok_or(OperatorError::InvalidShape(
                    "each low corner of the box must be below its high corner",
                ))
            }
            ClipShape::Sphere { center, radius } => {
                let is_sphere = center.iter().all(|part| part.is_finite())
                    && radius.is_finite()
                    && radius > 0.0;
                is_sphere.then_some(()).ok_or(OperatorError::InvalidShape(
                    "the sphere needs a radius above zero",
                ))
            }
        }
    }

    fn levels(&self) -> Vec<Level> {
        match self.shape {
            ClipShape::Plane { normal, offset } => {
                let length = norm(normal);
                vec![Level::Flat {
                    unit: normal.map(|part| part / length),
                    offset: offset / length,
                }]
            }
            ClipShape::Sphere { center, radius } => vec![Level::Round { center, radius }],
            ClipShape::Box { low, high } => box_sides(low, high).to_vec(),
        }
    }

    pub(crate) fn curved_pieces(&self, dataset: &Dataset) -> Option<CurvedPieces> {
        first_curved(dataset)?;
        let count = dataset.cells.types.len();
        let is_cut = |cell: usize| self.side_of(dataset, cell).is_none();
        let cut: Vec<usize> = (0..count).filter(|&cell| is_cut(cell)).collect();
        if cut.is_empty() {
            return Some(CurvedPieces::default());
        }
        let (plan, _) = clip_plan(self, dataset, &CancellationToken::default()).ok()?;
        let times = self.levels().len().min(3) as u64;
        Some(CurvedPieces {
            all: plan.pieces(false),
            cut_tetrahedra: times * plan.pieces_of(dataset, &cut).tetrahedra,
        })
    }

    fn side_of(&self, dataset: &Dataset, cell: usize) -> Option<ClipSide> {
        let mut all_inside = true;
        for level in self.levels() {
            let [low, high] = level.over(dataset, cell);
            let scale = low.abs().max(high.abs());
            if low >= -ON_THE_LEVEL * scale && high > ON_THE_LEVEL * scale {
                return Some(ClipSide::Outside);
            }
            all_inside &= high <= ON_THE_LEVEL * scale;
        }
        all_inside.then_some(ClipSide::Inside)
    }

    pub(crate) fn reach(&self, dataset: &Dataset) -> ClipReach {
        let levels = self.levels();
        let mut used = vec![false; dataset.points.len()];
        let mut kept = MeshSize::default();
        let mut cuts = 0_u64;
        for cell in 0..dataset.cells.types.len() {
            let corners = cell_corners(&dataset.cells, cell);
            let mut is_inside = true;
            let mut is_outside = false;
            for level in &levels {
                let side = |id: &u64| level.of(dataset.points[*id as usize]);
                let below = corners.iter().any(|id| side(id) < 0.0);
                let above = corners.iter().any(|id| side(id) > 0.0);
                cuts += u64::from(below && above);
                is_inside &= below || !above;
                is_outside |= above;
            }
            let is_kept = match self.side {
                ClipSide::Inside => is_inside,
                ClipSide::Outside => is_outside,
            };
            if is_kept {
                kept.cells += 1;
                kept.corners += corners.len() as u64;
                for &corner in corners {
                    used[corner as usize] = true;
                }
            }
        }
        kept.points = used.into_iter().filter(|&used| used).count() as u64;
        ClipReach {
            kept,
            cut_cells: cuts.saturating_mul(levels.len().min(3) as u64),
        }
    }

    pub fn apply(&self, dataset: &Dataset, stop: &CancellationToken) -> FilterOutput {
        self.validate()?;
        let mut limits = Vec::new();
        let output = match self.shape {
            ClipShape::Plane { normal, offset } if self.whole_cells => {
                keep_whole_plane_cells(dataset, normal, offset, self.side, stop)?
            }
            _ if first_curved(dataset).is_some() => {
                self.clipped_curves(dataset, &mut limits, stop)?
            }
            _ => self.clipped_dataset(dataset, stop)?,
        };
        let mut measures = vec![measure("cells", [output.cells.types.len() as f64])];
        measures.extend(limits);
        for (name, size) in ["length", "area", "volume"].into_iter().zip(sizes(&output)) {
            if size > 0.0 {
                measures.push(measure(name, [size]));
            }
        }
        let result = FilterResult {
            filter: "clip",
            measures,
        };
        Ok((result, output))
    }

    fn clipped_curves(
        &self,
        dataset: &Dataset,
        limits: &mut Vec<Measure>,
        stop: &CancellationToken,
    ) -> Result<Dataset, OperatorError> {
        let cells: Vec<usize> = (0..dataset.cells.types.len()).collect();
        refuse_turned(dataset, cells.iter().copied(), stop)?;
        let sides: Vec<_> = cells
            .iter()
            .map(|&cell| self.side_of(dataset, cell))
            .collect();
        if sides.iter().all(Option::is_some) {
            let kept: Vec<usize> = cells
                .into_iter()
                .filter(|&cell| sides[cell] == Some(self.side))
                .collect();
            return extract_cells(dataset, &kept);
        }
        let (plan, fields) = clip_plan(self, dataset, stop)?;
        let straight = straighten(dataset, &cells, plan.level, None, stop)?;
        let pieces = self.pieces(&straight.dataset, stop)?;
        if self.whole_cells {
            let mut kept: Vec<usize> = pieces
                .parents
                .iter()
                .map(|&piece| straight.parents[piece])
                .collect();
            kept.sort_unstable();
            kept.dedup();
            return extract_cells(dataset, &kept);
        }
        limits.push(measure(
            "straight parts along each curved edge",
            [f64::from(plan.parts_per_edge())],
        ));
        limits.push(measure(
            "largest distance from the true shape",
            [plan.place_error()],
        ));
        for (index, field) in fields.iter().enumerate() {
            limits.push(measure(
                format!("largest error of point {}", field.name),
                [plan.value_error(index)],
            ));
        }
        Ok(pieces.dataset)
    }

    fn clipped_dataset(
        &self,
        dataset: &Dataset,
        stop: &CancellationToken,
    ) -> Result<Dataset, OperatorError> {
        let pieces = self.pieces(dataset, stop)?;
        if self.whole_cells {
            let mut cells = pieces.parents;
            cells.sort_unstable();
            cells.dedup();
            extract_cells(dataset, &cells)
        } else {
            Ok(pieces.dataset)
        }
    }

    fn pieces(&self, dataset: &Dataset, stop: &CancellationToken) -> Result<Split, OperatorError> {
        let single = match self.side {
            ClipSide::Inside => Keep::Below,
            ClipSide::Outside => Keep::Above,
        };
        Ok(match self.shape {
            ClipShape::Plane { normal, offset } => {
                let (unit, length) = validate_plane(Plane { normal, offset })?;
                let level = Level::Flat {
                    unit,
                    offset: offset / length,
                };
                split(dataset, level, single, stop)?
            }
            ClipShape::Sphere { center, radius } => {
                split(dataset, Level::Round { center, radius }, single, stop)?
            }
            ClipShape::Box { low, high } => self.cut_with_box(dataset, low, high, stop)?,
        })
    }

    fn cut_with_box(
        &self,
        dataset: &Dataset,
        low: [f64; 3],
        high: [f64; 3],
        stop: &CancellationToken,
    ) -> Result<Split, OperatorError> {
        let keep = match self.side {
            ClipSide::Inside => Keep::Below,
            ClipSide::Outside => Keep::Both,
        };
        let count = dataset.cells.types.len();
        let mut whole = Split {
            dataset: dataset.clone(),
            parents: (0..count).collect(),
            above: vec![false; count],
        };
        for level in box_sides(low, high) {
            let next = split(&whole.dataset, level, keep, stop)?;
            whole = Split {
                above: next
                    .parents
                    .iter()
                    .zip(&next.above)
                    .map(|(&parent, &above)| above || whole.above[parent])
                    .collect(),
                parents: next
                    .parents
                    .iter()
                    .map(|&parent| whole.parents[parent])
                    .collect(),
                dataset: next.dataset,
            };
        }
        if self.side == ClipSide::Inside {
            return Ok(whole);
        }
        let outside: Vec<usize> = (0..whole.above.len())
            .filter(|&cell| whole.above[cell])
            .collect();
        Ok(Split {
            dataset: extract_cells(&whole.dataset, &outside)?,
            parents: outside.iter().map(|&cell| whole.parents[cell]).collect(),
            above: vec![true; outside.len()],
        })
    }
}

fn clip_plan<'a>(
    clip: &Clip,
    dataset: &'a Dataset,
    stop: &CancellationToken,
) -> Result<(Plan, Vec<&'a Field>), OperatorError> {
    let cells: Vec<usize> = (0..dataset.cells.types.len()).collect();
    let fields: Vec<&Field> = dataset
        .fields
        .iter()
        .filter(|field| field.association == Association::Point)
        .collect();
    let bulge = |cell: usize| match clip.shape {
        ClipShape::Sphere { radius, .. } if clip.side_of(dataset, cell).is_none() => {
            let size = norm(cell_box(dataset, cell).map(|[low, high]| high - low));
            size * size / (6.0 * radius)
        }
        _ => 0.0,
    };
    let plan = Plan::new(dataset, &cells, &fields, false, &bulge, stop)?;
    Ok((plan, fields))
}

fn box_sides(low: [f64; 3], high: [f64; 3]) -> [Level; 6] {
    std::array::from_fn(|index| {
        let axis = index / 2;
        let (side, offset) = if index % 2 == 0 {
            (-1.0, -low[axis])
        } else {
            (1.0, high[axis])
        };
        let mut unit = [0.0; 3];
        unit[axis] = side;
        Level::Flat { unit, offset }
    })
}

struct Splitter<'a> {
    points: &'a [[f64; 3]],
    level: Level,
    sides: Vec<i8>,
    keep: Keep,
    mesh: DerivedMesh,
    parents: Vec<usize>,
    above: Vec<bool>,
}

fn keep_whole_plane_cells(
    dataset: &Dataset,
    normal: [f64; 3],
    offset: f64,
    side: ClipSide,
    stop: &CancellationToken,
) -> Result<Dataset, OperatorError> {
    let (unit, length) = validate_plane(Plane { normal, offset })?;
    let level = Level::Flat {
        unit,
        offset: offset / length,
    };
    let distances: Vec<_> = dataset
        .points
        .iter()
        .map(|&point| level.of(point))
        .collect();
    let mut kept = Vec::new();
    for cell in 0..dataset.cells.types.len() {
        keep_going(cell, stop)?;
        let corners = cell_corners(&dataset.cells, cell);
        let origin = dataset.points[corners[0] as usize];
        let size = corners
            .iter()
            .flat_map(|&corner| sub(dataset.points[corner as usize], origin).map(f64::abs))
            .fold(0.0, f64::max);
        let tolerance = ON_THE_LEVEL * size;
        let values: Vec<f64> = corners.iter().map(|&id| distances[id as usize]).collect();
        let kind = dataset.cells.types[cell];
        let sides = |[lowest, highest]: [f64; 2]| [lowest < -tolerance, highest > tolerance];
        let possible = sides(value_range(kind, &values));
        let at_nodes = [
            values.iter().any(|&value| value < -tolerance),
            values.iter().any(|&value| value > tolerance),
        ];
        let [any_below, any_above] = if possible == at_nodes {
            possible
        } else {
            sides(reached_range(kind, &values))
        };
        let matches = match side {
            ClipSide::Inside => any_below || !any_above,
            ClipSide::Outside => any_above,
        };
        if matches {
            kept.push(cell);
        }
    }
    extract_cells(dataset, &kept)
}

fn split(
    dataset: &Dataset,
    level: Level,
    keep: Keep,
    stop: &CancellationToken,
) -> Result<Split, OperatorError> {
    let bounds = dataset.bounds().unwrap_or([[0.0; 2]; 3]);
    let size = bounds
        .iter()
        .map(|[low, high]| high - low)
        .fold(0.0, f64::max);
    let tolerance = ON_THE_LEVEL * size;
    let sides = dataset
        .points
        .iter()
        .map(|&point| {
            let value = level.of(point);
            i8::from(value > tolerance) - i8::from(value < -tolerance)
        })
        .collect();
    let mut splitter = Splitter {
        points: &dataset.points,
        level,
        sides,
        keep,
        mesh: DerivedMesh::default(),
        parents: Vec::new(),
        above: Vec::new(),
    };
    for point in 0..dataset.points.len() as u64 {
        splitter.mesh.point(Blend::vertex(point));
    }
    for cell in 0..dataset.cells.types.len() {
        keep_going(cell, stop)?;
        splitter.add(
            dataset.cells.types[cell],
            cell_corners(&dataset.cells, cell),
            cell,
        );
    }
    let pieces = splitter.mesh.into_dataset(dataset)?;
    let every_piece: Vec<usize> = (0..pieces.cells.types.len()).collect();
    Ok(Split {
        dataset: extract_cells(&pieces, &every_piece)?,
        parents: splitter.parents,
        above: splitter.above,
    })
}

impl Splitter<'_> {
    fn side(&self, id: u64) -> i8 {
        self.sides[id as usize]
    }

    fn wants(&self, above: bool) -> bool {
        self.keep == Keep::Both || (self.keep == Keep::Above) == above
    }

    fn position(&self, blend: Blend) -> [f64; 3] {
        let [from, to] = blend.ends.map(|end| self.points[end as usize]);
        lerp3(from, to, blend.share)
    }

    fn push(&mut self, kind: u8, corners: &[Blend], parent: usize, above: bool) {
        let mut ids = [0; 8];
        if corners.len() <= ids.len() {
            for (id, corner) in ids.iter_mut().zip(corners) {
                *id = self.mesh.point(*corner);
            }
            self.mesh.cell(kind, &ids[..corners.len()], parent);
        } else {
            let ids: Vec<u64> = corners
                .iter()
                .map(|corner| self.mesh.point(*corner))
                .collect();
            self.mesh.cell(kind, &ids, parent);
        }
        self.parents.push(parent);
        self.above.push(above);
    }

    fn cut(&self, a: u64, b: u64) -> Blend {
        let (from, to) = (a.min(b), a.max(b));
        let share = self
            .level
            .share(self.points[from as usize], self.points[to as usize]);
        Blend::between(from, to, share)
    }

    fn add(&mut self, kind: u8, corners: &[u64], parent: usize) {
        let below = corners.iter().any(|&id| self.side(id) < 0);
        let above = corners.iter().any(|&id| self.side(id) > 0);
        if !(below && above) {
            if self.wants(above) {
                let whole: Vec<Blend> = corners.iter().map(|&id| Blend::vertex(id)).collect();
                self.push(kind, &whole, parent, above);
            }
            return;
        }
        match cell_dimension(kind) {
            Dimension::Points => {}
            Dimension::Lines => {
                for ends in corners.windows(2) {
                    self.cut_segment([ends[0], ends[1]], parent);
                }
            }
            Dimension::Surfaces if corners.len() == 3 => {
                self.cut_triangle([corners[0], corners[1], corners[2]], parent);
            }
            Dimension::Surfaces => {
                for half in quad_halves(corners) {
                    self.cut_triangle(half, parent);
                }
            }
            Dimension::Solids => {
                if let Some(shape) = cell_shape(kind) {
                    for tetrahedron in tetrahedra(corners, |&id| id, shape.faces) {
                        self.cut_tetrahedron(tetrahedron, parent);
                    }
                }
            }
        }
    }

    fn cut_segment(&mut self, [from, to]: [u64; 2], parent: usize) {
        let (first, last) = (self.side(from), self.side(to));
        let ends = [Blend::vertex(from), Blend::vertex(to)];
        if first * last >= 0 {
            let above = first + last > 0;
            if self.wants(above) {
                self.push(POLYLINE, &ends, parent, above);
            }
            return;
        }
        let middle = self.cut(from, to);
        for (piece, above) in [
            ([ends[0], middle], first > 0),
            ([middle, ends[1]], last > 0),
        ] {
            if self.wants(above) {
                self.push(POLYLINE, &piece, parent, above);
            }
        }
    }

    fn cut_triangle(&mut self, corners: [u64; 3], parent: usize) {
        for above in [false, true] {
            let sign = if above { 1 } else { -1 };
            let reaches = corners.iter().any(|&id| self.side(id) == sign);
            let is_flat = !above && corners.iter().all(|&id| self.side(id) == 0);
            if !self.wants(above) || !(reaches || is_flat) {
                continue;
            }
            let mut ring = Vec::with_capacity(4);
            for (index, &id) in corners.iter().enumerate() {
                let next = corners[(index + 1) % 3];
                if self.side(id) * sign >= 0 {
                    ring.push(Blend::vertex(id));
                }
                if self.side(id) * self.side(next) < 0 {
                    ring.push(self.cut(id, next));
                }
            }
            match ring.as_slice() {
                [a, b, c] => self.push(TRIANGLE, &[*a, *b, *c], parent, above),
                [a, b, c, d] => {
                    self.push(TRIANGLE, &[*a, *b, *c], parent, above);
                    self.push(TRIANGLE, &[*a, *c, *d], parent, above);
                }
                _ => {}
            }
        }
    }

    fn cut_tetrahedron(&mut self, corners: [u64; 4], parent: usize) {
        for above in [false, true] {
            if !self.wants(above) {
                continue;
            }
            let sign = if above { 1 } else { -1 };
            let on = |wanted: i8| -> Vec<u64> {
                corners
                    .iter()
                    .copied()
                    .filter(|&id| self.side(id) * sign == wanted)
                    .collect()
            };
            let (kept, level, other) = (on(1), on(0), on(-1));
            let vertex = Blend::vertex;
            match (kept.as_slice(), level.as_slice(), other.as_slice()) {
                ([], [_, _, _, _], []) if !above => {
                    self.push_solid(TETRA, &corners.map(vertex), parent, above);
                }
                ([], _, _) => {}
                (_, _, []) => self.push_solid(TETRA, &corners.map(vertex), parent, above),
                (&[a], zeros, others) => {
                    let mut piece = vec![vertex(a)];
                    piece.extend(zeros.iter().map(|&id| vertex(id)));
                    piece.extend(others.iter().map(|&id| self.cut(a, id)));
                    self.push_solid(TETRA, &piece, parent, above);
                }
                (&[a, b], &[zero], &[c]) => {
                    let piece = [
                        vertex(a),
                        vertex(b),
                        self.cut(b, c),
                        self.cut(a, c),
                        vertex(zero),
                    ];
                    self.push_solid(PYRAMID, &piece, parent, above);
                }
                (&[a, b], _, &[c, d]) => {
                    let piece = [
                        vertex(a),
                        self.cut(a, c),
                        self.cut(a, d),
                        vertex(b),
                        self.cut(b, c),
                        self.cut(b, d),
                    ];
                    self.push_solid(WEDGE, &piece, parent, above);
                }
                (&[a, b, c], _, &[d]) => {
                    let piece = [
                        vertex(a),
                        vertex(b),
                        vertex(c),
                        self.cut(a, d),
                        self.cut(b, d),
                        self.cut(c, d),
                    ];
                    self.push_solid(WEDGE, &piece, parent, above);
                }
                _ => {}
            }
        }
    }

    fn push_solid(&mut self, kind: u8, corners: &[Blend], parent: usize, above: bool) {
        let origin = self.position(corners[0]);
        let edge = |corner: usize| sub(self.position(corners[corner]), origin);
        let up = match kind {
            PYRAMID => dot(cross(edge(1), edge(3)), edge(4)),
            _ => dot(cross(edge(1), edge(2)), edge(3)),
        };
        let mut turned = corners.to_vec();
        if up < 0.0 {
            match kind {
                PYRAMID => turned.swap(1, 3),
                WEDGE => {
                    turned.swap(1, 2);
                    turned.swap(4, 5);
                }
                _ => turned.swap(1, 2),
            }
        }
        self.push(kind, &turned, parent, above);
    }
}
