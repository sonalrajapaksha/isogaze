use crate::{
    faces::{PLACES_ON_SQUARE, PLACES_ON_TRIANGLE, on_curved_face},
    geometry::*,
    solid_mesh::{SolidMesh, side_nodes},
};
use std::collections::BTreeMap;

const FACING: f64 = -0.3;
const STRAIGHT_ACROSS: f64 = 0.7;

pub(crate) type Sides = Vec<(usize, usize)>;

struct Facet {
    face: Vec<Vector>,
    places: [[f64; 2]; 3],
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
            let places: &[[f64; 2]] = match nodes.len() {
                4 | 8 => &PLACES_ON_SQUARE,
                _ => &PLACES_ON_TRIANGLE,
            };
            let face: Vec<Vector> = nodes.iter().map(|&node| points[node]).collect();
            triangles
                .iter()
                .map(|corners| {
                    (
                        face.clone(),
                        corners.map(|corner| places[corner]),
                        corners.map(|corner| face[corner]),
                    )
                })
                .collect::<Vec<_>>()
        })
        .filter_map(|(face, places, corners)| {
            let [a, b, c] = corners;
            let normal = unit(cross(subtract(b, a), subtract(c, a)))?;
            let centre = scale(add(add(a, b), c), 1. / 3.);
            let reach = corners
                .iter()
                .map(|&corner| norm(subtract(corner, centre)))
                .fold(0., f64::max);
            Some(Facet {
                face,
                places,
                corners,
                normal,
                centre,
                reach,
            })
        })
        .collect()
}

fn bulge(facet: &Facet, foot: Vector) -> f64 {
    let [a, b, c] = facet.corners;
    let whole = dot(cross(subtract(b, a), subtract(c, a)), facet.normal);
    let share = |from: Vector, to: Vector| {
        dot(
            cross(subtract(from, foot), subtract(to, foot)),
            facet.normal,
        ) / whole
    };
    let shares = [share(b, c), share(c, a), share(a, b)];
    let place = std::array::from_fn(|axis| {
        (0..3)
            .map(|corner| shares[corner] * facet.places[corner][axis])
            .sum()
    });
    on_curved_face(&facet.face, place).map_or(0., |(true_foot, _)| {
        dot(subtract(true_foot, foot), facet.normal)
    })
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
        let mut best: Option<(f64, f64, &Facet, Vector)> = None;
        for facet in &self.facets {
            let limit = best
                .as_ref()
                .map_or(f64::INFINITY, |&(distance, ..)| distance);
            if norm(subtract(point, facet.centre)) - facet.reach >= limit
                || normal.is_some_and(|normal| dot(normal, facet.normal) > FACING)
            {
                continue;
            }
            let foot = nearest_on(facet, point);
            let across = subtract(point, foot);
            let distance = norm(across);
            if distance < limit {
                best = Some((distance, dot(across, facet.normal), facet, foot));
            }
        }
        best.filter(|(distance, gap, ..)| gap.abs() >= STRAIGHT_ACROSS * distance)
            .map(|(_, gap, facet, foot)| gap - bulge(facet, foot))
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

pub(crate) fn node_normals(
    mesh: &SolidMesh,
    points: &[Vector],
    sides: &Sides,
) -> BTreeMap<usize, Vector> {
    let mut sums: BTreeMap<usize, Vector> = BTreeMap::new();
    for &side in sides {
        let nodes = side_nodes(&mesh.elements, side.0, side.1);
        let face: Vec<Vector> = nodes.iter().map(|&node| points[node]).collect();
        let places: &[[f64; 2]] = if nodes.len() == 8 {
            &PLACES_ON_SQUARE
        } else {
            &PLACES_ON_TRIANGLE
        };
        for (corner, &node) in nodes.iter().enumerate() {
            let normal = on_curved_face(&face, places.get(corner).copied().unwrap_or_default())
                .and_then(|(_, area)| unit(area))
                .unwrap_or_else(|| side_normal(mesh, points, side));
            let sum = sums.entry(node).or_default();
            *sum = add(*sum, normal);
        }
    }
    sums.into_iter()
        .filter_map(|(node, sum)| Some((node, unit(sum)?)))
        .collect()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::built_mesh::BuiltMesh;
    use serde_json::json;

    #[test]
    fn gaps_and_normals_follow_the_arc_and_not_its_facets() {
        let ring = |name: &str, inner: f64, outer: f64, turn: u32| {
            json!({"mesh": {"version": 1, "cylinder_sector": {
                "inner_radius_m": inner, "outer_radius_m": outer, "angle_deg": 90, "length_m": 0.01,
                "divisions": [1, turn], "layers": [{"name": name, "divisions": 1}],
                "element": "hexahedron20",
                "faces": {"inner": format!("{name}_in"), "outer": format!("{name}_out")}
            }}})
        };
        let mesh: BuiltMesh = serde_json::from_value(json!({"version": 1, "parts": [
            ring("shaft", 0.01, 0.03, 8), ring("hub", 0.03, 0.05, 6)
        ]}))
        .unwrap();
        let mesh = mesh.solid("0".repeat(64)).unwrap();
        let sides = |name: &str| {
            let found = mesh
                .surfaces
                .iter()
                .find(|known| known.name.to_string() == name);
            found.unwrap().sides.clone()
        };
        let shaft = sides("shaft_out");
        let opposite = Opposite::new(&mesh, &mesh.points, &sides("hub_in"));
        let gaps: Vec<f64> = shaft
            .iter()
            .flat_map(|&side| gaps_of_side(&mesh, &mesh.points, side, &opposite))
            .flatten()
            .collect();
        assert_eq!(gaps.len(), 8 * 8);
        assert!(gaps.iter().all(|gap| gap.abs() < 5e-7), "{gaps:?}");
        for (node, normal) in node_normals(&mesh, &mesh.points, &shaft) {
            let [x, y, _] = mesh.points[node];
            let along = dot(normal, [x / 0.03, y / 0.03, 0.]);
            assert!(along > 0.99999, "{along}");
        }
    }
}
