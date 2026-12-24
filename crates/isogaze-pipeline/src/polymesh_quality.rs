use crate::{geometry::*, polymesh::PolyMesh};
use isogaze_verify::{CentresBehindBoundary, CfdMeshQuality};

const SMALL: f64 = 1e-150;
const INTERNAL_FACE_REACH: f64 = 0.2;
const BOUNDARY_FACE_REACH: f64 = 0.4;

struct Face {
    area: Vector,
    centre: Vector,
    owner: usize,
    neighbour: Option<usize>,
}

#[derive(Clone, Default)]
struct Cell {
    centre: Vector,
    volume: f64,
    projected: Vector,
}

impl PolyMesh {
    fn measured_faces(&self) -> Vec<Face> {
        (0..self.face_count())
            .map(|face| {
                let (area, centre) = polygon_area_and_centre(&self.face_points(face));
                let (owner, neighbour) = self.face_cells(face);
                Face {
                    area,
                    centre,
                    owner,
                    neighbour,
                }
            })
            .collect()
    }

    pub(crate) fn centres_behind_boundary(&self) -> CentresBehindBoundary {
        let faces = self.measured_faces();
        centres_behind_boundary(&faces, &measure_cells(&faces))
    }

    pub(crate) fn cell_geometry(&self) -> impl Iterator<Item = (Vector, f64)> {
        measure_cells(&self.measured_faces())
            .into_iter()
            .map(|cell| (cell.centre, cell.volume))
    }

    pub(crate) fn cell_centres(&self) -> Vec<Vector> {
        self.cell_geometry().map(|(centre, _)| centre).collect()
    }

    pub(crate) fn quality(&self) -> CfdMeshQuality {
        let faces = self.measured_faces();
        let cells = measure_cells(&faces);
        let mut quality = CfdMeshQuality {
            minimum_volume_m3: f64::INFINITY,
            maximum_non_orthogonality_deg: 0.,
            maximum_skewness: 0.,
            maximum_aspect_ratio: 1.,
            centres_behind_boundary: Some(centres_behind_boundary(&faces, &cells)),
        };
        for cell in &cells {
            quality.minimum_volume_m3 = quality.minimum_volume_m3.min(cell.volume);
            quality.maximum_aspect_ratio = quality.maximum_aspect_ratio.max(aspect_ratio(cell));
        }
        for (index, face) in faces.iter().enumerate() {
            let owner = cells[face.owner].centre;
            let (between, reach) = match face.neighbour {
                Some(neighbour) => {
                    let between = subtract(cells[neighbour].centre, owner);
                    let cosine =
                        dot(between, face.area) / (norm(between) * norm(face.area) + SMALL);
                    quality.maximum_non_orthogonality_deg = quality
                        .maximum_non_orthogonality_deg
                        .max(cosine.clamp(-1., 1.).acos().to_degrees());
                    (between, INTERNAL_FACE_REACH)
                }
                None => {
                    let normal = scale(face.area, 1. / (norm(face.area) + SMALL));
                    let distance = dot(normal, subtract(face.centre, owner));
                    (scale(normal, distance), BOUNDARY_FACE_REACH)
                }
            };
            quality.maximum_skewness = quality.maximum_skewness.max(skewness(
                face,
                &self.face_points(index),
                owner,
                between,
                reach,
            ));
        }
        quality
    }
}

fn centres_behind_boundary(faces: &[Face], cells: &[Cell]) -> CentresBehindBoundary {
    let mut found = CentresBehindBoundary::default();
    for face in faces.iter().filter(|face| face.neighbour.is_none()) {
        let cell = &cells[face.owner];
        let normal = scale(face.area, 1. / (norm(face.area) + SMALL));
        let distance = dot(normal, subtract(face.centre, cell.centre));
        if distance <= 0. {
            found.faces += 1;
            found.deepest_in_cell_sizes = found
                .deepest_in_cell_sizes
                .max(-distance / cell.volume.max(SMALL).cbrt());
        }
    }
    found
}

fn measure_cells(faces: &[Face]) -> Vec<Cell> {
    let sides = || {
        faces.iter().flat_map(|face| {
            std::iter::once((face.owner, 1., face))
                .chain(face.neighbour.map(|neighbour| (neighbour, -1., face)))
        })
    };
    let count = sides().map(|(cell, _, _)| cell + 1).max().unwrap_or(0);
    let mut estimates = vec![([0.; 3], 0_u32); count];
    for (cell, _, face) in sides() {
        estimates[cell].0 = add(estimates[cell].0, face.centre);
        estimates[cell].1 += 1;
    }
    let mut cells = vec![Cell::default(); count];
    for (index, outward, face) in sides() {
        let (sum, faces) = estimates[index];
        let estimate = scale(sum, 1. / f64::from(faces));
        let volume = outward * dot(face.area, subtract(face.centre, estimate)) / 3.;
        let centre = add(scale(face.centre, 0.75), scale(estimate, 0.25));
        let cell = &mut cells[index];
        cell.volume += volume;
        cell.centre = add(cell.centre, scale(centre, volume));
        cell.projected = add(cell.projected, face.area.map(f64::abs));
    }
    for (cell, (sum, faces)) in cells.iter_mut().zip(estimates) {
        cell.centre = if cell.volume.abs() > SMALL {
            scale(cell.centre, 1. / cell.volume)
        } else {
            scale(sum, 1. / f64::from(faces))
        };
    }
    cells
}

fn aspect_ratio(cell: &Cell) -> f64 {
    let smallest = cell.projected.into_iter().fold(f64::INFINITY, f64::min);
    let largest = cell.projected.into_iter().fold(0., f64::max);
    let compactness =
        cell.projected.iter().sum::<f64>() / 6. / cell.volume.max(SMALL).powf(2. / 3.);
    (largest / (smallest + SMALL)).max(compactness)
}

fn skewness(face: &Face, points: &[Vector], owner: Vector, between: Vector, reach: f64) -> f64 {
    let to_face = subtract(face.centre, owner);
    let along = dot(face.area, to_face) / (dot(face.area, between) + SMALL);
    let offset = subtract(to_face, scale(between, along));
    let length = norm(offset);
    let direction = scale(offset, 1. / (length + SMALL));
    let extent = points
        .iter()
        .map(|&point| dot(direction, subtract(point, face.centre)).abs())
        .fold(reach * norm(between) + SMALL, f64::max);
    length / extent
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MeshParts, MeshQuality, Solver, VolumeMesh,
        flow_accuracy::tests::{export, swept_pipe},
        mesh_budget::MeshBudget,
        test_meshes,
    };
    use std::path::Path;

    #[test]
    fn exported_tetrahedra_have_the_quality_measured_before_export() {
        let source = test_meshes::pipe(0.005, 0.03, 3, 6);
        let mesh = VolumeMesh::try_from(MeshParts {
            element: crate::Element::Tetrahedron4,
            points: source.points.clone(),
            connectivity: source
                .cells
                .iter()
                .flatten()
                .map(|&node| node as u32)
                .collect(),
            boundaries: Vec::new(),
            volumes: vec![crate::VolumeRegion {
                name: "fluid".into(),
                cells: (0..source.cells.len() as u32).collect(),
            }],
        })
        .unwrap();
        let root = tempfile::tempdir().unwrap();
        let exported = test_meshes::write_poly_mesh(
            &source,
            root.path(),
            ["inlet", "outlet", "wall"],
            "fluid",
            test_meshes::end_or_side(0.03),
        );
        assert_same_quality(&mesh, &exported);
    }

    #[test]
    fn exported_prisms_have_the_quality_measured_before_export() {
        let mesh = swept_pipe(3, 6);
        let root = tempfile::tempdir().unwrap();
        assert_same_quality(&mesh, &export(&mesh, root.path()));
    }

    fn assert_same_quality(mesh: &VolumeMesh, exported: &Path) {
        let measured = PolyMesh::read(exported, &mut MeshBudget::new(&Default::default()))
            .unwrap()
            .quality();
        let MeshQuality::OpenFoam(expected) = MeshQuality::of(Solver::OpenFoam, mesh).unwrap()
        else {
            panic!()
        };
        for (measured, expected) in [
            (measured.minimum_volume_m3, expected.minimum_volume_m3),
            (
                measured.maximum_non_orthogonality_deg,
                expected.maximum_non_orthogonality_deg,
            ),
            (measured.maximum_skewness, expected.maximum_skewness),
            (measured.maximum_aspect_ratio, expected.maximum_aspect_ratio),
        ] {
            assert!(
                (measured / expected - 1.).abs() < 1e-9,
                "{measured} {expected}"
            );
        }
    }

    #[test]
    fn a_stretched_box_has_its_analytic_quality() {
        let root = tempfile::tempdir().unwrap();
        let write = |file: &str, class: &str, body: &str| {
            std::fs::write(
                root.path().join(file),
                format!("FoamFile {{ format ascii; class {class}; }}\n{body}\n"),
            )
            .unwrap();
        };
        write(
            "points",
            "vectorField",
            "8((0 0 0)(4 0 0)(4 1 0)(0 1 0)(0 0 1)(4 0 1)(4 1 1)(0 1 1))",
        );
        write(
            "faces",
            "faceList",
            "6(4(0 3 2 1)4(4 5 6 7)4(0 1 5 4)4(1 2 6 5)4(2 3 7 6)4(3 0 4 7))",
        );
        write("owner", "labelList", "6(0 0 0 0 0 0)");
        write("neighbour", "labelList", "0()");
        write(
            "boundary",
            "polyBoundaryMesh",
            "1(wall { type wall; nFaces 6; startFace 0; })",
        );
        write(
            "cellZones",
            "regIOobject",
            "1(fluid { type cellZone; cellLabels List<label> 1(0); })",
        );
        let quality = PolyMesh::read(root.path(), &mut MeshBudget::new(&Default::default()))
            .unwrap()
            .quality();
        assert!((quality.minimum_volume_m3 - 4.).abs() < 1e-12);
        assert!((quality.maximum_aspect_ratio - 4.).abs() < 1e-12);
        assert!(quality.maximum_skewness < 1e-12);
        assert_eq!(quality.maximum_non_orthogonality_deg, 0.);
    }
}
