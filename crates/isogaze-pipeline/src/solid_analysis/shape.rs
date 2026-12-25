use crate::{
    geometry::{Vector, bounds, norm},
    solid_mesh::SolidMesh,
};
use std::f64::consts::PI;

const SAME_PLACE: f64 = 1e-3;
const SAME_VOLUME: f64 = 1e-2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shape {
    pub(super) class: &'static str,
    pub(super) sizes: Vector,
    pub(super) along_axes: Vector,
}

impl Shape {
    pub(super) fn of(mesh: &SolidMesh) -> Option<Self> {
        let surface: Vec<Vector> = mesh
            .boundary_nodes()
            .into_iter()
            .map(|node| mesh.points[node])
            .collect();
        Self::of_surface(&surface, mesh.element_volumes().iter().sum())
    }

    pub(super) fn of_surface(surface: &[Vector], volume: f64) -> Option<Self> {
        let (low, high) = bounds(surface)?;
        let size = std::array::from_fn(|axis| high[axis] - low[axis]);
        block(size, volume)
            .or_else(|| cylinder(surface, low, high, volume))
            .or_else(|| sphere_eighth(surface, volume))
    }

    pub(super) fn around(points: &[Vector]) -> Option<Self> {
        let (low, high) = bounds(points)?;
        let size = std::array::from_fn(|axis| high[axis] - low[axis]);
        Some(Self::new("assembly", size, size))
    }

    fn new(class: &'static str, mut sizes: Vector, along_axes: Vector) -> Self {
        sizes.sort_by(|a, b| b.total_cmp(a));
        Self {
            class,
            sizes,
            along_axes,
        }
    }

    pub(super) fn direction(&self, vector: Vector) -> &'static str {
        let length = norm(vector);
        let axis = (0..3).find(|&axis| vector[axis].abs() >= length * (1. - SAME_PLACE));
        let same = |a: f64, b: f64| (a - b).abs() <= SAME_PLACE * b;
        let [longest, _, shortest] = {
            let mut sizes = self.along_axes;
            sizes.sort_by(|a, b| b.total_cmp(a));
            sizes
        };
        match axis.map(|axis| self.along_axes[axis]) {
            Some(size) if same(size, longest) => "the longest side",
            Some(size) if same(size, shortest) => "the shortest side",
            Some(_) => "the middle side",
            None => "no side",
        }
    }
}

fn block(size: Vector, volume: f64) -> Option<Shape> {
    let full: f64 = size.iter().product();
    ((volume / full - 1.).abs() < 1e-6).then(|| Shape::new("block", size, size))
}

fn cylinder(surface: &[Vector], low: Vector, high: Vector, volume: f64) -> Option<Shape> {
    let length = high[2] - low[2];
    let radius = |point: &Vector| point[0].hypot(point[1]);
    let outer = surface.iter().map(radius).fold(0., f64::max);
    let close = |a: f64, b: f64| (a - b).abs() <= SAME_PLACE * outer;
    let sides: Vec<_> = surface
        .iter()
        .filter(|point| {
            let ends = [low[2], high[2]];
            !ends
                .iter()
                .any(|end| (point[2] - end).abs() <= SAME_PLACE * length)
        })
        .collect();
    let smallest = sides
        .iter()
        .map(|point| radius(point))
        .fold(f64::INFINITY, f64::min);
    let inner = if close(smallest, outer) { 0. } else { smallest };
    let angle = |point: &Vector| {
        let angle = point[1].atan2(point[0]);
        if angle < -SAME_PLACE {
            angle + 2. * PI
        } else {
            angle
        }
    };
    let angles = surface
        .iter()
        .filter(|point| !close(radius(point), 0.))
        .map(angle);
    let (first, last) = angles.fold(
        (f64::INFINITY, f64::NEG_INFINITY),
        |(first, last), angle| (first.min(angle), last.max(angle)),
    );
    let on_a_surface = |point: &Vector, turn: f64| {
        let radius = radius(point);
        close(radius, outer)
            || close(radius, inner)
            || (turn < 2. * PI
                && [first, last]
                    .iter()
                    .any(|side| (radius * (angle(point) - side)).abs() <= SAME_PLACE * outer))
    };
    let turn = [2. * PI, last - first].into_iter().find(|turn| {
        let full = 0.5 * turn * (outer.powi(2) - inner.powi(2)) * length;
        (volume / full - 1.).abs() < SAME_VOLUME
            && sides.iter().all(|point| on_a_surface(point, *turn))
    })?;
    let is_solid = close(inner, 0.);
    let class = match (turn == 2. * PI, is_solid) {
        (true, true) => "solid cylinder",
        (true, false) => "hollow cylinder",
        (false, true) => "sector of a solid cylinder",
        (false, false) => "sector of a hollow cylinder",
    };
    let wall = if is_solid { 2. * outer } else { outer - inner };
    Some(Shape::new(
        class,
        [length, 2. * outer, wall],
        [2. * outer, 2. * outer, length],
    ))
}

fn sphere_eighth(surface: &[Vector], volume: f64) -> Option<Shape> {
    let outer = surface.iter().map(|&point| norm(point)).fold(0., f64::max);
    let inner = surface
        .iter()
        .map(|&point| norm(point))
        .fold(f64::INFINITY, f64::min);
    let close = |a: f64, b: f64| (a - b).abs() <= SAME_PLACE * outer;
    let full = PI / 6. * (outer.powi(3) - inner.powi(3));
    let on_a_surface = surface.iter().all(|&point| {
        close(norm(point), outer)
            || close(norm(point), inner)
            || point.iter().any(|&value| close(value, 0.))
    });
    (on_a_surface && (volume / full - 1.).abs() < SAME_VOLUME).then(|| {
        Shape::new(
            "eighth of a hollow sphere",
            [2. * outer, 2. * outer, outer - inner],
            [outer; 3],
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BuiltMesh;
    use serde_json::{Value, json};

    fn mesh(name: &str, mut document: Value) -> SolidMesh {
        document["element"] = json!("hexahedron20");
        document["layers"] = json!([{"name": "body", "divisions": 4}]);
        document["faces"] = json!({});
        let mesh: BuiltMesh =
            serde_json::from_value(json!({"version": 1, name: document})).unwrap();
        mesh.solid("0".repeat(64)).unwrap()
    }

    fn sector(angle: f64) -> SolidMesh {
        mesh(
            "cylinder_sector",
            json!({"inner_radius_m": 0.02, "outer_radius_m": 0.05, "angle_deg": angle,
                "length_m": 0.3, "divisions": [4, 12]}),
        )
    }

    #[test]
    fn simple_parts_are_recognised_with_their_sizes() {
        let block = mesh(
            "block",
            json!({"origin_m": [1, 0, 0], "size_m": [0.5, 0.02, 0.1], "divisions": [4, 2]}),
        );
        let cylinder = mesh(
            "solid_cylinder",
            json!({"radius_m": 0.05, "length_m": 0.3, "core_divisions": 2, "rim_divisions": 2}),
        );
        let sphere = mesh(
            "hollow_sphere",
            json!({"inner_radius_m": 0.02, "outer_radius_m": 0.05, "angular_divisions": 4}),
        );
        for (mesh, class, sizes) in [
            (block, "block", [0.5, 0.1, 0.02]),
            (cylinder, "solid cylinder", [0.3, 0.1, 0.1]),
            (sector(90.), "sector of a hollow cylinder", [0.3, 0.1, 0.03]),
            (sphere, "eighth of a hollow sphere", [0.1, 0.1, 0.03]),
        ] {
            let shape = Shape::of(&mesh).unwrap_or_else(|| panic!("{class}"));
            assert_eq!(shape.class, class);
            for (found, expected) in shape.sizes.iter().zip(sizes) {
                assert!((found - expected).abs() < 1e-3 * expected, "{class}");
            }
        }
    }

    #[test]
    fn a_part_with_a_dent_or_away_from_the_axis_has_no_class() {
        let mut dented = sector(90.);
        let node = dented
            .points
            .iter()
            .position(|point| {
                (norm([point[0], point[1], 0.]) - 0.05).abs() < 1e-9
                    && point[0].min(point[1]) > 0.01
                    && point[2] > 0.1
                    && point[2] < 0.2
            })
            .unwrap();
        dented.points[node] = dented.points[node].map(|value| 0.99 * value);
        assert_eq!(Shape::of(&dented), None);

        let mut moved = sector(90.);
        for point in &mut moved.points {
            point[0] += 0.01;
        }
        assert_eq!(Shape::of(&moved), None);
    }

    #[test]
    fn a_direction_is_named_by_the_side_it_follows() {
        let shape = Shape::new("block", [0.5, 0.02, 0.1], [0.5, 0.02, 0.1]);
        for (vector, side) in [
            ([-3., 0., 0.], "the longest side"),
            ([0., 1., 0.], "the shortest side"),
            ([0., 0., 1.], "the middle side"),
            ([1., 0., 1.], "no side"),
        ] {
            assert_eq!(shape.direction(vector), side);
        }
    }
}
