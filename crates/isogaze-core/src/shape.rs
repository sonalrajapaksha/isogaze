use std::sync::OnceLock;

mod locate;
mod split;
mod table;

pub use split::{Piece, Place, Split};

pub const MAX_NODES: usize = 27;
pub const MAX_LEVEL: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Edge {
    pub ends: [usize; 2],
    pub middle: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    Line,
    Triangle,
    Quad,
    Tetrahedron,
    Pyramid,
    Wedge,
    Hexahedron,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Element {
    pub cell_type: u8,
    pub corners: usize,
    pub nodes: usize,
    pub dimension: usize,
    pub edges: &'static [Edge],
    pub faces: &'static [&'static [usize]],
    family: Family,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Functions {
    pub weights: [f64; MAX_NODES],
    pub slopes: [[f64; 3]; MAX_NODES],
}

pub fn element(cell_type: u8) -> Option<&'static Element> {
    table::ELEMENTS
        .iter()
        .find(|element| element.cell_type == cell_type)
}

pub fn is_quadratic(cell_type: u8) -> bool {
    matches!(cell_type, 21..=29)
}

#[derive(Debug, Clone, Copy)]
struct Term {
    value: f64,
    slope: [f64; 3],
}

impl Term {
    fn axis(at: [f64; 3], axis: usize) -> Self {
        Self {
            value: at[axis],
            slope: std::array::from_fn(|other| f64::from(u8::from(other == axis))),
        }
    }

    fn rest(self) -> Self {
        Self {
            value: 1.0 - self.value,
            slope: self.slope.map(|part| -part),
        }
    }

    fn plus(self, other: Self) -> Self {
        Self {
            value: self.value + other.value,
            slope: std::array::from_fn(|axis| self.slope[axis] + other.slope[axis]),
        }
    }

    fn times(self, other: Self) -> Self {
        Self {
            value: self.value * other.value,
            slope: std::array::from_fn(|axis| {
                self.slope[axis] * other.value + self.value * other.slope[axis]
            }),
        }
    }

    fn scaled(self, factor: f64) -> Self {
        Self {
            value: self.value * factor,
            slope: self.slope.map(|part| part * factor),
        }
    }

    fn hill(self) -> Self {
        self.times(self.rest()).scaled(4.0)
    }
}

impl Functions {
    fn term(&self, node: usize) -> Term {
        Term {
            value: self.weights[node],
            slope: self.slopes[node],
        }
    }

    fn add(&mut self, node: usize, term: Term, factor: f64) {
        self.weights[node] += factor * term.value;
        for (sum, part) in self.slopes[node].iter_mut().zip(term.slope) {
            *sum += factor * part;
        }
    }
}

impl Element {
    pub fn is_quadratic(&self) -> bool {
        self.nodes > self.corners
    }

    pub fn face_type(face: &[usize]) -> u8 {
        match face.len() {
            3 => 5,
            4 => 9,
            6 => 22,
            8 => 23,
            _ => 28,
        }
    }

    pub fn functions(&self, at: [f64; 3]) -> Functions {
        let mut functions = self.corner_functions(at);
        if !self.is_quadratic() {
            return functions;
        }
        let corners = functions;
        for (index, edge) in self.edges.iter().enumerate() {
            let Some(middle) = edge.middle else { continue };
            let bend = self.edge_bend(index, edge.ends, at, &corners);
            functions.add(middle, bend, 1.0);
            for end in edge.ends {
                functions.add(end, bend, -0.5);
            }
        }
        match self.nodes {
            9 => {
                let bend = Term::axis(at, 0).hill().times(Term::axis(at, 1).hill());
                self.add_face_bend(&mut functions, &[0, 1, 2, 3, 4, 5, 6, 7, 8], bend);
            }
            27 => {
                let hills = [0, 1, 2].map(|axis| Term::axis(at, axis).hill());
                for (index, face) in self.faces.iter().enumerate() {
                    let axis = index / 2;
                    let along = Term::axis(at, axis);
                    let depth = if index.is_multiple_of(2) { along.rest() } else { along };
                    let bend = hills[(axis + 1) % 3]
                        .times(hills[(axis + 2) % 3])
                        .times(depth);
                    self.add_face_bend(&mut functions, face, bend);
                }
                let bend = hills[0].times(hills[1]).times(hills[2]);
                for node in 0..26 {
                    let factor = match node {
                        0..8 => -0.125,
                        8..20 => 0.25,
                        _ => -0.5,
                    };
                    functions.add(node, bend, factor);
                }
                functions.add(26, bend, 1.0);
            }
            _ => {}
        }
        functions
    }

    fn add_face_bend(&self, functions: &mut Functions, face: &[usize], bend: Term) {
        for (place, &node) in face.iter().enumerate() {
            let factor = match place {
                0..4 => 0.25,
                4..8 => -0.5,
                _ => 1.0,
            };
            functions.add(node, bend, factor);
        }
    }

    fn corner_functions(&self, at: [f64; 3]) -> Functions {
        let mut functions = Functions {
            weights: [0.0; MAX_NODES],
            slopes: [[0.0; 3]; MAX_NODES],
        };
        let [r, s] = [0, 1].map(|axis| Term::axis(at, axis));
        let mut set = |node: usize, term: Term| {
            functions.weights[node] = term.value;
            functions.slopes[node] = term.slope;
        };
        match self.family {
            Family::Line => {
                set(0, r.rest());
                set(1, r);
            }
            Family::Triangle => {
                set(0, r.plus(s).rest());
                set(1, r);
                set(2, s);
            }
            Family::Quad => {
                let base = [
                    r.rest().times(s.rest()),
                    r.times(s.rest()),
                    r.times(s),
                    r.rest().times(s),
                ];
                for (node, term) in base.into_iter().enumerate() {
                    set(node, term);
                }
            }
            _ => {
                let (weights, slopes) = solid_corner_functions(self.corners, at);
                functions.weights[..8].copy_from_slice(&weights);
                functions.slopes[..8].copy_from_slice(&slopes);
            }
        }
        functions
    }

    fn edge_bend(&self, index: usize, ends: [usize; 2], at: [f64; 3], corners: &Functions) -> Term {
        let [r, s, t] = [0, 1, 2].map(|axis| Term::axis(at, axis));
        let across = |term: Term, side: bool| if side { term } else { term.rest() };
        let on = |node: usize| [matches!(node % 4, 1 | 2), node % 4 > 1, node > 3];
        match self.family {
            Family::Line | Family::Triangle | Family::Tetrahedron => corners
                .term(ends[0])
                .times(corners.term(ends[1]))
                .scaled(4.0),
            Family::Quad | Family::Hexahedron => {
                let [first, second] = ends.map(on);
                let mut bend = Term {
                    value: 1.0,
                    slope: [0.0; 3],
                };
                for (axis, term) in [r, s, t].into_iter().enumerate().take(self.dimension) {
                    bend = bend.times(if first[axis] == second[axis] {
                        across(term, first[axis])
                    } else {
                        term.hill()
                    });
                }
                bend
            }
            Family::Wedge => {
                let triangle = [r.plus(s).rest(), r, s];
                if index < 6 {
                    let [a, b] = ends.map(|node| triangle[node % 3]);
                    a.times(b).scaled(4.0).times(across(t, index > 2))
                } else {
                    triangle[ends[0]].times(t.hill())
                }
            }
            Family::Pyramid if index < 4 => {
                let (along, side) = if index.is_multiple_of(2) { (r, s) } else { (s, r) };
                let far = matches!(index, 1 | 2);
                let near = across(side, far);
                let bulge = t.rest().plus(near.rest().times(t).scaled(2.0));
                along.hill().times(near).times(t.rest()).times(bulge)
            }
            Family::Pyramid => {
                let [right, back, _] = on(ends[0]);
                across(r, right).times(across(s, back)).times(t.hill())
            }
        }
    }

    pub fn position(&self, nodes: &[[f64; 3]], at: [f64; 3]) -> [f64; 3] {
        let functions = self.functions(at);
        let mut sum = [0.0; 3];
        for (node, weight) in nodes.iter().zip(functions.weights) {
            for (part, coordinate) in sum.iter_mut().zip(node) {
                *part += weight * coordinate;
            }
        }
        sum
    }

    pub fn tangents(&self, nodes: &[[f64; 3]], at: [f64; 3]) -> [[f64; 3]; 3] {
        let functions = self.functions(at);
        let origin = nodes[0];
        let mut tangents = [[0.0; 3]; 3];
        for (node, slope) in nodes.iter().zip(functions.slopes) {
            for (tangent, part) in tangents.iter_mut().zip(slope) {
                for axis in 0..3 {
                    tangent[axis] += part * (node[axis] - origin[axis]);
                }
            }
        }
        tangents
    }

    pub fn bends(&self, values: &[f64]) -> [f64; MAX_NODES] {
        let mut bends = [0.0; MAX_NODES];
        for edge in self.edges {
            if let Some(middle) = edge.middle {
                let [a, b] = edge.ends.map(|end| values[end]);
                bends[middle] = values[middle] - (a + 0.5 * (b - a));
            }
        }
        let mean = |nodes: &[usize]| {
            let first = values[nodes[0]];
            let sum: f64 = nodes.iter().map(|&node| values[node] - first).sum();
            first + sum / nodes.len() as f64
        };
        let mut set_face = |face: &[usize]| {
            let edges: f64 = face[4..8].iter().map(|&node| bends[node]).sum();
            bends[face[8]] = values[face[8]] - mean(&face[..4]) - 0.5 * edges;
        };
        match self.nodes {
            9 => set_face(&[0, 1, 2, 3, 4, 5, 6, 7, 8]),
            27 => {
                for face in self.faces {
                    set_face(face);
                }
                let edges: f64 = bends[8..20].iter().sum();
                let faces: f64 = bends[20..26].iter().sum();
                bends[26] =
                    values[26] - mean(&[0, 1, 2, 3, 4, 5, 6, 7]) - 0.25 * edges - 0.5 * faces;
            }
            _ => {}
        }
        bends
    }

    pub fn range(&self, values: &[f64]) -> [f64; 2] {
        let mut range = [f64::INFINITY, f64::NEG_INFINITY];
        for &value in &values[..self.corners] {
            range = [range[0].min(value), range[1].max(value)];
        }
        if !self.is_quadratic() {
            return range;
        }
        let bends = self.bends(values);
        let edge_nodes = self.corners..self.corners + self.edges.len();
        let (edge_sum, face_sum) = match self.family {
            Family::Line => (1.0, 0.0),
            Family::Triangle => (4.0 / 3.0, 0.0),
            Family::Tetrahedron => (1.5, 0.0),
            Family::Quad => (2.0, 1.0),
            Family::Wedge => (7.0 / 3.0, 0.0),
            Family::Pyramid | Family::Hexahedron => (3.0, 3.0),
        };
        let mut widen = |nodes: std::ops::Range<usize>, most: f64| {
            let (low, high) = bends[nodes]
                .iter()
                .fold((0.0_f64, 0.0_f64), |(low, high), &bend| {
                    (low.min(bend), high.max(bend))
                });
            range = [range[0] + most * low, range[1] + most * high];
        };
        widen(edge_nodes.clone(), edge_sum);
        match self.nodes {
            9 => widen(8..9, face_sum),
            27 => {
                widen(20..26, face_sum);
                widen(26..27, 1.0);
            }
            _ => {}
        }
        range
    }

    pub fn straight_error(&self, values: &[f64], level: u32) -> f64 {
        if !self.is_quadratic() {
            return 0.0;
        }
        let bends = self.bends(values).map(f64::abs);
        let largest = |nodes: &[usize]| nodes.iter().fold(0.0_f64, |sum, &n| sum.max(bends[n]));
        let edges = match self.family {
            Family::Quad => largest(&[4, 6]) + largest(&[5, 7]),
            Family::Hexahedron => {
                largest(&[8, 10, 12, 14]) + largest(&[9, 11, 13, 15]) + largest(&[16, 17, 18, 19])
            }
            Family::Pyramid => 2.0 * bends[5..13].iter().sum::<f64>(),
            _ => bends[self.corners..self.corners + self.edges.len()]
                .iter()
                .sum(),
        };
        let inner = match self.nodes {
            9 => 2.0 * bends[8],
            27 => {
                let pairs = largest(&[20, 21]) + largest(&[22, 23]) + largest(&[24, 25]);
                2.0 * pairs + 3.0 * bends[26]
            }
            _ => 0.0,
        };
        (edges + inner) / f64::from(1_u32 << (2 * level))
    }

    pub fn split(&'static self, level: u32) -> &'static Split {
        static SPLITS: OnceLock<Vec<OnceLock<Split>>> = OnceLock::new();
        let level = level.min(MAX_LEVEL);
        let levels = MAX_LEVEL as usize + 1;
        let splits = SPLITS.get_or_init(|| {
            (0..table::ELEMENTS.len() * levels)
                .map(|_| OnceLock::new())
                .collect()
        });
        let row = table::ELEMENTS
            .iter()
            .position(|element| element.cell_type == self.cell_type)
            .unwrap_or_default();
        splits[row * levels + level as usize].get_or_init(|| split::split(self, level))
    }
}

pub(crate) type CornerWeights = [f64; 8];
pub(crate) type CornerSlopes = [[f64; 3]; 8];

pub(crate) fn solid_corner_functions(
    corner_count: usize,
    [r, s, t]: [f64; 3],
) -> (CornerWeights, CornerSlopes) {
    let mut weights = [0.0; 8];
    let mut slopes = [[0.0; 3]; 8];
    let (r0, s0, t0) = (1.0 - r, 1.0 - s, 1.0 - t);
    let base = [
        (r0 * s0, [-s0, -r0]),
        (r * s0, [s0, -r]),
        (r * s, [s, r]),
        (r0 * s, [-s, r0]),
    ];
    match corner_count {
        4 => {
            weights[..4].copy_from_slice(&[1.0 - r - s - t, r, s, t]);
            slopes[..4].copy_from_slice(&[
                [-1.0, -1.0, -1.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ]);
        }
        5 => {
            for (index, (weight, [dr, ds])) in base.into_iter().enumerate() {
                weights[index] = weight * t0;
                slopes[index] = [dr * t0, ds * t0, -weight];
            }
            weights[4] = t;
            slopes[4] = [0.0, 0.0, 1.0];
        }
        6 => {
            let triangle = [
                (1.0 - r - s, [-1.0, -1.0]),
                (r, [1.0, 0.0]),
                (s, [0.0, 1.0]),
            ];
            for (index, (weight, [dr, ds])) in triangle.into_iter().enumerate() {
                weights[index] = weight * t0;
                slopes[index] = [dr * t0, ds * t0, -weight];
                weights[index + 3] = weight * t;
                slopes[index + 3] = [dr * t, ds * t, weight];
            }
        }
        _ => {
            for (index, (weight, [dr, ds])) in base.into_iter().enumerate() {
                weights[index] = weight * t0;
                slopes[index] = [dr * t0, ds * t0, -weight];
                weights[index + 4] = weight * t;
                slopes[index + 4] = [dr * t, ds * t, weight];
            }
        }
    }
    (weights, slopes)
}
