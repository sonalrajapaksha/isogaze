use crate::{
    flow::{FlowMesh, FlowSetup, InletVelocity, PatchRole},
    geometry::*,
    polymesh::PolyMesh,
};
use isogaze_verify::{FlowAccuracyInputs, FlowElement, FlowPattern};
use std::f64::consts::PI;

const ALIGNED: f64 = 0.999;
const WALL_FACETING: f64 = 0.1;
const SECTION_FACETING: f64 = 0.02;
const ROUNDNESS: f64 = 0.98;

struct Section {
    area: f64,
    outward: Vector,
    centre: Vector,
    faces: usize,
    hydraulic_diameter: f64,
    is_round: bool,
}

pub(crate) struct StraightDuct {
    pub(crate) start: Vector,
    pub(crate) axis: Vector,
    pub(crate) length: f64,
    pub(crate) hydraulic_diameter: f64,
}

struct Side {
    direction: Vector,
    corners: usize,
}

#[derive(Default)]
struct CellShape {
    triangles: usize,
    quadrilaterals: usize,
    others: usize,
    swept: bool,
}

pub(crate) fn straight_duct(setup: &FlowSetup) -> Option<StraightDuct> {
    let mesh = match &setup.mesh {
        &FlowMesh::Wedge {
            radius_m, length_m, ..
        } => {
            return Some(StraightDuct {
                start: [0.; 3],
                axis: [1., 0., 0.],
                length: length_m,
                hydraulic_diameter: 2. * radius_m,
            });
        }
        FlowMesh::External(mesh) => mesh,
    };
    let inlet = Section::of(mesh, &setup.inlet().name)?;
    let outlet = Section::of(mesh, &setup.outlet().name)?;
    let axis = scale(inlet.outward, -1.);
    is_straight(setup, mesh, axis, &inlet, &outlet).then(|| StraightDuct {
        start: inlet.centre,
        axis,
        length: norm(subtract(outlet.centre, inlet.centre)),
        hydraulic_diameter: inlet.hydraulic_diameter,
    })
}

pub(crate) fn inputs(setup: &FlowSetup, volume_flow_m3_s: f64) -> Option<FlowAccuracyInputs> {
    let FlowMesh::External(mesh) = &setup.mesh else {
        return None;
    };
    let inlet = Section::of(mesh, &setup.inlet().name)?;
    let outlet = Section::of(mesh, &setup.outlet().name)?;
    let axis = scale(inlet.outward, -1.);
    let element = if setup.on_median_dual {
        FlowElement::MedianDual
    } else {
        element(mesh, axis)
    };
    let straight = is_straight(setup, mesh, axis, &inlet, &outlet);
    let pattern = match &setup.inlet().role {
        _ if !straight => FlowPattern::VaryingSection,
        PatchRole::Inlet {
            velocity: InletVelocity::PerFace(_),
            ..
        } if inlet.is_round => FlowPattern::DevelopedStraightPipe,
        PatchRole::Inlet {
            velocity: InletVelocity::PerFace(_),
            ..
        } => FlowPattern::DevelopedOtherSection,
        _ => FlowPattern::UniformInlet,
    };
    let diameter = inlet.hydraulic_diameter;
    let cells_across_section = match element {
        FlowElement::SweptPrisms => {
            diameter * (inlet.faces.min(outlet.faces) as f64 / inlet.area).sqrt()
        }
        FlowElement::Tetrahedra | FlowElement::MedianDual | FlowElement::Other => {
            diameter / mean_cell_size(mesh)
        }
    };
    Some(FlowAccuracyInputs {
        pattern,
        element,
        reynolds_number: volume_flow_m3_s / inlet.area * diameter / setup.kinematic_viscosity_m2_s,
        cells_across_section,
    })
}

impl Section {
    fn of(mesh: &PolyMesh, name: &str) -> Option<Self> {
        let patch = mesh
            .patches
            .iter()
            .find(|patch| patch.name.as_str() == name)?;
        let faces = patch.faces.len();
        let mut total = [0.; 3];
        let mut weighted = [0.; 3];
        let mut surface = 0.;
        for face in patch.faces.clone() {
            let (area, centre) = polygon_area_and_centre(&mesh.face_points(face));
            total = add(total, area);
            weighted = add(weighted, scale(centre, norm(area)));
            surface += norm(area);
        }
        let area = norm(total);
        let centre = scale(weighted, 1. / surface);
        let rim = mesh.rim(patch);
        let perimeter: f64 = rim.iter().map(|&[a, b]| norm(subtract(a, b))).sum();
        let (nearest, farthest) = rim
            .iter()
            .flatten()
            .map(|&point| norm(subtract(point, centre)))
            .fold((f64::INFINITY, 0_f64), |(near, far), distance| {
                (near.min(distance), far.max(distance))
            });
        Some(Self {
            area,
            outward: unit(total)?,
            centre,
            faces,
            hydraulic_diameter: 4. * area / perimeter,
            is_round: nearest >= ROUNDNESS * farthest
                && 4. * PI * area >= ROUNDNESS * perimeter.powi(2),
        })
    }
}

fn is_straight(
    setup: &FlowSetup,
    mesh: &PolyMesh,
    axis: Vector,
    inlet: &Section,
    outlet: &Section,
) -> bool {
    let span = subtract(outlet.centre, inlet.centre);
    dot(outlet.outward, axis) >= ALIGNED
        && dot(span, axis) >= ALIGNED * norm(span)
        && (outlet.area / inlet.area - 1.).abs() <= SECTION_FACETING
        && mesh
            .patches
            .iter()
            .filter(|patch| {
                patch.name.as_str() != setup.inlet().name
                    && patch.name.as_str() != setup.outlet().name
            })
            .flat_map(|patch| patch.faces.clone())
            .all(|face| dot(side(mesh, face).direction, axis).abs() <= WALL_FACETING)
}

fn side(mesh: &PolyMesh, face: usize) -> Side {
    let points = mesh.face_points(face);
    let (area, _) = polygon_area_and_centre(&points);
    Side {
        direction: unit(area).unwrap_or_default(),
        corners: points.len(),
    }
}

fn element(mesh: &PolyMesh, axis: Vector) -> FlowElement {
    let mut shapes = Vec::<CellShape>::new();
    for face in 0..mesh.face_count() {
        let Side { direction, corners } = side(mesh, face);
        let (owner, neighbour) = mesh.face_cells(face);
        for cell in std::iter::once(owner).chain(neighbour) {
            if shapes.len() <= cell {
                shapes.resize_with(cell + 1, || CellShape {
                    swept: true,
                    ..CellShape::default()
                });
            }
            let shape = &mut shapes[cell];
            let along = dot(direction, axis).abs();
            match corners {
                3 => {
                    shape.triangles += 1;
                    shape.swept &= along >= ALIGNED;
                }
                4 => {
                    shape.quadrilaterals += 1;
                    shape.swept &= along <= 1. - ALIGNED;
                }
                _ => shape.others += 1,
            }
        }
    }
    let every = |wanted: fn(&CellShape) -> bool| !shapes.is_empty() && shapes.iter().all(wanted);
    if every(|shape| {
        (shape.triangles, shape.quadrilaterals, shape.others) == (2, 3, 0) && shape.swept
    }) {
        FlowElement::SweptPrisms
    } else if every(|shape| (shape.triangles, shape.quadrilaterals, shape.others) == (4, 0, 0)) {
        FlowElement::Tetrahedra
    } else {
        FlowElement::Other
    }
}

fn mean_cell_size(mesh: &PolyMesh) -> f64 {
    let mut volume = 0.;
    let mut cells = 0;
    for face in 0..mesh.face_count() {
        let (owner, neighbour) = mesh.face_cells(face);
        cells = cells.max(owner + 1);
        if neighbour.is_none() {
            let (area, centre) = polygon_area_and_centre(&mesh.face_points(face));
            volume += dot(area, centre) / 3.;
        }
    }
    (volume / cells as f64).cbrt()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{
        BoundaryRegion, CaseDocument, CellFace, Element, MeshParts, PreparedCase, Template,
        VolumeMesh, VolumeRegion, mesh_export, prepared::Setup, test_meshes,
    };
    use serde_json::Value;
    use std::path::{Path, PathBuf};

    const LENGTH: f64 = 0.03;

    pub(crate) fn swept_pipe(rings: usize, layers: usize) -> VolumeMesh {
        swept(&test_meshes::pipe(0.005, LENGTH, rings, layers))
    }

    fn swept(source: &test_meshes::Tets) -> VolumeMesh {
        let cells = test_meshes::prisms(source);
        let parts = MeshParts {
            element: Element::Wedge6,
            points: source.points.clone(),
            connectivity: cells.iter().flatten().map(|&node| node as u32).collect(),
            boundaries: Vec::new(),
            volumes: vec![VolumeRegion {
                name: "fluid".into(),
                cells: (0..cells.len() as u32).collect(),
            }],
        };
        let open = VolumeMesh::try_from(parts.clone()).unwrap();
        let classify = test_meshes::end_or_side(LENGTH);
        let mut faces: [Vec<CellFace>; 3] = Default::default();
        for &face in open.unassigned_faces() {
            let corners = open.face_corners(face);
            let points = [0, 1, 2].map(|corner| open.points()[corners[corner] as usize]);
            faces[classify(points)].push(face);
        }
        let boundaries = ["inlet", "outlet", "wall"]
            .into_iter()
            .zip(faces)
            .map(|(name, faces)| BoundaryRegion {
                name: name.into(),
                faces,
            })
            .collect();
        VolumeMesh::try_from(MeshParts {
            boundaries,
            ..parts
        })
        .unwrap()
    }

    pub(crate) fn export(mesh: &VolumeMesh, root: &Path) -> PathBuf {
        mesh_export::write_poly_mesh(mesh, &["wall".into()], root).unwrap();
        root.join("constant/polyMesh")
    }

    fn measured(mesh: &Path, change: impl FnOnce(&mut Value)) -> FlowAccuracyInputs {
        let mut document: Value = serde_json::from_str(Template::LaminarPipe.document()).unwrap();
        document.as_object_mut().unwrap().remove("reference");
        change(&mut document);
        let document = CaseDocument::parse(document.to_string().as_bytes()).unwrap();
        let case = PreparedCase::new(document, Some(mesh), &Default::default()).unwrap();
        let Setup::Flow(flow) = &case.setup else {
            unreachable!()
        };
        inputs(flow, crate::verification::declared_volume_flow(flow)).unwrap()
    }

    fn tetrahedra(root: &Path, widen: impl Fn(f64) -> f64) -> PathBuf {
        let mut mesh = test_meshes::pipe(0.005, LENGTH, 6, 36);
        for [x, y, z] in &mut mesh.points {
            let factor = widen(*x / LENGTH);
            *y *= factor;
            *z *= factor;
        }
        test_meshes::write_poly_mesh(
            &mesh,
            root,
            ["inlet", "outlet", "wall"],
            "fluid",
            test_meshes::end_or_side(LENGTH),
        )
    }

    #[test]
    fn a_swept_pipe_is_recognised_from_its_mesh() {
        let root = tempfile::tempdir().unwrap();
        let mesh = export(&swept_pipe(10, 6), root.path());
        let found = measured(&mesh, |_| {});
        assert_eq!(found.element, FlowElement::SweptPrisms);
        assert_eq!(found.pattern, FlowPattern::DevelopedStraightPipe);
        assert!((found.reynolds_number / 20. - 1.).abs() < 0.01);
        let half_side = PI / 60.;
        let area = 60. * half_side.sin() * half_side.cos();
        let expected = 2. * half_side.cos() * (600. / area).sqrt();
        assert!((found.cells_across_section / expected - 1.).abs() < 1e-9);

        let uniform = measured(&mesh, |document| {
            document["boundaries"][0]["profile"] = "uniform".into();
        });
        assert_eq!(uniform.pattern, FlowPattern::UniformInlet);
    }

    #[test]
    fn a_tetrahedral_pipe_is_solved_on_its_dual_and_its_density_follows_the_nodes() {
        let root = tempfile::tempdir().unwrap();
        let found = measured(&tetrahedra(root.path(), |_| 1.), |_| {});
        assert_eq!(found.element, FlowElement::MedianDual);
        assert_eq!(found.pattern, FlowPattern::DevelopedStraightPipe);
        let nodes: f64 = 127. * 37.;
        let expected = (nodes * 4. * 0.01 / (PI * LENGTH)).cbrt();
        assert!((found.cells_across_section / expected - 1.).abs() < 0.01);
    }

    #[test]
    fn a_developed_flow_counts_as_a_pipe_only_in_a_round_section() {
        let slot = test_meshes::beam(LENGTH, 0.02, 0.001, 28, 2);
        let annulus = test_meshes::annulus(0.004, 0.005, LENGTH, 90, 6, 2);
        for (source, hydraulic_diameter) in [(slot, 0.04 / 21.), (annulus, 0.002)] {
            let root = tempfile::tempdir().unwrap();
            let found = measured(&export(&swept(&source), root.path()), |_| {});
            assert_eq!(found.pattern, FlowPattern::DevelopedOtherSection);
            let expected = 0.002 * hydraulic_diameter / 1e-6;
            assert!((found.reynolds_number / expected - 1.).abs() < 0.01);
            assert!(found.cells_across_section < 27.5);
        }
    }

    #[test]
    fn a_taper_or_a_bulge_is_not_a_straight_pipe() {
        for widen in [(|x| 1. + 0.05 * x) as fn(f64) -> f64, |x| {
            1. + 0.3 * (PI * x).sin()
        }] {
            let root = tempfile::tempdir().unwrap();
            let found = measured(&tetrahedra(root.path(), widen), |_| {});
            assert_eq!(found.pattern, FlowPattern::VaryingSection);
        }
    }
}
