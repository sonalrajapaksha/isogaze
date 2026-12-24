use crate::{
    geometry::{Vector, cross, dot},
    mesh::tetrahedron_volume,
};

const GAUSS: f64 = 0.5773502691896258;
const HEX_NODES: [Vector; 20] = [
    [-1., -1., -1.],
    [1., -1., -1.],
    [1., 1., -1.],
    [-1., 1., -1.],
    [-1., -1., 1.],
    [1., -1., 1.],
    [1., 1., 1.],
    [-1., 1., 1.],
    [0., -1., -1.],
    [1., 0., -1.],
    [0., 1., -1.],
    [-1., 0., -1.],
    [0., -1., 1.],
    [1., 0., 1.],
    [0., 1., 1.],
    [-1., 0., 1.],
    [-1., -1., 0.],
    [1., -1., 0.],
    [1., 1., 0.],
    [-1., 1., 0.],
];

pub(super) fn element_weights(points: &[Vector], selected: Option<&[bool]>) -> Vec<f64> {
    let fraction = |shape: &[f64]| {
        selected.map_or(1., |selection| {
            shape
                .iter()
                .zip(selection)
                .filter_map(|(&shape, &included)| included.then_some(shape))
                .sum::<f64>()
        })
    };
    match points.len() {
        10 => {
            let volume = tetrahedron_volume([points[0], points[1], points[2], points[3]]).abs();
            let mut weights = vec![0.; 10];
            for vertex in 0..4 {
                let mut barycentric = [0.138_196_601_125_010_5; 4];
                barycentric[vertex] = 0.585_410_196_624_968_5;
                let [a, b, c, d] = barycentric;
                let shape = [
                    a * (2. * a - 1.),
                    b * (2. * b - 1.),
                    c * (2. * c - 1.),
                    d * (2. * d - 1.),
                    4. * a * b,
                    4. * b * c,
                    4. * c * a,
                    4. * a * d,
                    4. * b * d,
                    4. * c * d,
                ];
                let weight = 0.25 * volume * fraction(&shape);
                for (stored, basis) in weights.iter_mut().zip(shape) {
                    *stored += basis * weight;
                }
            }
            weights
        }
        count => {
            let mut weights = vec![0.; count];
            for x in [-GAUSS, GAUSS] {
                for y in [-GAUSS, GAUSS] {
                    for z in [-GAUSS, GAUSS] {
                        let shapes = HEX_NODES[..count]
                            .iter()
                            .map(|&node| hex_shape(node, [x, y, z], count == 20))
                            .collect::<Vec<_>>();
                        let mut jacobian = [[0.; 3]; 3];
                        for (point, (_, gradient)) in points.iter().zip(&shapes) {
                            for (axis, row) in jacobian.iter_mut().enumerate() {
                                for (parameter, coefficient) in row.iter_mut().zip(gradient) {
                                    *parameter += point[axis] * coefficient;
                                }
                            }
                        }
                        let determinant = dot(jacobian[0], cross(jacobian[1], jacobian[2])).abs();
                        let projection = selected.map_or(1., |selection| {
                            shapes
                                .iter()
                                .zip(selection)
                                .filter_map(|(&(value, _), &included)| included.then_some(value))
                                .sum::<f64>()
                        });
                        for (weight, (shape, _)) in weights.iter_mut().zip(shapes) {
                            *weight += shape * determinant * projection;
                        }
                    }
                }
            }
            weights
        }
    }
}

fn hex_shape(node: Vector, position: Vector, quadratic: bool) -> (f64, Vector) {
    let factors: Vector = std::array::from_fn(|i| {
        if node[i] == 0. {
            1. - position[i].powi(2)
        } else {
            1. + node[i] * position[i]
        }
    });
    let derivatives: Vector = std::array::from_fn(|i| {
        if node[i] == 0. {
            -2. * position[i]
        } else {
            node[i]
        }
    });
    let corner = !node.contains(&0.);
    let factor = if corner && quadratic {
        dot(node, position) - 2.
    } else {
        1.
    };
    let normalization = if corner { 0.125 } else { 0.25 };
    let product = factors.into_iter().product::<f64>();
    let gradient = std::array::from_fn(|i| {
        let product_derivative = derivatives[i] * factors[(i + 1) % 3] * factors[(i + 2) % 3];
        let factor_derivative = if corner && quadratic { node[i] } else { 0. };
        normalization * (product_derivative * factor + product * factor_derivative)
    });
    (normalization * product * factor, gradient)
}

#[cfg(test)]
mod tests {
    use super::{HEX_NODES, element_weights};

    #[test]
    fn prescribed_face_stores_heat_from_adjacent_free_nodes() {
        let left = HEX_NODES.map(|node| node[0] == -1.);
        let capacity = element_weights(&HEX_NODES, Some(&left));
        let column = |x: f64| {
            HEX_NODES
                .iter()
                .zip(&capacity)
                .filter_map(|(node, &weight)| (node[0] == x).then_some(weight))
                .sum::<f64>()
        };
        assert!((column(-1.) - 8. / 9.).abs() < 1e-12);
        assert!((column(0.) - 8. / 9.).abs() < 1e-12);
        assert!((column(1.) + 4. / 9.).abs() < 1e-12);
    }
}
