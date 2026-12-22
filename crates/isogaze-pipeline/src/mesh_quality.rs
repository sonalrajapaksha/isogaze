use crate::{
    Solver,
    mesh::{
        CellFace, EDGES, FACES, VolumeMesh, area_vector, cross, dot, norm, subtract,
        tetrahedron_volume,
    },
};
use isogaze_verify::{CfdMeshQuality, FeaMeshQuality};
use serde::{Deserialize, Serialize};

const SMALL: f64 = 1e-150;
const EQUILATERAL_ANGLE_DEG: f64 = 60.;
const CORNER_NEIGHBOURS: [[usize; 3]; 4] = [[1, 2, 3], [0, 3, 2], [0, 1, 3], [0, 2, 1]];

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "solver", rename_all = "snake_case")]
pub enum MeshQuality {
    OpenFoam(CfdMeshQuality),
    Calculix(FeaMeshQuality),
}

impl MeshQuality {
    pub fn of(solver: Solver, mesh: &VolumeMesh) -> Self {
        match solver {
            Solver::OpenFoam => Self::OpenFoam(finite_volume_quality(mesh)),
            Solver::Calculix => Self::Calculix(finite_element_quality(mesh)),
        }
    }
}

fn finite_volume_quality(mesh: &VolumeMesh) -> CfdMeshQuality {
    let centres: Vec<_> = mesh
        .cells()
        .map(|cell| mean(mesh.corner_points(cell)))
        .collect();
    let mut quality = CfdMeshQuality {
        minimum_volume_m3: f64::INFINITY,
        maximum_non_orthogonality_deg: 0.,
        maximum_skewness: 0.,
        maximum_aspect_ratio: 1.,
    };
    for cell in mesh.cells() {
        let points = mesh.corner_points(cell);
        let volume = tetrahedron_volume(points);
        quality.minimum_volume_m3 = quality.minimum_volume_m3.min(volume);
        quality.maximum_aspect_ratio = quality
            .maximum_aspect_ratio
            .max(cell_aspect_ratio(points, volume));
    }
    for internal in mesh.internal_faces() {
        let points = mesh.face_points(CellFace(internal.owner, internal.face));
        let area = area_vector(points);
        let owner = centres[internal.owner as usize];
        let between = subtract(centres[internal.neighbour as usize], owner);
        let cosine = dot(between, area) / (norm(between) * norm(area) + SMALL);
        quality.maximum_non_orthogonality_deg = quality
            .maximum_non_orthogonality_deg
            .max(cosine.clamp(-1., 1.).acos().to_degrees());
        quality.maximum_skewness = quality
            .maximum_skewness
            .max(face_skewness(points, owner, between, 0.2));
    }
    let named = mesh.boundaries().iter().flat_map(|region| &region.faces);
    for &face in named.chain(mesh.unassigned_faces()) {
        let points = mesh.face_points(face);
        let area = area_vector(points);
        let normal = area.map(|value| value / (norm(area) + SMALL));
        let owner = centres[face.0 as usize];
        let distance = dot(normal, subtract(mean(points), owner));
        let between = normal.map(|value| value * distance);
        quality.maximum_skewness = quality
            .maximum_skewness
            .max(face_skewness(points, owner, between, 0.4));
    }
    quality
}

fn cell_aspect_ratio(points: [[f64; 3]; 4], volume: f64) -> f64 {
    let mut projected = [0.; 3];
    for face in FACES {
        let area = area_vector(face.map(|local| points[local]));
        for (total, component) in projected.iter_mut().zip(area) {
            *total += component.abs();
        }
    }
    let smallest = projected.iter().copied().fold(f64::INFINITY, f64::min);
    let largest = projected.iter().copied().fold(0., f64::max);
    let compactness = projected.iter().sum::<f64>() / 6. / volume.max(SMALL).powf(2. / 3.);
    (largest / (smallest + SMALL)).max(compactness)
}

fn face_skewness(
    points: [[f64; 3]; 3],
    owner: [f64; 3],
    between: [f64; 3],
    distance_weight: f64,
) -> f64 {
    let centre = mean(points);
    let area = area_vector(points);
    let to_face = subtract(centre, owner);
    let along = dot(area, to_face) / (dot(area, between) + SMALL);
    let offset = subtract(to_face, between.map(|value| value * along));
    let length = norm(offset);
    let direction = offset.map(|value| value / (length + SMALL));
    let extent = points
        .iter()
        .map(|&point| dot(direction, subtract(point, centre)).abs())
        .fold(distance_weight * norm(between) + SMALL, f64::max);
    length / extent
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ElementQuality {
    pub scaled_jacobian: f64,
    pub aspect_ratio: f64,
    pub distortion: f64,
}

fn finite_element_quality(mesh: &VolumeMesh) -> FeaMeshQuality {
    element_qualities(mesh).fold(
        FeaMeshQuality {
            minimum_scaled_jacobian: 1.,
            maximum_aspect_ratio: 1.,
            maximum_distortion: 0.,
        },
        |worst, element| FeaMeshQuality {
            minimum_scaled_jacobian: worst.minimum_scaled_jacobian.min(element.scaled_jacobian),
            maximum_aspect_ratio: worst.maximum_aspect_ratio.max(element.aspect_ratio),
            maximum_distortion: worst.maximum_distortion.max(element.distortion),
        },
    )
}

pub(crate) fn element_qualities(mesh: &VolumeMesh) -> impl Iterator<Item = ElementQuality> {
    mesh.cells().map(|cell| {
        let nodes: Vec<_> = cell
            .iter()
            .map(|&node| mesh.points()[node as usize])
            .collect();
        element_quality(&nodes)
    })
}

fn element_quality(nodes: &[[f64; 3]]) -> ElementQuality {
    let lengths = EDGES.map(|[a, b]| norm(subtract(nodes[b], nodes[a])));
    let shortest = lengths.iter().copied().fold(f64::INFINITY, f64::min);
    let longest = lengths.iter().copied().fold(0., f64::max);
    let mut scaled_jacobian = 1_f64;
    let mut distortion = 0_f64;
    for (corner, neighbours) in CORNER_NEIGHBOURS.into_iter().enumerate() {
        let [a, b, c] = neighbours.map(|neighbour| {
            let edge = subtract(nodes[neighbour], nodes[corner]);
            let length = norm(edge);
            edge.map(|value| value / length)
        });
        scaled_jacobian = scaled_jacobian.min(std::f64::consts::SQRT_2 * dot(cross(a, b), c));
        for (first, second) in [(a, b), (b, c), (c, a)] {
            let angle = dot(first, second).clamp(-1., 1.).acos().to_degrees();
            distortion = distortion.max(equiangle_skew(angle));
        }
    }
    ElementQuality {
        scaled_jacobian: scaled_jacobian * curvature_ratio(nodes),
        aspect_ratio: longest / shortest,
        distortion,
    }
}

fn equiangle_skew(angle: f64) -> f64 {
    if angle > EQUILATERAL_ANGLE_DEG {
        (angle - EQUILATERAL_ANGLE_DEG) / (180. - EQUILATERAL_ANGLE_DEG)
    } else {
        (EQUILATERAL_ANGLE_DEG - angle) / EQUILATERAL_ANGLE_DEG
    }
}

fn curvature_ratio(nodes: &[[f64; 3]]) -> f64 {
    if nodes.len() == 4 {
        return 1.;
    }
    let determinant = |along: [[f64; 3]; 4]| {
        let [a, b, c] = [1, 2, 3].map(|corner| subtract(along[corner], along[0]));
        dot(cross(a, b), c)
    };
    let straight = determinant([nodes[0], nodes[1], nodes[2], nodes[3]]);
    let corners = [[0, 0], [1, 1], [2, 2], [3, 3]];
    corners
        .into_iter()
        .chain(EDGES)
        .map(|[a, b]| {
            let mut location = [0.; 4];
            location[a] += 0.5;
            location[b] += 0.5;
            determinant(shape_gradients(nodes, location)) / straight
        })
        .fold(1., f64::min)
}

fn shape_gradients(nodes: &[[f64; 3]], location: [f64; 4]) -> [[f64; 3]; 4] {
    let mut gradients = [[0.; 3]; 4];
    let mut add = |corner: usize, node: usize, weight: f64| {
        for (total, value) in gradients[corner].iter_mut().zip(nodes[node]) {
            *total += weight * value;
        }
    };
    for (corner, coordinate) in location.into_iter().enumerate() {
        let weight = 4. * coordinate - 1.;
        add(corner, corner, weight);
    }
    for (index, [a, b]) in EDGES.into_iter().enumerate() {
        add(a, 4 + index, 4. * location[b]);
        add(b, 4 + index, 4. * location[a]);
    }
    gradients
}

fn mean<const N: usize>(points: [[f64; 3]; N]) -> [f64; 3] {
    std::array::from_fn(|axis| points.iter().map(|point| point[axis]).sum::<f64>() / N as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{Element, MeshParts, VolumeRegion};

    fn single(element: Element, points: Vec<[f64; 3]>) -> VolumeMesh {
        VolumeMesh::try_from(MeshParts {
            element,
            connectivity: (0..points.len() as u32).collect(),
            points,
            boundaries: Vec::new(),
            volumes: vec![VolumeRegion {
                name: "body".into(),
                cells: vec![0],
            }],
        })
        .unwrap()
    }

    fn quadratic(corners: [[f64; 3]; 4]) -> Vec<[f64; 3]> {
        let middles = EDGES
            .map(|[a, b]| std::array::from_fn(|axis| (corners[a][axis] + corners[b][axis]) / 2.));
        corners.into_iter().chain(middles).collect()
    }

    const RIGHT: [[f64; 3]; 4] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

    #[test]
    fn a_regular_tetrahedron_is_ideal() {
        let regular = [[1., 1., 1.], [-1., 1., -1.], [1., -1., -1.], [-1., -1., 1.]];
        for mesh in [
            single(Element::Tetrahedron4, regular.to_vec()),
            single(Element::Tetrahedron10, quadratic(regular)),
        ] {
            let quality = finite_element_quality(&mesh);
            assert!((quality.minimum_scaled_jacobian - 1.).abs() < 1e-12);
            assert!((quality.maximum_aspect_ratio - 1.).abs() < 1e-12);
            assert!(quality.maximum_distortion < 1e-12);
        }
    }

    #[test]
    fn a_right_tetrahedron_matches_its_analytic_metrics() {
        for mesh in [
            single(Element::Tetrahedron4, RIGHT.to_vec()),
            single(Element::Tetrahedron10, quadratic(RIGHT)),
        ] {
            let quality = finite_element_quality(&mesh);
            assert!(
                (quality.minimum_scaled_jacobian - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12
            );
            assert!((quality.maximum_aspect_ratio - std::f64::consts::SQRT_2).abs() < 1e-12);
            assert!((quality.maximum_distortion - 0.25).abs() < 1e-12);
        }
        let quality = finite_volume_quality(&single(Element::Tetrahedron4, RIGHT.to_vec()));
        assert!((quality.minimum_volume_m3 - 1. / 6.).abs() < 1e-15);
        assert_eq!(quality.maximum_non_orthogonality_deg, 0.);
    }

    #[test]
    fn a_displaced_midside_node_folds_the_element() {
        let mut points = quadratic(RIGHT);
        points[4] = [0.9, 0.3, 0.3];
        let quality = finite_element_quality(&single(Element::Tetrahedron10, points));
        assert!(quality.minimum_scaled_jacobian < 0.);
    }
}
