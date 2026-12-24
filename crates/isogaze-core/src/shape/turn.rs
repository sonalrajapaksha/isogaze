use super::{
    Element, Family,
    bernstein::{Bounded, sample_places},
    is_quadratic, table,
};
use std::sync::OnceLock;

const STRAIGHT: f64 = 1e-12;
const TURNED: f64 = 1e-9;
const CERTAIN: f64 = 1e-3;

type Slopes = Vec<[f64; 3]>;

impl Element {
    pub fn node_place(&self, node: usize) -> [f64; 3] {
        let square = |corner: usize| match corner % 4 {
            0 => [0.0, 0.0],
            1 => [1.0, 0.0],
            2 => [1.0, 1.0],
            _ => [0.0, 1.0],
        };
        let corner = |corner: usize| match self.family {
            Family::Line => [corner as f64, 0.0, 0.0],
            Family::Triangle | Family::Tetrahedron => {
                std::array::from_fn(|axis| f64::from(u8::from(axis + 1 == corner)))
            }
            Family::Wedge => {
                let on = |index: usize| f64::from(u8::from(corner % 3 == index));
                [on(1), on(2), (corner / 3) as f64]
            }
            Family::Pyramid if corner == 4 => [0.5, 0.5, 1.0],
            Family::Quad | Family::Pyramid | Family::Hexahedron => {
                let [r, s] = square(corner);
                [r, s, (corner / 4) as f64]
            }
        };
        if node < self.corners {
            return corner(node);
        }
        if let Some(edge) = self.edges.iter().find(|edge| edge.middle == Some(node)) {
            let [a, b] = edge.ends.map(corner);
            if self.family == Family::Pyramid && edge.ends[1] == 4 {
                return [a[0], a[1], 0.5];
            }
            return std::array::from_fn(|axis| 0.5 * (a[axis] + b[axis]));
        }
        let around = self.faces.iter().find(|face| face.get(8) == Some(&node));
        match around {
            Some(face) => {
                let [a, _, c, _] = [face[0], face[1], face[2], face[3]].map(corner);
                std::array::from_fn(|axis| 0.5 * (a[axis] + c[axis]))
            }
            None if self.dimension == 2 => [0.5, 0.5, 0.0],
            None => [0.5; 3],
        }
    }

    pub fn is_turned(&'static self, nodes: &[[f64; 3]]) -> bool {
        if !is_quadratic(self.cell_type) || self.is_straight(nodes) {
            return false;
        }
        let origin = nodes[0];
        let arms: Vec<[f64; 3]> = nodes
            .iter()
            .map(|node| std::array::from_fn(|axis| node[axis] - origin[axis]))
            .collect();
        let tangents: Vec<[[f64; 3]; 3]> = self
            .check_slopes()
            .iter()
            .map(|slopes| {
                let mut tangents = [[0.0; 3]; 3];
                for (arm, slope) in arms.iter().zip(slopes) {
                    for (tangent, part) in tangents.iter_mut().zip(slope) {
                        for axis in 0..3 {
                            tangent[axis] += part * arm[axis];
                        }
                    }
                }
                tangents
            })
            .collect();
        let sizes: Vec<f64> = match self.dimension {
            3 => tangents
                .iter()
                .map(|[a, b, c]| dot(cross(*a, *b), *c))
                .collect(),
            2 => along_the_mean(tangents.iter().map(|[a, b, _]| cross(*a, *b)).collect()),
            _ => along_the_mean(tangents.iter().map(|[a, ..]| *a).collect()),
        };
        let turn = if sizes.iter().sum::<f64>() < 0.0 {
            -1.0
        } else {
            1.0
        };
        let sizes: Vec<f64> = sizes.into_iter().map(|size| turn * size).collect();
        let most = sizes
            .iter()
            .fold(0.0_f64, |most, size| most.max(size.abs()));
        sizes.iter().any(|&size| size < -TURNED * most)
            || Bounded::through(self.check_nodes(), sizes)
                .goes_below(-TURNED * most, -CERTAIN * most)
    }

    fn check_nodes(&self) -> [usize; 3] {
        match self.family {
            Family::Line => [2, 1, 1],
            Family::Triangle => [3, 3, 1],
            Family::Quad => [4, 4, 1],
            Family::Tetrahedron => [4, 4, 4],
            Family::Wedge => [5, 5, 6],
            Family::Pyramid | Family::Hexahedron => [6, 6, 6],
        }
    }

    fn check_places(&self) -> Vec<[f64; 3]> {
        let [a, b, c] = self.check_nodes();
        let mut places = Vec::with_capacity(a * b * c);
        for u in sample_places(a) {
            for v in sample_places(b) {
                places.extend(sample_places(c).map(|w| match self.family {
                    Family::Line => [u, 0.0, 0.0],
                    Family::Triangle => [u * (1.0 - v), v, 0.0],
                    Family::Quad => [u, v, 0.0],
                    Family::Tetrahedron => [u * (1.0 - v) * (1.0 - w), v * (1.0 - w), w],
                    Family::Wedge => [u * (1.0 - v), v, w],
                    Family::Pyramid | Family::Hexahedron => [u, v, w],
                }));
            }
        }
        places
    }

    fn is_straight(&self, nodes: &[[f64; 3]]) -> bool {
        (0..3).all(|axis| {
            let mut parts = [0.0; super::MAX_NODES];
            for (part, node) in parts.iter_mut().zip(nodes) {
                *part = node[axis] - nodes[0][axis];
            }
            let size = parts
                .iter()
                .fold(0.0_f64, |most, part| most.max(part.abs()));
            self.bends(&parts[..self.nodes])
                .iter()
                .all(|bend| bend.abs() <= STRAIGHT * size)
        }) && self.corners == self.dimension + 1
    }

    fn check_slopes(&'static self) -> &'static [Slopes] {
        static FOUND: [OnceLock<Vec<Slopes>>; table::ELEMENTS.len()] =
            [const { OnceLock::new() }; table::ELEMENTS.len()];
        let row = table::ELEMENTS
            .iter()
            .position(|element| element.cell_type == self.cell_type)
            .unwrap_or_default();
        FOUND[row].get_or_init(|| {
            self.check_places()
                .into_iter()
                .map(|at| {
                    let mut slopes = self.functions(at).slopes[..self.nodes].to_vec();
                    if self.family == Family::Pyramid {
                        for slope in &mut slopes {
                            slope[0] /= 1.0 - at[2];
                            slope[1] /= 1.0 - at[2];
                        }
                    }
                    slopes
                })
                .collect()
        })
    }
}

fn along_the_mean(vectors: Vec<[f64; 3]>) -> Vec<f64> {
    let sum = vectors.iter().fold([0.0; 3], |sum: [f64; 3], vector| {
        std::array::from_fn(|axis| sum[axis] + vector[axis])
    });
    vectors.into_iter().map(|vector| dot(vector, sum)).collect()
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
