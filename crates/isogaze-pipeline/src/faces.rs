use crate::{geometry::*, tetmesh::QUADRATURE};
use std::collections::{BTreeMap, BTreeSet};

const GAUSS_2: [(f64, f64); 2] = [
    (-0.577_350_269_189_625_8, 1.),
    (0.577_350_269_189_625_8, 1.),
];
const GAUSS_3: [(f64, f64); 3] = [
    (-0.774_596_669_241_483_4, 5. / 9.),
    (0., 8. / 9.),
    (0.774_596_669_241_483_4, 5. / 9.),
];
const CORNERS: [[f64; 2]; 4] = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];

pub(crate) struct FacePoint<'a> {
    pub(crate) shape: &'a [f64],
    pub(crate) position: Vector,
    pub(crate) area: Vector,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SurfaceMeasure {
    pub(crate) nodes: BTreeSet<usize>,
    pub(crate) area: f64,
    pub(crate) outward_area: Vector,
    pub(crate) outward_moment: Vector,
    pub(crate) centroid: Vector,
    pub(crate) node_share: BTreeMap<usize, f64>,
    pub(crate) node_outward_area: BTreeMap<usize, Vector>,
    node_arm: BTreeMap<usize, Vector>,
}

impl SurfaceMeasure {
    pub(crate) fn of(points: &[Vector], faces: &[Vec<usize>]) -> Self {
        let mut measure = Self::default();
        let mut moment = [0.; 3];
        for face in faces {
            measure.nodes.extend(face);
            integrate(points, face, |point| {
                let area = norm(point.area);
                measure.area += area;
                measure.outward_area = add(measure.outward_area, point.area);
                measure.outward_moment =
                    add(measure.outward_moment, cross(point.position, point.area));
                moment = add(moment, scale(point.position, area));
                for (&node, value) in face.iter().zip(point.shape) {
                    let arm = measure.node_arm.entry(node).or_default();
                    *arm = add(*arm, scale(point.position, value * area));
                    *measure.node_share.entry(node).or_default() += value * area;
                    let total = measure.node_outward_area.entry(node).or_default();
                    *total = add(*total, scale(point.area, *value));
                }
            });
        }
        for share in measure.node_share.values_mut() {
            *share /= measure.area;
        }
        measure.centroid = scale(moment, 1. / measure.area);
        for (node, arm) in &mut measure.node_arm {
            let area = measure.node_share[node] * measure.area;
            *arm = subtract(*arm, scale(measure.centroid, area));
        }
        measure
    }

    pub(crate) fn moment_forces(
        &self,
        points: &[Vector],
        moment: Vector,
    ) -> BTreeMap<usize, Vector> {
        let about_centroid = |rotation: Vector| {
            self.node_arm.iter().fold([0.; 3], |sum, (&node, &arm)| {
                let position = subtract(points[node], self.centroid);
                add(sum, cross(position, cross(rotation, arm)))
            })
        };
        let columns = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]].map(about_centroid);
        let rotation = solve(columns, moment);
        self.node_arm
            .iter()
            .map(|(&node, &arm)| (node, cross(rotation, arm)))
            .collect()
    }
}

impl SurfaceMeasure {
    pub(crate) fn of_line(points: &[Vector], nodes: &[usize], has_middle_nodes: bool) -> Self {
        let mut node_share: BTreeMap<usize, f64> = BTreeMap::new();
        let mut length = 0.;
        let (stride, weights): (usize, &[f64]) = if has_middle_nodes {
            (2, &[1. / 6., 4. / 6., 1. / 6.])
        } else {
            (1, &[0.5, 0.5])
        };
        for part in nodes.windows(stride + 1).step_by(stride) {
            let size = norm(subtract(points[part[stride]], points[part[0]]));
            length += size;
            for (&node, weight) in part.iter().zip(weights) {
                *node_share.entry(node).or_default() += weight * size;
            }
        }
        for share in node_share.values_mut() {
            *share /= length;
        }
        let centroid = node_share.iter().fold([0.; 3], |sum, (&node, &share)| {
            add(sum, scale(points[node], share))
        });
        Self {
            nodes: nodes.iter().copied().collect(),
            centroid,
            node_share,
            ..Self::default()
        }
    }
}

fn solve([a, b, c]: [Vector; 3], right: Vector) -> Vector {
    let determinant = dot(a, cross(b, c));
    [cross(b, c), cross(c, a), cross(a, b)].map(|row| dot(row, right) / determinant)
}

pub(crate) fn integrate(points: &[Vector], face: &[usize], mut visit: impl FnMut(FacePoint)) {
    let mut at = |shape: &[f64], along_a: &[f64], along_b: &[f64], weight: f64| {
        let combine = |factors: &[f64]| {
            face.iter()
                .zip(factors)
                .fold([0.; 3], |sum, (&node, &factor)| {
                    add(sum, scale(points[node], factor))
                })
        };
        visit(FacePoint {
            shape,
            position: combine(shape),
            area: scale(cross(combine(along_a), combine(along_b)), weight),
        });
    };
    match face.len() {
        6 => {
            for ([a, b, c], weight) in QUADRATURE {
                let [shape, along_b, along_c] = quadratic_triangle([a, b, c]);
                at(&shape, &along_b, &along_c, 0.5 * weight);
            }
        }
        4 => {
            for (r, wr) in GAUSS_2 {
                for (s, ws) in GAUSS_2 {
                    at(
                        &CORNERS.map(|[a, b]| 0.25 * (1. + a * r) * (1. + b * s)),
                        &CORNERS.map(|[a, b]| 0.25 * a * (1. + b * s)),
                        &CORNERS.map(|[a, b]| 0.25 * b * (1. + a * r)),
                        wr * ws,
                    );
                }
            }
        }
        8 => {
            for (r, wr) in GAUSS_3 {
                for (s, ws) in GAUSS_3 {
                    let [shape, along_r, along_s] = serendipity(r, s);
                    at(&shape, &along_r, &along_s, wr * ws);
                }
            }
        }
        other => unreachable!("a solid element has no face with {other} nodes"),
    }
}

fn quadratic_triangle([a, b, c]: [f64; 3]) -> [[f64; 6]; 3] {
    [
        [
            a * (2. * a - 1.),
            b * (2. * b - 1.),
            c * (2. * c - 1.),
            4. * a * b,
            4. * b * c,
            4. * c * a,
        ],
        [1. - 4. * a, 4. * b - 1., 0., 4. * (a - b), 4. * c, -4. * c],
        [1. - 4. * a, 0., 4. * c - 1., -4. * b, 4. * b, 4. * (a - c)],
    ]
}

pub(crate) const PLACES_ON_SQUARE: [[f64; 2]; 8] = [
    [-1., -1.],
    [1., -1.],
    [1., 1.],
    [-1., 1.],
    [0., -1.],
    [1., 0.],
    [0., 1.],
    [-1., 0.],
];
pub(crate) const PLACES_ON_TRIANGLE: [[f64; 2]; 6] = [
    [0., 0.],
    [1., 0.],
    [0., 1.],
    [0.5, 0.],
    [0.5, 0.5],
    [0., 0.5],
];

pub(crate) fn on_curved_face(corners: &[Vector], [r, s]: [f64; 2]) -> Option<(Vector, Vector)> {
    let combine = |factors: &[f64]| {
        corners
            .iter()
            .zip(factors)
            .fold([0.; 3], |sum, (&point, &factor)| {
                add(sum, scale(point, factor))
            })
    };
    match corners.len() {
        8 => {
            let [shape, along_r, along_s] = serendipity(r, s);
            Some((combine(&shape), cross(combine(&along_r), combine(&along_s))))
        }
        6 => {
            let [shape, along_r, along_s] = quadratic_triangle([1. - r - s, r, s]);
            Some((combine(&shape), cross(combine(&along_r), combine(&along_s))))
        }
        _ => None,
    }
}

fn serendipity(r: f64, s: f64) -> [[f64; 8]; 3] {
    let mut result = [[0.; 8]; 3];
    for (node, [a, b]) in CORNERS.into_iter().enumerate() {
        result[0][node] = 0.25 * (1. + a * r) * (1. + b * s) * (a * r + b * s - 1.);
        result[1][node] = 0.25 * a * (1. + b * s) * (2. * a * r + b * s);
        result[2][node] = 0.25 * b * (1. + a * r) * (a * r + 2. * b * s);
    }
    for (node, side) in [(4, -1.), (6, 1.)] {
        result[0][node] = 0.5 * (1. - r * r) * (1. + side * s);
        result[1][node] = -r * (1. + side * s);
        result[2][node] = 0.5 * side * (1. - r * r);
    }
    for (node, side) in [(5, 1.), (7, -1.)] {
        result[0][node] = 0.5 * (1. - s * s) * (1. + side * r);
        result[1][node] = 0.5 * side * (1. - s * s);
        result[2][node] = -s * (1. + side * r);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn half_cylinder_strip(nodes: usize) -> (Vec<Vector>, Vec<usize>) {
        let at = |angle: f64, z: f64| [angle.sin(), -angle.cos(), z];
        let quarter = std::f64::consts::FRAC_PI_8;
        let mut points = vec![
            at(-quarter, 0.),
            at(quarter, 0.),
            at(quarter, 1.),
            at(-quarter, 1.),
        ];
        if nodes == 8 {
            points.extend([at(0., 0.), at(quarter, 0.5), at(0., 1.), at(-quarter, 0.5)]);
        }
        (points, (0..nodes).collect())
    }

    #[test]
    fn curved_faces_carry_the_exact_projected_area() {
        for (nodes, area_error) in [(4, 0.03), (8, 2e-3)] {
            let (points, face) = half_cylinder_strip(nodes);
            let measure = SurfaceMeasure::of(&points, &[face]);
            let chord = 2. * std::f64::consts::FRAC_PI_8.sin();
            assert!((measure.outward_area[1] + chord).abs() < 1e-12);
            assert!((measure.area / std::f64::consts::FRAC_PI_4 - 1.).abs() < area_error);
            assert!((measure.node_share.values().sum::<f64>() - 1.).abs() < 1e-12);
        }
    }

    #[test]
    fn a_moment_becomes_forces_that_add_up_to_it_without_a_resultant() {
        let points = vec![
            [1., 0., 0.],
            [1., 2., 0.],
            [1., 2., 1.],
            [1., 0., 1.],
            [1., 1., 0.],
            [1., 2., 0.5],
            [1., 1., 1.],
            [1., 0., 0.5],
        ];
        let measure = SurfaceMeasure::of(&points, &[(0..8).collect()]);
        for moment in [[0., 0., 5.], [3., 0., 0.], [1., -2., 4.]] {
            let forces = measure.moment_forces(&points, moment);
            let resultant = forces.values().fold([0.; 3], |sum, &force| add(sum, force));
            let found = forces.iter().fold([0.; 3], |sum, (&node, &force)| {
                add(sum, cross(points[node], force))
            });
            assert!(norm(resultant) < 1e-12);
            assert!(norm(subtract(found, moment)) < 1e-12);
        }
    }
}
