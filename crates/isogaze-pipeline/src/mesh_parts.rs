use crate::{
    CaseError,
    built_mesh::{BuiltMesh, LineAxis},
    faces::SurfaceMeasure,
    geometry::{Vector, add},
    solid::Elements,
    solid_mesh::{SolidMesh, side_nodes},
};
use serde::{Deserialize, Serialize};

const LARGEST_PART_COUNT: usize = 256;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshPart {
    pub mesh: BuiltMesh,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turns: Vec<Turn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub move_m: Option<[f64; 3]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub about: LineAxis,
    pub angle_deg: f64,
}

impl MeshPart {
    fn place(&self, point: Vector) -> Vector {
        let turned = self.turns.iter().fold(point, |point, turn| {
            let (first, second) = match turn.about {
                LineAxis::X => (1, 2),
                LineAxis::Y => (2, 0),
                LineAxis::Z => (0, 1),
            };
            let exact = |value: f64| {
                if (value - value.round()).abs() < 1e-15 {
                    value.round()
                } else {
                    value
                }
            };
            let (sin, cos) = turn.angle_deg.to_radians().sin_cos();
            let (sin, cos) = (exact(sin), exact(cos));
            let mut moved = point;
            moved[first] = cos * point[first] - sin * point[second];
            moved[second] = sin * point[first] + cos * point[second];
            moved
        });
        add(turned, self.move_m.unwrap_or_default())
    }
}

pub(crate) fn graded(index: usize, count: usize, grading: f64) -> f64 {
    let at = |index: usize| {
        let fraction = index as f64 / count as f64;
        if grading < 0. {
            1. - (1. - fraction).powf(-grading)
        } else {
            fraction.powf(grading)
        }
    };
    if index.is_multiple_of(2) {
        at(index)
    } else {
        0.5 * (at(index - 1) + at(index + 1))
    }
}

pub(crate) fn validate(parts: &[MeshPart]) -> Result<(), String> {
    if parts.len() > LARGEST_PART_COUNT {
        return Err(format!(
            "a built mesh has at most {LARGEST_PART_COUNT} parts"
        ));
    }
    for part in parts {
        if !part.mesh.parts.is_empty() {
            return Err("a part of a built mesh cannot have parts of its own".into());
        }
        let is_placed = part
            .move_m
            .iter()
            .flatten()
            .all(|value| value.is_finite() && value.abs() <= 1e6)
            && part
                .turns
                .iter()
                .all(|turn| turn.angle_deg.is_finite() && turn.angle_deg.abs() <= 360.);
        if !is_placed {
            return Err("the place of a part is outside the supported range".into());
        }
        part.mesh.validate()?;
    }
    Ok(())
}

pub(crate) fn solid(parts: &[MeshPart], sha256: String) -> Result<SolidMesh, CaseError> {
    let mut all: Option<SolidMesh> = None;
    for part in parts {
        let mut mesh = part.mesh.solid(sha256.clone())?;
        for point in &mut mesh.points {
            *point = part.place(*point);
        }
        all = Some(match all {
            None => mesh,
            Some(first) => append(first, mesh)?,
        });
    }
    let mut mesh = all.expect("a mesh of parts has a part");
    for surface in &mut mesh.surfaces {
        if surface.sides.is_empty() {
            surface.measure.centroid = surface
                .measure
                .node_share
                .iter()
                .fold([0.; 3], |sum, (&node, &share)| {
                    add(sum, mesh.points[node].map(|value| value * share))
                });
            continue;
        }
        let faces: Vec<_> = surface
            .sides
            .iter()
            .map(|&(element, side)| side_nodes(&mesh.elements, element, side))
            .collect();
        surface.measure = SurfaceMeasure::of(&mesh.points, &faces);
    }
    Ok(mesh)
}

fn append(mut first: SolidMesh, second: SolidMesh) -> Result<SolidMesh, CaseError> {
    fn extend<const N: usize>(cells: &mut Vec<[usize; N]>, more: Vec<[usize; N]>, by: usize) {
        cells.extend(more.into_iter().map(|cell| cell.map(|node| node + by)));
    }
    let nodes = first.points.len();
    let cells = first.elements.len();
    first.points.extend(second.points);
    match (&mut first.elements, second.elements) {
        (Elements::Hexahedra(all), Elements::Hexahedra(more)) => extend(all, more, nodes),
        (Elements::QuadraticHexahedra(all), Elements::QuadraticHexahedra(more)) => {
            extend(all, more, nodes);
        }
        _ => {
            return Err(CaseError::MeshArgument(
                "all parts of a built mesh need the same element",
            ));
        }
    }
    first
        .volumes
        .extend(second.volumes.into_iter().map(|(name, elements)| {
            (
                name,
                elements
                    .into_iter()
                    .map(|element| element + cells)
                    .collect(),
            )
        }));
    for mut surface in second.surfaces {
        for (element, _) in &mut surface.sides {
            *element += cells;
        }
        let known = first
            .surfaces
            .iter_mut()
            .find(|known| known.name == surface.name && !known.sides.is_empty());
        if let Some(known) = known.filter(|_| !surface.sides.is_empty()) {
            known.sides.append(&mut surface.sides);
            continue;
        }
        let shifted = std::mem::take(&mut surface.measure.node_share);
        let measure = &mut surface.measure;
        measure.nodes = measure.nodes.iter().map(|node| node + nodes).collect();
        measure.node_share = shifted
            .into_iter()
            .map(|(node, share)| (node + nodes, share))
            .collect();
        first.surfaces.push(surface);
    }
    Ok(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::norm;
    use serde_json::json;

    #[test]
    fn parts_keep_their_own_nodes_and_their_place() {
        let block = |name: &str, divisions: u32| {
            json!({"version": 1, "block": {
                "origin_m": [0, 0, 0], "size_m": [2, 1, 1], "divisions": [divisions, 1],
                "layers": [{"name": name, "divisions": 1}], "element": "hexahedron20",
                "faces": {"x_max": format!("{name}_end")}, "grading": [2, 1, 1]
            }})
        };
        let mesh: BuiltMesh = serde_json::from_value(json!({"version": 1, "parts": [
            {"mesh": block("first", 2)},
            {"mesh": block("second", 1), "turns": [{"about": "z", "angle_deg": 90}], "move_m": [0, 0, 5]}
        ]}))
        .unwrap();
        mesh.validate().unwrap();
        let solid = mesh.solid("0".repeat(64)).unwrap();
        assert_eq!(solid.points.len(), 32 + 20);
        assert_eq!(solid.element_volumes().iter().sum::<f64>().round(), 4.);
        let end = &solid.surfaces[1];
        assert_eq!(end.sides, [(2, 3)]);
        for (found, expected) in end.measure.centroid.iter().zip([-0.5, 2., 5.5]) {
            assert!((found - expected).abs() < 1e-12);
        }
        assert!((norm(end.measure.outward_area) - 1.).abs() < 1e-12);
        assert!(solid.points.iter().any(|point| point[0] == 0.5));
    }
}
