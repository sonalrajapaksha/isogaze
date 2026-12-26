use crate::{
    SolveError, Solver, calculix,
    geometry::*,
    mesh::{CellFace, Element, PolyhedronMeasure, VolumeMesh},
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
            Solver::Calculix | Solver::Elmer | Solver::CodeAster => finite_element_quality(mesh)
                .map(Self::Calculix)
                .ok_or_else(|| {
                    SolveError::InvalidMesh("a CalculiX mesh needs ten-node elements".into())
                }),
        }
    }
}

fn finite_volume_quality(mesh: &VolumeMesh) -> CfdMeshQuality {
    let element = mesh.element();
    let mut centres = Vec::with_capacity(mesh.cells().len());
    let mut quality = CfdMeshQuality {
        minimum_volume_m3: f64::INFINITY,
        maximum_non_orthogonality_deg: 0.,
        maximum_skewness: 0.,
        maximum_aspect_ratio: 1.,
        centres_behind_boundary: None,
    };
    for cell in mesh.cells() {
        let points = mesh.corner_points(cell);
        let PolyhedronMeasure { volume, centre } = PolyhedronMeasure::of(element, &points);
        centres.push(centre);
        quality.minimum_volume_m3 = quality.minimum_volume_m3.min(volume);
        quality.maximum_aspect_ratio = quality
            .maximum_aspect_ratio
            .max(cell_aspect_ratio(element, &points, volume));
    }
    for internal in mesh.internal_faces() {
        let face = Face::of(mesh, CellFace(internal.owner, internal.face));
        let area = face.area;
        let owner = centres[internal.owner as usize];
        let between = subtract(centres[internal.neighbour as usize], owner);
        let cosine = dot(between, area) / (norm(between) * norm(area) + SMALL);
        quality.maximum_non_orthogonality_deg = quality
            .maximum_non_orthogonality_deg
            .max(cosine.clamp(-1., 1.).acos().to_degrees());
        quality.maximum_skewness = quality
            .maximum_skewness
            .max(face.skewness(owner, between, 0.2));
    }
    let named = mesh.boundaries().iter().flat_map(|region| &region.faces);
    for &cell_face in named.chain(mesh.unassigned_faces()) {
        let face = Face::of(mesh, cell_face);
        let normal = face.area.map(|value| value / (norm(face.area) + SMALL));
        let owner = centres[cell_face.0 as usize];
        let distance = dot(normal, subtract(face.centre, owner));
        let between = normal.map(|value| value * distance);
        quality.maximum_skewness = quality
            .maximum_skewness
            .max(face.skewness(owner, between, 0.4));
    }
    quality
}

fn cell_aspect_ratio(element: Element, points: &[Vector], volume: f64) -> f64 {
    let mut projected = [0.; 3];
    for face in element.faces() {
        let corners: Vec<_> = face.iter().map(|&local| points[local]).collect();
        let (area, _) = polygon_area_and_centre(&corners);
        for (total, component) in projected.iter_mut().zip(area) {
            *total += component.abs();
        }
    }
    let smallest = projected.iter().copied().fold(f64::INFINITY, f64::min);
    let largest = projected.iter().copied().fold(0., f64::max);
    let compactness = projected.iter().sum::<f64>() / 6. / volume.max(SMALL).powf(2. / 3.);
    (largest / (smallest + SMALL)).max(compactness)
}

struct Face {
    points: Vec<Vector>,
    area: Vector,
    centre: Vector,
}

impl Face {
    fn of(mesh: &VolumeMesh, face: CellFace) -> Self {
        let points = mesh.face_points(face);
        let (area, centre) = polygon_area_and_centre(&points);
        Self {
            points,
            area,
            centre,
        }
    }

    fn skewness(&self, owner: Vector, between: Vector, distance_weight: f64) -> f64 {
        let to_face = subtract(self.centre, owner);
        let along = dot(self.area, to_face) / (dot(self.area, between) + SMALL);
        let offset = subtract(to_face, between.map(|value| value * along));
        let length = norm(offset);
        let direction = offset.map(|value| value / (length + SMALL));
        let extent = self
            .points
            .iter()
            .map(|&point| dot(direction, subtract(point, self.centre)).abs())
            .fold(distance_weight * norm(between) + SMALL, f64::max);
        length / extent
    }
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

#[derive(Debug, Clone, Copy, Serialize)]
pub struct TetrahedronQuality {
    pub cell: usize,
    pub centre_m: [f64; 3],
    pub scaled_jacobian: f64,
    pub aspect_ratio: f64,
    pub distortion: f64,
}

impl crate::MeshResult {
    pub fn worst_tetrahedron(&self) -> Option<TetrahedronQuality> {
        if self.mesh.element() != Element::Tetrahedron10 {
            return None;
        }
        let points = self.mesh.points();
        let mut worst: Option<TetrahedronQuality> = None;
        for (cell, nodes) in self.mesh.cells().enumerate() {
            let indices = <&[u32; 10]>::try_from(nodes).ok()?.map(|id| id as usize);
            let quality = calculix::cell_quality(points, &indices)?;
            if worst.is_none_or(|old| quality.minimum_scaled_jacobian < old.scaled_jacobian) {
                let centre_m = std::array::from_fn(|axis| {
                    indices[..4].iter().map(|&i| points[i][axis] * 0.25).sum()
                });
                worst = Some(TetrahedronQuality {
                    cell,
                    centre_m,
                    scaled_jacobian: quality.minimum_scaled_jacobian,
                    aspect_ratio: quality.maximum_aspect_ratio,
                    distortion: quality.maximum_distortion,
                });
            }
        }
        worst
    }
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
    fn separate_bodies_need_a_volume_region_each() {
        let away = RIGHT.map(|[x, y, z]| [x + 5., y, z]);
        let mesh = |regions: &[&[u32]]| {
            VolumeMesh::try_from(MeshParts {
                element: Element::Tetrahedron10,
                connectivity: (0..20).collect(),
                points: [quadratic(RIGHT), quadratic(away)].concat(),
                boundaries: Vec::new(),
                volumes: regions
                    .iter()
                    .enumerate()
                    .map(|(index, cells)| VolumeRegion {
                        name: format!("body-{index}"),
                        cells: cells.to_vec(),
                    })
                    .collect(),
            })
        };
        let refused = mesh(&[&[0, 1]]).unwrap_err().to_string();
        assert!(
            refused.contains("body-0 has 2 disconnected bodies"),
            "{refused}"
        );
        let named = mesh(&[&[0], &[1]]).unwrap();
        assert!(named.require_one_body().is_err());
        assert!(
            single(Element::Tetrahedron10, quadratic(RIGHT))
                .require_one_body()
                .is_ok()
        );
    }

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
