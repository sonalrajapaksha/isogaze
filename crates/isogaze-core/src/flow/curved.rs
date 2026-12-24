use crate::Dataset;
use crate::shape::{Element, MAX_NODES};

use super::Point;

pub(crate) fn coordinates(mesh: &Dataset, ids: &[u64]) -> [Point; MAX_NODES] {
    let mut points = [[0.0; 3]; MAX_NODES];
    for (point, &id) in points.iter_mut().zip(ids) {
        *point = mesh.points[id as usize];
    }
    points
}

pub(crate) fn bounds(element: &Element, nodes: &[Point]) -> [[f64; 2]; 3] {
    std::array::from_fn(|axis| {
        let mut values = [0.0; MAX_NODES];
        for (value, node) in values.iter_mut().zip(nodes) {
            *value = node[axis];
        }
        element.range(&values[..element.nodes])
    })
}

pub(crate) fn sample(
    element: &'static Element,
    mesh: &Dataset,
    ids: &[u64],
    point: Point,
) -> Option<(Point, [f64; MAX_NODES])> {
    let nodes = coordinates(mesh, ids);
    let local = element.locate(&nodes[..ids.len()], point)?;
    Some((local, element.functions(local).weights))
}
