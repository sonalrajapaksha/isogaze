use crate::{
    SolveError, Solver, calculix,
    geometry::*,
    mesh::{CellFace, FACES, VolumeMesh, area_vector, tetrahedron_volume},
    solid::Elements,
};
use isogaze_verify::{CfdMeshQuality, FeaMeshQuality};
use serde::{Deserialize, Serialize};

const SMALL: f64 = 1e-150;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "solver", rename_all = "snake_case")]
pub enum MeshQuality {
    OpenFoam(CfdMeshQuality),
    Calculix(FeaMeshQuality),
}

impl MeshQuality {
    pub fn of(solver: Solver, mesh: &VolumeMesh) -> Result<Self, SolveError> {
        match solver {
            Solver::OpenFoam => Ok(Self::OpenFoam(finite_volume_quality(mesh))),
            Solver::Calculix => finite_element_quality(mesh)
                .map(Self::Calculix)
                .ok_or_else(|| {
                    SolveError::InvalidMesh("a CalculiX mesh needs ten-node elements".into())
                }),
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

fn finite_element_quality(mesh: &VolumeMesh) -> Option<FeaMeshQuality> {
    calculix::mesh_quality(mesh.points(), &quadratic_elements(mesh))
}

fn quadratic_elements(mesh: &VolumeMesh) -> Elements {
    Elements::QuadraticTetrahedra(
        mesh.cells()
            .filter_map(|cell| cell.try_into().ok())
            .map(|cell: [u32; 10]| cell.map(|node| node as usize))
            .collect(),
    )
}

fn mean<const N: usize>(points: [Vector; N]) -> Vector {
    centroid(points.into_iter()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{EDGES, Element, MeshParts, VolumeRegion};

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
        let mesh = single(Element::Tetrahedron10, quadratic(regular));
        let quality = finite_element_quality(&mesh).unwrap();
        assert!((quality.minimum_scaled_jacobian - 1.).abs() < 1e-12);
        assert!((quality.maximum_aspect_ratio - 1.).abs() < 1e-12);
        assert!(quality.maximum_distortion < 1e-12);
    }

    #[test]
    fn a_right_tetrahedron_matches_its_analytic_metrics() {
        let mesh = single(Element::Tetrahedron10, quadratic(RIGHT));
        let quality = finite_element_quality(&mesh).unwrap();
        assert!((quality.minimum_scaled_jacobian - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-12);
        assert!((quality.maximum_aspect_ratio - std::f64::consts::SQRT_2).abs() < 1e-12);
        assert!((quality.maximum_distortion - 0.25).abs() < 1e-12);
        let quality = finite_volume_quality(&single(Element::Tetrahedron4, RIGHT.to_vec()));
        assert!((quality.minimum_volume_m3 - 1. / 6.).abs() < 1e-15);
        assert_eq!(quality.maximum_non_orthogonality_deg, 0.);
    }

    #[test]
    fn a_displaced_midside_node_folds_the_element() {
        let mut points = quadratic(RIGHT);
        points[4] = [0.9, 0.3, 0.3];
        let quality = finite_element_quality(&single(Element::Tetrahedron10, points)).unwrap();
        assert!(quality.minimum_scaled_jacobian < 0.);
    }
}
