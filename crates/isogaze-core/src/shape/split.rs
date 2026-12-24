use super::{Element, Family, element};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub at: [f64; 3],
    pub weights: Vec<(usize, f64)>,
    pub inside: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub cell_type: u8,
    pub places: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Split {
    pub level: u32,
    pub places: Vec<Place>,
    pub pieces: Vec<Piece>,
}

type Step = [usize; 3];

struct Lattice {
    element: &'static Element,
    steps: usize,
    places: Vec<Place>,
    found: HashMap<Step, usize>,
    pieces: Vec<Piece>,
}

pub(super) fn split(element: &'static Element, level: u32) -> Split {
    let steps = 1_usize << level;
    let mut lattice = Lattice {
        element,
        steps,
        places: Vec::new(),
        found: HashMap::new(),
        pieces: Vec::new(),
    };
    match element.family {
        Family::Line => {
            for i in 0..steps {
                lattice.piece(3, &[[i, 0, 0], [i + 1, 0, 0]]);
            }
        }
        Family::Triangle => {
            for corners in triangles(steps) {
                lattice.piece(5, &corners.map(|[i, j]| [i, j, 0]));
            }
        }
        Family::Quad => {
            for j in 0..steps {
                for i in 0..steps {
                    lattice.piece(9, &square(i, j).map(|[i, j]| [i, j, 0]));
                }
            }
        }
        Family::Hexahedron => {
            for k in 0..steps {
                for j in 0..steps {
                    for i in 0..steps {
                        let [a, b, c, d] = square(i, j);
                        let low = [a, b, c, d].map(|[i, j]| [i, j, k]);
                        let high = low.map(|[i, j, k]| [i, j, k + 1]);
                        lattice.piece(12, &[low, high].concat());
                    }
                }
            }
        }
        Family::Wedge => {
            for k in 0..steps {
                for corners in triangles(steps) {
                    let low = corners.map(|[i, j]| [i, j, k]);
                    let high = low.map(|[i, j, k]| [i, j, k + 1]);
                    let ends = if element.is_quadratic() {
                        [high, low]
                    } else {
                        [low, high]
                    };
                    lattice.piece(13, &ends.concat());
                }
            }
        }
        Family::Tetrahedron => lattice.tetrahedra(),
        Family::Pyramid => lattice.pyramids(),
    }
    Split {
        level,
        places: lattice.places,
        pieces: lattice.pieces,
    }
}

fn square(i: usize, j: usize) -> [[usize; 2]; 4] {
    [[i, j], [i + 1, j], [i + 1, j + 1], [i, j + 1]]
}

fn triangles(steps: usize) -> Vec<[[usize; 2]; 3]> {
    let mut triangles = Vec::with_capacity(steps * steps);
    for j in 0..steps {
        for i in 0..steps - j {
            triangles.push([[i, j], [i + 1, j], [i, j + 1]]);
            if i + j + 1 < steps {
                triangles.push([[i + 1, j], [i + 1, j + 1], [i, j + 1]]);
            }
        }
    }
    triangles
}

impl Lattice {
    fn piece(&mut self, cell_type: u8, steps: &[Step]) {
        let places = steps.iter().map(|&step| self.place(step)).collect();
        self.pieces.push(Piece { cell_type, places });
    }

    fn place(&mut self, step: Step) -> usize {
        if let Some(&index) = self.found.get(&step) {
            return index;
        }
        let index = self.places.len();
        self.found.insert(step, index);
        let place = if self.element.family == Family::Pyramid {
            self.pyramid_place(step)
        } else {
            let at = step.map(|part| part as f64 / self.steps as f64);
            Place {
                at,
                weights: weights_of(self.element, at),
                inside: self.is_inside(step),
            }
        };
        self.places.push(place);
        index
    }

    fn is_inside(&self, [i, j, k]: Step) -> bool {
        let within = |part: usize| part > 0 && part < self.steps;
        match self.element.family {
            Family::Line => within(i),
            Family::Triangle => i > 0 && j > 0 && i + j < self.steps,
            Family::Quad => within(i) && within(j),
            Family::Tetrahedron => i > 0 && j > 0 && k > 0 && i + j + k < self.steps,
            Family::Wedge => i > 0 && j > 0 && i + j < self.steps && within(k),
            Family::Hexahedron => within(i) && within(j) && within(k),
            Family::Pyramid => k > 0 && i > 0 && j > 0 && i + k < self.steps && j + k < self.steps,
        }
    }

    fn pyramid_place(&self, step: Step) -> Place {
        let [i, j, k] = step;
        let width = self.steps - k;
        let part = |count: usize| count as f64 / self.steps as f64;
        let at = if width == 0 {
            [0.5, 0.5, 1.0]
        } else {
            [i as f64 / width as f64, j as f64 / width as f64, part(k)]
        };
        let side = match (i, j) {
            _ if k == 0 => None,
            (_, 0) => Some((1, i)),
            (0, _) => Some((4, width - j)),
            _ if i == width => Some((2, j)),
            _ if j == width => Some((3, width - i)),
            _ => None,
        };
        let weights = match side {
            Some((face, along)) => {
                let face = self.element.faces[face];
                let triangle = element(Element::face_type(face.len())).unwrap_or(self.element);
                weights_of(triangle, [part(along), part(k), 0.0])
                    .into_iter()
                    .map(|(node, weight)| (face[node], weight))
                    .collect()
            }
            None => weights_of(self.element, at),
        };
        Place {
            at,
            weights,
            inside: self.is_inside(step),
        }
    }

    fn tetrahedra(&mut self) {
        const PATHS: [[usize; 3]; 6] = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        for z in 0..self.steps {
            for y in z..self.steps {
                for x in y..self.steps {
                    for (index, path) in PATHS.iter().enumerate() {
                        let mut corner = [x, y, z];
                        let mut corners = [corner; 4];
                        for (next, &axis) in path.iter().enumerate() {
                            corner[axis] += 1;
                            corners[next + 1] = corner;
                        }
                        if corners.iter().any(|[x, y, z]| x < y || y < z) {
                            continue;
                        }
                        if matches!(index, 1 | 2 | 5) {
                            corners.swap(2, 3);
                        }
                        self.piece(10, &corners.map(|[x, y, z]| [x - y, y - z, z]));
                    }
                }
            }
        }
    }

    fn pyramids(&mut self) {
        for k in 0..self.steps {
            let width = self.steps - k;
            let low = |[i, j]: [usize; 2]| [i, j, k];
            let high = |[i, j]: [usize; 2]| [i, j, k + 1];
            for j in 0..width {
                for i in 0..width {
                    let [a, b, c, d] = square(i, j).map(low);
                    self.piece(14, &[a, b, c, d, high([i, j])]);
                    if i + 1 < width && j + 1 < width {
                        let [a, b, c, d] = square(i, j).map(high);
                        self.piece(14, &[a, d, c, b, low([i + 1, j + 1])]);
                    }
                    if i + 1 < width {
                        self.piece(
                            10,
                            &[
                                low([i + 1, j]),
                                low([i + 1, j + 1]),
                                high([i, j]),
                                high([i + 1, j]),
                            ],
                        );
                    }
                    if j + 1 < width {
                        self.piece(
                            10,
                            &[
                                low([i, j + 1]),
                                low([i + 1, j + 1]),
                                high([i, j + 1]),
                                high([i, j]),
                            ],
                        );
                    }
                }
            }
        }
    }
}

fn weights_of(element: &Element, at: [f64; 3]) -> Vec<(usize, f64)> {
    let functions = element.functions(at);
    functions.weights[..element.nodes]
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, weight)| *weight != 0.0)
        .collect()
}
