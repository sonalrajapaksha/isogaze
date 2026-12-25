use crate::{
    geometry::*,
    solid_mesh::{SolidMesh, side_nodes},
};

const FACING: f64 = -0.3;
const STRAIGHT_ACROSS: f64 = 0.7;

pub(crate) type Sides = Vec<(usize, usize)>;

struct Facet {
    corners: [Vector; 3],
    normal: Vector,
    centre: Vector,
    reach: f64,
}

fn facets(mesh: &SolidMesh, points: &[Vector], sides: &Sides) -> Vec<Facet> {
    sides
        .iter()
        .flat_map(|&(element, side)| {
            let nodes = side_nodes(&mesh.elements, element, side);
            let triangles: &[[usize; 3]] = match nodes.len() {
                4 => &[[0, 1, 2], [0, 2, 3]],
                8 => &[
                    [0, 4, 7],
                    [1, 5, 4],
                    [2, 6, 5],
                    [3, 7, 6],
                    [4, 5, 6],
                    [4, 6, 7],
                ],
                _ => &[[0, 3, 5], [1, 4, 3], [2, 5, 4], [3, 4, 5]],
            };
            triangles
                .iter()
                .map(|corners| corners.map(|corner| points[nodes[corner]]))
                .collect::<Vec<_>>()
        })
        .filter_map(|corners| {
            let [a, b, c] = corners;
            let normal = unit(cross(subtract(b, a), subtract(c, a)))?;
            let centre = scale(add(add(a, b), c), 1. / 3.);
            let reach = corners
                .iter()
                .map(|&corner| norm(subtract(corner, centre)))
                .fold(0., f64::max);
            Some(Facet {
                corners,
                normal,
                centre,
                reach,
            })
        })
        .collect()
}

fn nearest_on(facet: &Facet, point: Vector) -> Vector {
    let [a, b, c] = facet.corners;
    let on_edge = |from: Vector, to: Vector| {
        let along = subtract(to, from);
        let part = (dot(subtract(point, from), along) / dot(along, along)).clamp(0., 1.);
        add(from, scale(along, part))
    };
    let height = dot(subtract(point, a), facet.normal);
    let below = subtract(point, scale(facet.normal, height));
    let is_inside = [[a, b], [b, c], [c, a]].iter().all(|&[from, to]| {
        dot(
            cross(subtract(to, from), subtract(below, from)),
            facet.normal,
        ) >= 0.
    });
    if is_inside {
        return below;
    }
    let distance = |other: &Vector| norm(subtract(*other, point));
    [on_edge(a, b), on_edge(b, c), on_edge(c, a)]
        .into_iter()
        .min_by(|one, other| distance(one).total_cmp(&distance(other)))
        .expect("a triangle has edges")
}

pub(crate) struct Opposite {
    facets: Vec<Facet>,
}

impl Opposite {
    pub(crate) fn new(mesh: &SolidMesh, points: &[Vector], sides: &Sides) -> Self {
        Self {
            facets: facets(mesh, points, sides),
        }
    }

    pub(crate) fn gap(&self, point: Vector, normal: Option<Vector>) -> Option<f64> {
        let mut best: Option<(f64, f64)> = None;
        for facet in &self.facets {
            let limit = best.map_or(f64::INFINITY, |(distance, _)| distance);
            if norm(subtract(point, facet.centre)) - facet.reach >= limit
                || normal.is_some_and(|normal| dot(normal, facet.normal) > FACING)
            {
                continue;
            }
            let across = subtract(point, nearest_on(facet, point));
            let distance = norm(across);
            if distance < limit {
                best = Some((distance, dot(across, facet.normal)));
            }
        }
        best.filter(|(distance, gap)| gap.abs() >= STRAIGHT_ACROSS * distance)
            .map(|(_, gap)| gap)
    }
}

pub(crate) fn side_normal(mesh: &SolidMesh, points: &[Vector], side: (usize, usize)) -> Vector {
    let nodes = side_nodes(&mesh.elements, side.0, side.1);
    let at = |corner: usize| points[nodes[corner]];
    let area = if matches!(nodes.len(), 4 | 8) {
        cross(subtract(at(2), at(0)), subtract(at(3), at(1)))
    } else {
        cross(subtract(at(1), at(0)), subtract(at(2), at(0)))
    };
    unit(area).unwrap_or_default()
}

pub(crate) fn gaps_of_side(
    mesh: &SolidMesh,
    points: &[Vector],
    side: (usize, usize),
    opposite: &Opposite,
) -> Vec<Option<f64>> {
    let normal = side_normal(mesh, points, side);
    side_nodes(&mesh.elements, side.0, side.1)
        .into_iter()
        .map(|node| opposite.gap(points[node], Some(normal)))
        .collect()
}

pub(crate) fn deepest_overlap(
    mesh: &SolidMesh,
    points: &[Vector],
    sides: &Sides,
    opposite: &Sides,
) -> f64 {
    let opposite = Opposite::new(mesh, points, opposite);
    sides
        .iter()
        .flat_map(|&side| gaps_of_side(mesh, points, side, &opposite))
        .flatten()
        .fold(0., |deepest, gap| f64::max(deepest, -gap))
}
