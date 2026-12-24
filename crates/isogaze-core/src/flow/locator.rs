use crate::{
    Association, Dataset, Field,
    operators::shape_functions,
    shape::{self, Element, MAX_NODES},
};

use super::{FlowError, curved};

pub type Point = [f64; 3];
type Bounds = [[f64; 2]; 3];

pub(super) fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

pub(super) fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn scale(point: Point, factor: f64) -> Point {
    point.map(|value| value * factor)
}

pub(super) fn norm([x, y, z]: Point) -> f64 {
    x.hypot(y).hypot(z)
}

fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(a, b)| a * b).sum()
}

fn cross([a, b, c]: Point, [x, y, z]: Point) -> Point {
    [b * z - c * y, c * x - a * z, a * y - b * x]
}

#[derive(Clone, Copy)]
enum Shape {
    Tetrahedron,
    Hexahedron,
    Wedge,
    Pyramid,
    Curved(&'static Element),
}

impl Shape {
    fn contains(self, q: Point) -> bool {
        const TOLERANCE: f64 = 1e-9;
        q.iter().all(|v| (-TOLERANCE..=1.0 + TOLERANCE).contains(v))
            && match self {
                Self::Tetrahedron => q.into_iter().sum::<f64>() <= 1.0 + TOLERANCE,
                Self::Wedge => q[0] + q[1] <= 1.0 + TOLERANCE,
                _ => true,
            }
    }
}

struct Cell {
    index: usize,
    shape: Shape,
    bounds: Bounds,
    first: usize,
    end: usize,
    size: f64,
}

impl Cell {
    fn locate<'a>(&self, mesh: &'a Dataset, point: Point) -> Option<CellSample<'a>> {
        let ids = &mesh.cells.connectivity[self.first..self.end];
        if let Shape::Curved(element) = self.shape {
            let (_, weights) = curved::sample(element, mesh, ids, point)?;
            return Some(CellSample {
                cell_index: self.index,
                ids,
                weights,
            });
        }
        let origin = mesh.points[ids[0] as usize];
        let local = |p| scale(sub(p, origin), 1.0 / self.size);
        let wanted = local(point);
        let mut corners = [[0.0; 3]; 8];
        for (corner, &id) in corners.iter_mut().zip(ids) {
            *corner = local(mesh.points[id as usize]);
        }
        let weighted_position = |weights: [f64; 8]| {
            corners
                .into_iter()
                .zip(weights)
                .fold([0.0; 3], |sum, (corner, weight)| {
                    add(sum, scale(corner, weight))
                })
        };
        let sample = |weights: [f64; 8]| CellSample {
            cell_index: self.index,
            ids,
            weights: std::array::from_fn(|i| weights.get(i).copied().unwrap_or(0.0)),
        };
        if matches!(self.shape, Shape::Pyramid) && norm(sub(wanted, corners[4])) <= 1e-12 {
            return Some(sample(shape_functions(ids.len(), [0.5, 0.5, 1.0]).0));
        }
        let mut q = match self.shape {
            Shape::Tetrahedron => [0.25; 3],
            Shape::Wedge => [1.0 / 3.0, 1.0 / 3.0, 0.5],
            _ => [0.5; 3],
        };
        for _ in 0..24 {
            let (weights, derivatives) = shape_functions(ids.len(), q);
            let residual = sub(wanted, weighted_position(weights));
            let distance = norm(residual);
            let [a, b, c] =
                std::array::from_fn(|axis| weighted_position(derivatives.map(|d| d[axis])));
            let determinant = dot(a, cross(b, c));
            if determinant.abs() <= 1e-14 * norm(a) * norm(b) * norm(c) || !determinant.is_finite()
            {
                return None;
            }
            if distance <= 1e-12 && self.shape.contains(q) {
                return Some(sample(weights));
            }
            let step = scale(
                [
                    dot(residual, cross(b, c)),
                    dot(residual, cross(c, a)),
                    dot(residual, cross(a, b)),
                ],
                1.0 / determinant,
            );
            q = (0..8)
                .map(|i| add(q, scale(step, 0.5_f64.powi(i))))
                .find(|&candidate| {
                    let (weights, _) = shape_functions(ids.len(), candidate);
                    norm(sub(wanted, weighted_position(weights))) < distance
                })?;
        }
        None
    }
}

struct Node {
    bounds: Bounds,
    contents: Contents,
}

enum Contents {
    Leaf(std::ops::Range<usize>),
    Split(Box<[Node; 2]>),
}

fn overlaps(bounds: Bounds, point: Point) -> bool {
    bounds.into_iter().zip(point).all(|([lo, hi], x)| {
        let tolerance = (hi - lo) * 1e-10 + lo.abs().max(hi.abs()) * f64::EPSILON * 4.0;
        x >= lo - tolerance && x <= hi + tolerance
    })
}

fn span(bounds: Bounds, axis: usize) -> f64 {
    bounds[axis][1] - bounds[axis][0]
}

impl Node {
    fn build(cells: &mut [Cell], start: usize) -> Self {
        let bounds = cells.iter().fold(cells[0].bounds, |bounds, cell| {
            std::array::from_fn(|i| {
                [
                    bounds[i][0].min(cell.bounds[i][0]),
                    bounds[i][1].max(cell.bounds[i][1]),
                ]
            })
        });
        let contents = if cells.len() <= 8 {
            Contents::Leaf(start..start + cells.len())
        } else {
            let axis = (0..3)
                .max_by(|&a, &b| span(bounds, a).total_cmp(&span(bounds, b)))
                .unwrap();
            let midpoint = cells.len() / 2;
            cells.select_nth_unstable_by(midpoint, |a, b| {
                let center = |cell: &Cell| cell.bounds[axis][0].midpoint(cell.bounds[axis][1]);
                center(a).total_cmp(&center(b)).then(a.index.cmp(&b.index))
            });
            let (left, right) = cells.split_at_mut(midpoint);
            Contents::Split(Box::new([
                Self::build(left, start),
                Self::build(right, start + midpoint),
            ]))
        };
        Self { bounds, contents }
    }

    fn locate<'a>(
        &self,
        cells: &[Cell],
        mesh: &'a Dataset,
        point: Point,
    ) -> Option<CellSample<'a>> {
        if !overlaps(self.bounds, point) {
            return None;
        }
        match &self.contents {
            Contents::Split(children) => children
                .iter()
                .filter_map(|child| child.locate(cells, mesh, point))
                .min_by_key(|sample| sample.cell_index),
            Contents::Leaf(indices) => cells[indices.clone()]
                .iter()
                .filter(|cell| overlaps(cell.bounds, point))
                .filter_map(|cell| cell.locate(mesh, point))
                .min_by_key(|sample| sample.cell_index),
        }
    }
}

pub struct CellLocator<'a> {
    mesh: &'a Dataset,
    cells: Vec<Cell>,
    root: Node,
}

impl<'a> CellLocator<'a> {
    pub fn new(mesh: &'a Dataset) -> Option<Self> {
        Self::build(mesh, &|| false).ok()
    }

    pub(crate) fn build(
        mesh: &'a Dataset,
        cancelled: &impl Fn() -> bool,
    ) -> Result<Self, FlowError> {
        let mut cells = Vec::new();
        let mut first = 0;
        for (index, (&kind, &end)) in mesh
            .cells
            .types
            .iter()
            .zip(mesh.cells.offsets.iter())
            .enumerate()
        {
            if index.is_multiple_of(256) && cancelled() {
                return Err(FlowError::Cancelled);
            }
            let end = end as usize;
            let start = std::mem::replace(&mut first, end);
            let shape = match kind {
                10 => Shape::Tetrahedron,
                12 => Shape::Hexahedron,
                13 => Shape::Wedge,
                14 => Shape::Pyramid,
                _ => match shape::element(kind) {
                    Some(element) if element.is_quadratic() && element.dimension == 3 => {
                        Shape::Curved(element)
                    }
                    _ => continue,
                },
            };
            let ids = &mesh.cells.connectivity[start..end];
            let origin = mesh.points[ids[0] as usize];
            let bounds = match shape {
                Shape::Curved(element) => {
                    let nodes = curved::coordinates(mesh, ids);
                    let nodes = &nodes[..ids.len()];
                    if element.is_turned(nodes) {
                        return Err(FlowError::TurnedCell {
                            cell_index: index,
                            cell_type: kind,
                        });
                    }
                    curved::bounds(element, nodes)
                }
                _ => ids.iter().fold(origin.map(|x| [x, x]), |bounds, &id| {
                    std::array::from_fn(|axis| {
                        let x = mesh.points[id as usize][axis];
                        [bounds[axis][0].min(x), bounds[axis][1].max(x)]
                    })
                }),
            };
            let size = norm(std::array::from_fn(|axis| span(bounds, axis)));
            if size.is_finite() && size > 0.0 {
                cells.push(Cell {
                    index,
                    shape,
                    bounds,
                    size,
                    first: start,
                    end,
                });
            }
        }
        if cells.is_empty() {
            return Err(FlowError::NoSolidCells);
        }
        let root = Node::build(&mut cells, 0);
        Ok(Self { mesh, cells, root })
    }

    pub(super) fn mesh(&self) -> &Dataset {
        self.mesh
    }

    pub fn locate(&self, point: Point) -> Option<CellSample<'a>> {
        self.root.locate(&self.cells, self.mesh, point)
    }

    pub fn bounds(&self) -> Bounds {
        self.root.bounds
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CellSample<'a> {
    pub cell_index: usize,
    ids: &'a [u64],
    weights: [f64; MAX_NODES],
}

impl CellSample<'_> {
    pub fn component(&self, field: &Field, component: usize) -> Option<f64> {
        if component >= field.components {
            return None;
        }
        let value = |tuple| field.values.value_f64(tuple * field.components + component);
        match field.association {
            Association::Cell => value(self.cell_index),
            Association::Point => self
                .ids
                .iter()
                .zip(self.weights)
                .filter(|(_, weight)| *weight != 0.0)
                .try_fold(0.0, |sum, (&id, weight)| {
                    Some(sum + weight * value(id as usize)?)
                }),
        }
    }
}
